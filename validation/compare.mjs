// Puts the simulator next to what validation/real.py and validation/postgres.py
// measured.
//   node validation/compare.mjs                      against the kept measurements
//   node validation/compare.mjs validation/postgres.json   the same for PostgreSQL
//   node validation/compare.mjs real.json            against a new run of real.py
//   node validation/compare.mjs real.json keep.json  and keeps a summary of it
// Exits with 1 if the two are further apart than the limits below allow.
import { readFileSync, writeFileSync } from "node:fs";
import { fitPercentiles } from "../web/src/measured.ts";

const real = JSON.parse(readFileSync(process.argv[2] ?? new URL("measured.json", import.meta.url), "utf8"));
const { instance } = await WebAssembly.instantiate(readFileSync(new URL("../web/public/engine.wasm", import.meta.url)));
const { memory, engine_alloc: alloc, engine_run: go } = instance.exports;
function simulate(body) {
  const input = new TextEncoder().encode(JSON.stringify(body));
  const at = alloc(input.length);
  new Uint8Array(memory.buffer, at, input.length).set(input);
  const p = BigInt.asUintN(64, go(at, input.length));
  const a = JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer, Number(p >> 32n), Number(p & 0xffffffffn))));
  if (a.issues) throw new Error(JSON.stringify(a.issues));
  return a.study.first;
}
const m = real.measured;
/** As the app does it: from the time half are within and the time 99% are
 *  within, so that one hiccup does not count for much. */
for (const q of [m.read, m.write]) if (q) {
  const fit = fitPercentiles(q.p50, q.p99);
  Object.assign(q, fit, { cpu: Math.min(1, q.cpu_ms / fit.mean) });
}
const mean = (x) => x.reduce((a, b) => a + b, 0) / x.length;
const at = (x, q) => (x.length ? x[Math.min(x.length - 1, Math.ceil(q * x.length) - 1)] : null);
/** The last second in which over 5% failed, or 0. */
const trouble = (share) => share.reduce((last, v, i) => (v > 0.05 ? i + 1 : last), 0);

