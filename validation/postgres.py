"""Measures a real PostgreSQL behind a small app, for compare.mjs.

  python3 validation/postgres.py out.json     (Linux or WSL, with Docker; about 8 minutes)

Starts its own temporary containers, each held to two processor cores, and
removes them afterwards. The app keeps a pool of 20 connections. Reads are a
real query over a few thousand rows. Writes are a transaction with an update
and an insert, committed to disk."""
import asyncio, json, math, os, random, struct, subprocess, sys, time
from real import Slots, call, load

IMAGE = "postgres:17-alpine"
LANES = 1  # two at once slow each other down by 2%, four by 10%
PORT = 25440
CORES = 2
BASE = dict(kind="postgres", seconds=24, warmup=4, rate=200, spike=None, slow=None, crash=None, writes=0, hot=False,
            timeout=1.0, retries=1, backoff=0.2, app_slots=20, app_queue=100, db_timeout=2.0)
CASES = {
    "steady": dict(rate=215),
    "near the limit": dict(rate=365),
    "over the limit": dict(rate=560),
    "spike": dict(rate=170, spike=(4, 6, 12)),
    "reads and writes": dict(rate=400, writes=0.4),
    "retry storm": dict(rate=300, spike=(3, 6, 9), timeout=0.3, retries=3, backoff=0.1, app_queue=400),
    "database killed": dict(rate=200, crash=(6, 10), backoff=0.5),
    "one busy row": dict(rate=450, writes=0.8, hot=True),
}
REPEATS = 2
READ = "select stars, count(*), avg(length(body)), min(md5(body)) from reviews where product = %d group by stars"
WRITE = "begin; update stock set left_over = left_over - 1 where product = %d; insert into orders (product, note) values (%d, 'x'); commit"


class Postgres:
    """Just enough of the wire protocol to send a query and wait for its end."""
    def __init__(self, port):
        self.port, self.w = port, None

    async def open(self):
        self.r, self.w = await asyncio.open_connection("127.0.0.1", self.port)
        body = struct.pack("!i", 196608) + b"user\0postgres\0database\0postgres\0\0"
        self.w.write(struct.pack("!i", len(body) + 4) + body)
        if not await self.ready():
            raise OSError("not ready")

    async def ready(self):
        ok = True
        while True:
            kind, size = struct.unpack("!ci", await self.r.readexactly(5))
            await self.r.readexactly(size - 4)
            if kind == b"E":
                ok = False
            if kind == b"Z":
                return ok

    async def ask(self, sql):
        try:
            if self.w is None:
                await self.open()
            q = sql.encode() + b"\0"
            self.w.write(b"Q" + struct.pack("!i", len(q) + 4) + q)
            return await self.ready()
        except BaseException:  # also when the caller stops waiting
            self.close()
            raise

    def close(self):
        if self.w:
            self.w.close()
        self.w = None


async def app(c, port, db, seed):
    rng = random.Random(f"app{seed}")
    slots = Slots(c["app_slots"], c["app_queue"])
    pool = [Postgres(db) for _ in range(c["app_slots"])]
    await asyncio.gather(*(p.open() for p in pool))

    async def handle(r, w):
        ok = False
        try:
            what = await r.readline()
            if await slots.take():
                p = pool.pop()
                try:
                    n = rng.randint(1, 200)
                    ok = await asyncio.wait_for(p.ask("select 1" if what == b"e\n" else WRITE % (1 if c["hot"] else n, n) if what == b"w\n" else READ % n), c["db_timeout"])
                except (asyncio.TimeoutError, OSError, asyncio.IncompleteReadError):
                    pass
                finally:
                    pool.append(p)
                    slots.give()
            w.write(b"ok\n" if ok else b"no\n")
            await w.drain()
        except OSError:
            pass
        finally:
            w.close()
    server = await asyncio.start_server(handle, "127.0.0.1", port, backlog=4096)
    async with server:
        await server.serve_forever()


def docker(*a, **k):
    return subprocess.run(["docker", *a], check=True, capture_output=True, text=True, **k).stdout


def cpu_ms(name):
    return int(docker("exec", name, "cat", "/sys/fs/cgroup/cpu.stat").split()[1]) / 1000


async def until_ready(port):
    while True:
        try:
            p = Postgres(port)
            if await p.ask("select 1"):
                p.close()
                return
        except (OSError, asyncio.IncompleteReadError):
            await asyncio.sleep(0.02)


