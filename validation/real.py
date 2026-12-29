"""Runs real server processes under real traffic and measures them, to check
the simulator against something that is not itself.

  python3 validation/real.py out.json        (Linux or WSL, about 75 seconds)

Two servers, an app and a database, talk over TCP with a new connection per
call. The work is a timed pause, so this tests waiting, slots, timeouts,
retries and crashes, not how fast a real database is."""
import asyncio, json, math, os, random, signal, subprocess, sys, time

BASE = dict(seconds=60, warmup=5, rate=100, spike=None, slow=None, crash=None,
            timeout=1.0, retries=1, backoff=0.2, app_slots=16, app_queue=50, app_ms=5, db_slots=10, db_queue=100, db_ms=50, db_timeout=0.8, cv=0.5)
CASES = {
    "steady": dict(rate=120),
    "near the limit": dict(rate=180),
    "over the limit": dict(rate=260),
    "spike": dict(rate=80, spike=(6, 15, 25)),
    "slow database": dict(rate=100, slow=(4, 15, 30)),
    "retry storm": dict(rate=140, spike=(3, 10, 13), timeout=0.5, retries=3, backoff=0.1, app_queue=400),
    "database killed": dict(rate=100, crash=(15, 20), backoff=0.5),
}
REPEATS = 3


def lognormal(rng, mean, cv):
    s2 = math.log(1 + cv * cv)
    return rng.lognormvariate(math.log(mean) - s2 / 2, math.sqrt(s2))


class Slots:
    """A limited number of slots with a limited waiting line, first come first served."""
    def __init__(self, slots, line):
        self.free, self.line, self.waiting = slots, line, []

    async def take(self):
        if self.free > 0:
            self.free -= 1
            return True
        if len(self.waiting) >= self.line:
            return False
        f = asyncio.get_running_loop().create_future()
        self.waiting.append(f)
        await f
        return True

    def give(self):
        if self.waiting:
            self.waiting.pop(0).set_result(None)
        else:
            self.free += 1


async def call(port, timeout, what=b"?"):
    async def go():
        r, w = await asyncio.open_connection("127.0.0.1", port)
        try:
            w.write(what + b"\n")
            return await r.readline() == b"ok\n"
        finally:
            w.close()
    try:
        return await asyncio.wait_for(go(), timeout)
    except (asyncio.TimeoutError, OSError):
        return False


async def serve(role, c, port, start, seed, opens):
    rng = random.Random(f"{role}{seed}")
    app = role == "app"
    slots = Slots(c["app_slots"], c["app_queue"]) if app else Slots(c["db_slots"], c["db_queue"])

    async def handle(r, w):
        ok = False
        try:
            await r.readline()
            if await slots.take():
                try:
                    slow = 1
                    if not app and c["slow"] and c["slow"][1] <= time.time() - start < c["slow"][2]:
                        slow = c["slow"][0]
                    await asyncio.sleep(lognormal(rng, c["app_ms"] if app else c["db_ms"], c["cv"]) * slow / 1000)
                    ok = await call(port + 1, c["db_timeout"]) if app else True
                finally:
                    slots.give()
            w.write(b"ok\n" if ok else b"no\n")
            await w.drain()
        except OSError:
            pass
        finally:
            w.close()
    await asyncio.sleep(max(0, opens - time.time()))
    server = await asyncio.start_server(handle, "127.0.0.1", port, backlog=4096)
    async with server:
        await server.serve_forever()