if (m.read) console.log(`Measured: a read takes ${m.read.mean.toFixed(2)} ms (variation ${m.read.cv.toFixed(2)}), ${(m.read.cpu * 100).toFixed(0)}% of it on the processor; a write ${m.write.mean.toFixed(2)} ms, ${(m.write.cpu * 100).toFixed(0)}% of it on the processor\n`);
else console.log(`Measured: app work ${m.app_ms.mean.toFixed(2)} ms, database work ${m.db_ms.mean.toFixed(2)} ms, empty call ${m.trip_ms.toFixed(2)} ms\n`);
console.log("| Situation | | Succeeded | Half within | 99% within | Failures over by |\n| --- | --- | --- | --- | --- | --- |");
/** How far apart is still fine. A real database differs more from run to run. */
const most = m.read ? { ok: 0.03, p50: 0.45, p99: 0.5 } : { ok: 0.02, p50: 0.1, p99: 0.15 };
const keep = { measured: m, cases: {} };
let bad = 0;
for (const [name, { settings: c, runs, results }] of Object.entries(real.cases)) {
  const measured = results ?? runs.map(({ done }) => {
    const x = done.filter(([t]) => t >= c.warmup);
    const ok = x.filter((d) => d[1]).map((d) => d[2] * 1000).sort((a, b) => a - b);
    const by = Array.from({ length: c.seconds }, () => [0, 0]);
    for (const [t, good, took] of done) { const s = Math.floor(t + took); if (s < c.seconds) by[s][good ? 0 : 1]++; }
    return { ok: ok.length / x.length, p50: at(ok, 0.5), p99: at(ok, 0.99), over: trouble(by.map(([g, b]) => (g + b ? b / (g + b) : 0))) };
  });
  keep.cases[name] = { settings: c, results: measured };
  const crash = runs?.[0].down ? [0, 1].map((k) => mean(runs.map((r) => r.down[k]))) : c.crash;
  keep.cases[name] = { settings: { ...c, crash }, results: measured };
  const shape = c.spike ? { type: "spike", multiplier: c.spike[0], start_s: c.spike[1], end_s: c.spike[2] } : { type: "steady" };
  const hop = (m.trip_ms ?? m.app.p50) / 2;
  const db = m.read
    ? { read_ms: m.read.mean, write_ms: m.write.mean, cv: m.read.cv, cores: m.cores, read_cpu: m.read.cpu, write_cpu: m.write.cpu, connections: c.app_slots }
    : { read_ms: m.db_ms.mean, write_ms: m.db_ms.mean, cv: m.db_ms.cv, connections: c.db_slots };
  const make = (change) => ({
    nodes: [
      { id: "u", name: "u", kind: "client", config: { traffic: { mode: "open", rate: c.rate, shape }, write_ratio: c.writes ?? 0, timeout_ms: c.timeout * 1000, retries: c.retries, backoff_ms: c.backoff * 1000 } },
      { id: "app", name: "app", kind: "service", config: { instances: 1, concurrency: c.app_slots, queue_limit: c.app_queue, service_ms: m.app_ms?.mean ?? 0, cv: m.app_ms?.cv ?? 0, timeout_ms: c.db_timeout * 1000, retries: 0 } },
      { id: "db", name: "db", kind: "database", config: { queue_limit: c.db_queue ?? 100, replicas: 0, ...db, ...change } },
    ],
    edges: [["u", "app", hop], ["app", "db", m.read ? 0 : hop]].map(([from, to, latency_ms]) => ({ id: from + to, from, to, latency_ms, probability: 1 })),
    faults: [...(c.slow ? [{ node: "db", effect: "slow", factor: c.slow[0], start_s: c.slow[1], end_s: c.slow[2] }] : []), ...(crash ? [{ node: "db", effect: "crash", start_s: crash[0], end_s: crash[1] }] : [])],
  });
  const play = (design) => Array.from({ length: 30 }, (_, i) => {
    const r = simulate({ design, run: { seed: i + 1, duration_s: c.seconds, warmup_s: c.warmup }, runs: 1 });
    const s = r.series;
    // The windows of a run, joined into seconds.
    const by = Array.from({ length: c.seconds }, (_, k) => { const sum = (x) => mean(x.filter((_, w) => Math.floor((w + 0.5) * r.window_s) === k)); const [b, g] = [sum(s.failed_rps), sum(s.succeeded_rps)]; return g + b ? b / (g + b) : 0; });
    return { ok: r.summary.success_rate, p50: r.summary.p50_ms, p99: r.summary.p99_ms, over: trouble(by) };
  });
  const sim = play(make({}));
  const cell = (rows, k, f) => { const v = rows.map((r) => r[k]); const [lo, hi] = [Math.min(...v), Math.max(...v)]; return `${f(mean(v))} (${f(lo)} to ${f(hi)})`; };
  const pct = (v) => `${(v * 100).toFixed(1)}%`;
  const ms = (v) => `${Math.round(v)} ms`;
  const sec = (v) => (v ? `${Math.round(v)} s` : "none");
  for (const [who, rows] of [["real", measured], ["simulated", sim], ...(m.read ? [["without processor cores", play(make({ cores: 0 }))]] : [])]) console.log(`| ${who === "real" ? name : ""} | ${who} | ${cell(rows, "ok", pct)} | ${cell(rows, "p50", ms)} | ${cell(rows, "p99", ms)} | ${cell(rows, "over", sec)} |`);
  const avg = (rows, k) => mean(rows.map((r) => r[k]));
  const off = [Math.abs(avg(sim, "ok") - avg(measured, "ok")) > most.ok && "succeeded", Math.abs(avg(sim, "p50") / avg(measured, "p50") - 1) > most.p50 && "half within", Math.abs(avg(sim, "p99") / avg(measured, "p99") - 1) > most.p99 && "99% within", Math.abs(avg(sim, "over") - avg(measured, "over")) > 2 && "recovery"].filter(Boolean);
  if (off.length && !c.hot) { bad++; console.error(`${name}: too far apart in ${off.join(", ")}`); }
}
if (process.argv[3]) writeFileSync(process.argv[3], JSON.stringify(keep, null, 1));
console.log(bad ? `\n${bad} situations are too far apart.` : "\nAll situations are within the allowed distance.");
process.exit(bad ? 1 : 0);