async def calibrate(lane, name, app_port):
    """What monitoring would show at low traffic, about 50 requests per second:
    how long one request takes, and how much processor time it uses. Through
    the app, so that it moves between connections as real traffic does."""
    p, rng, out = Postgres(PORT + lane), random.Random(lane), {}
    for sql in ["checkpoint"] + 2 * [READ % n for n in range(1, 201)]:  # settle, and fill the memory
        await p.ask(sql)
    p.close()
    for key, what in (("app", b"e"), ("read", b"r"), ("write", b"w")):
        x, cpu = [], cpu_ms(name)
        for _ in range(700):
            t = time.perf_counter()
            assert await call(app_port, 5, what)
            x.append((time.perf_counter() - t) * 1000)
            await asyncio.sleep(rng.expovariate(1) * 0.014)
        x.sort()
        own = out["app"]["p50"] if out else 0  # leave out the time of the app itself
        out[key] = dict(p50=x[len(x) // 2] - own, p99=x[int(len(x) * 0.99)] - own, most=x[-1] - own, cpu_ms=(cpu_ms(name) - cpu) / len(x))
    return out


def main(path):
    names = [f"archsim-pg-{i}" for i in range(LANES)]
    me = [sys.executable, os.path.abspath(__file__)]
    procs = []
    try:
        for i, n in enumerate(names):
            # Two whole cores each: on this machine 2n and 2n+1 share one.
            docker("run", "-d", "--name", n, "--network", "host", f"--cpuset-cpus={4 * i},{4 * i + 2}", "-e", "POSTGRES_HOST_AUTH_METHOD=trust", IMAGE,
                   "-c", f"port={PORT + i}", "-c", "listen_addresses=127.0.0.1", "-c", "shared_buffers=512MB")
        schema = open(os.path.join(os.path.dirname(me[1]), "schema.sql")).read()
        for i, n in enumerate(names):
            asyncio.run(asyncio.wait_for(until_ready(PORT + i), 60))
            docker("exec", "-i", n, "psql", "-h", "127.0.0.1", "-p", str(PORT + i), "-U", "postgres", "-q", "-v", "ON_ERROR_STOP=1", input=schema)
        # Everything that is not PostgreSQL stays on the other cores.
        os.sched_setaffinity(0, range(16, 24))

        quiet = [subprocess.Popen(me + ["app", json.dumps(BASE), str(20900 + i), str(PORT + i), "quiet"]) for i in range(LANES)]
        procs.extend(quiet)
        time.sleep(1)

        async def measure():
            return await asyncio.gather(*(calibrate(i, n, 20900 + i) for i, n in enumerate(names)))
        per_lane = asyncio.run(measure())
        for q in quiet:
            q.kill()
        avg = {k: {f: sum(l[k][f] for l in per_lane) / LANES for f in per_lane[0][k]} for k in per_lane[0]}
        out = dict(measured=dict(avg, cores=CORES), cases={})
        print(json.dumps(out["measured"]), flush=True)
        if path == "quiet":  # only what one would measure at low traffic
            return
        jobs = [(name, {**BASE, **c}, seed) for seed in range(REPEATS) for name, c in (list(CASES.items())[::-1] if seed % 2 else CASES.items())]
        port = 21000
        for at in range(0, len(jobs), LANES):
            group = []
            start = time.time() + 1.5
            for lane, (name, c, seed) in enumerate(jobs[at:at + LANES]):
                a = subprocess.Popen(me + ["app", json.dumps(c), str(port), str(PORT + lane), str(seed)])
                l = subprocess.Popen(me + ["load", json.dumps(c), str(port), str(start), str(seed)], stdout=subprocess.PIPE)
                procs.extend((a, l))
                group.append((name, c, lane, a, l))
                port += 1
            back = {}
            for name, c, lane, _, _ in group:
                if c["crash"]:
                    time.sleep(max(0, start + c["crash"][0] - time.time()))
                    docker("kill", "-s", "KILL", names[lane])
                    gone = time.time() - start
                    time.sleep(max(0, start + c["crash"][1] - time.time()))
                    docker("start", names[lane])
                    asyncio.run(asyncio.wait_for(until_ready(PORT + lane), 60))
                    back[name] = [gone, time.time() - start]
            for name, c, lane, a, l in group:
                got = json.loads(l.communicate()[0])
                a.kill()
                got["down"] = back.get(name)
                out["cases"].setdefault(name, dict(settings=c, runs=[]))["runs"].append(got)
            print("finished", ", ".join(g[0] for g in group), flush=True)
        json.dump(out, open(path, "w"))
        print("latest start of a request behind plan, ms:", round(1000 * max(r["late"] for c in out["cases"].values() for r in c["runs"]), 1))
    finally:
        for p in procs:
            p.kill()
        subprocess.run(["docker", "rm", "-f", "-v", *names], capture_output=True)


if __name__ == "__main__":
    if sys.argv[1] == "app":
        asyncio.run(app(json.loads(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4]), sys.argv[5]))
    elif sys.argv[1] == "load":
        asyncio.run(load(json.loads(sys.argv[2]), int(sys.argv[3]), float(sys.argv[4]), sys.argv[5]))
    else:
        main(sys.argv[1])