async def load(c, port, start, seed):
    rng = random.Random(f"load{seed}")
    done = []
    tasks = set()
    late = 0.0

    async def one(at, what):
        sent = time.time()
        for n in range(c["retries"] + 1):
            if await call(port, c["timeout"], what):
                return done.append((at, True, time.time() - sent))
            if n < c["retries"]:
                await asyncio.sleep(c["backoff"] * 2 ** n * (0.5 + 0.5 * rng.random()))
        done.append((at, False, time.time() - sent))
    at = 0.0
    while True:
        # Thinning gives exact Poisson arrivals at a rate that changes.
        top = c["rate"] * (c["spike"][0] if c["spike"] else 1)
        at += rng.expovariate(top)
        if at >= c["seconds"]:
            break
        rate = top if not c["spike"] or c["spike"][1] <= at < c["spike"][2] else c["rate"]
        if rng.random() * top > rate:
            continue
        await asyncio.sleep(max(0, start + at - time.time()))
        late = max(late, time.time() - start - at)
        t = asyncio.create_task(one(at, b"w" if c.get("writes") and rng.random() < c["writes"] else b"r"))
        tasks.add(t)
        t.add_done_callback(tasks.discard)
    await asyncio.sleep(max(0, start + c["seconds"] - time.time()))
    print(json.dumps(dict(done=done, late=late)))


async def calibrate():
    """What someone would measure at low traffic: work times and the network."""
    rng, out = random.Random(1), {}
    for name, mean in (("app_ms", 5), ("db_ms", 50)):
        async def work():
            t = time.perf_counter()
            await asyncio.sleep(lognormal(rng, mean, BASE["cv"]) / 1000)
            return (time.perf_counter() - t) * 1000
        x = [v for _ in range(100) for v in await asyncio.gather(*(work() for _ in range(40)))]
        m = sum(x) / len(x)
        out[name] = dict(mean=m, cv=math.sqrt(sum((v - m) ** 2 for v in x) / len(x)) / m)
    async def echo(r, w):
        await r.readline()
        w.write(b"ok\n")
        await w.drain()
        w.close()
    s = await asyncio.start_server(echo, "127.0.0.1", 19999)
    trips = []
    for _ in range(400):
        t = time.perf_counter()
        await call(19999, 1)
        trips.append((time.perf_counter() - t) * 1000)
    s.close()
    out["trip_ms"] = sorted(trips)[200]
    return out


def main(path):
    out = dict(measured=asyncio.run(calibrate()), base=BASE, cases={})
    me = [sys.executable, os.path.abspath(__file__)]
    start = time.time() + 3
    procs, loads = [], []
    port = 20000
    for name, change in CASES.items():
        c = {**BASE, **change}
        for seed in range(REPEATS):
            run = lambda role, p, opens=0: subprocess.Popen(me + [role, json.dumps(c), str(p), str(start), str(seed), str(opens)], stdout=subprocess.PIPE if role == "load" else None)
            procs.append(run("app", port))
            db = run("db", port + 1)
            procs.append(db)
            if c["crash"]:
                procs.append(run("db", port + 1, start + c["crash"][1]))
                asyncio_kill.append((start + c["crash"][0], db))
            loads.append((name, c, run("load", port)))
            port += 10
    for at, p in sorted(asyncio_kill, key=lambda x: x[0]):
        time.sleep(max(0, at - time.time()))
        p.send_signal(signal.SIGKILL)
    for name, c, p in loads:
        got = json.loads(p.communicate()[0])
        out["cases"].setdefault(name, dict(settings=c, runs=[]))["runs"].append(got)
    for p in procs:
        p.kill()
    json.dump(out, open(path, "w"))
    print("latest start of a request behind plan, ms:", round(1000 * max(r["late"] for c in out["cases"].values() for r in c["runs"]), 1))


asyncio_kill = []
if __name__ == "__main__":
    if sys.argv[1] in ("app", "db"):
        c = json.loads(sys.argv[2])
        asyncio.run(serve(sys.argv[1], c, int(sys.argv[3]), float(sys.argv[4]), sys.argv[5], float(sys.argv[6])))
    elif sys.argv[1] == "load":
        c = json.loads(sys.argv[2])
        asyncio.run(load(c, int(sys.argv[3]), float(sys.argv[4]), sys.argv[5]))
    else:
        main(sys.argv[1])
