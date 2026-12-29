/** Several groups of users in one design: each is judged by itself. */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { advice } from "./advice";
import { parseSaved } from "./files";
import type { Fault, Saved } from "./model";
import { story } from "./moments";
import { page } from "./page";
import { report } from "./report";
import { goalOf, passes, percent, shown, tooMany, verdict, weakest } from "./results";
import { ask, quiet, study } from "./testkit";
import { compare, runDrill } from "./tests";

const city = (faults: Fault[] = []): Saved => {
  const x = parseSaved(JSON.parse(readFileSync("../examples/ride-hailing.json", "utf8")));
  return { ...x, runs: 1, run: { ...x.run, duration_s: 90 }, design: { ...x.design, faults } };
};
/** Many requests to one part, few to another. */
const two = (many: object, few: object, more: Record<string, unknown> = {}): Saved => {
  const client = (id: string, name: string, rate: number, look?: string) => ({ id, kind: "client", name, look, config: { traffic: { mode: "open", rate, shape: { type: "steady" } }, write_ratio: 0, timeout_ms: 5000, retries: 0 } });
  return parseSaved({
    design: { nodes: [client("a", "Browsers", 1000), client("b", "Buyers", 10, more.look as string), { id: "x", name: "Pages", ...many }, { id: "y", name: "Orders", ...few }], edges: [{ id: "ax", from: "a", to: "x" }, { id: "by", from: "b", to: "y" }] },
    run: { duration_s: 60, warmup_s: 5, seed: 1 }, runs: 2, targets: more.targets,
  });
};
const external = (error_rate: number, latency_ms = 20) => ({ kind: "external", config: { latency_ms, cv: 0.2, error_rate } });

describe("groups of users", () => {
  it("never round a failure away", () => {
    expect([0, 0.0001, 0.001, 0.316, 0.9999, 1].map(percent)).toEqual(["0.0%", "<0.1%", "0.1%", "31.6%", "99.99%", "100%"]);
  });
  it("are not blamed for bad luck", () => {
    // The same cases are in crates/engine/tests/realism.rs.
    const cases: [number, number, number, boolean][] = [[0, 0, 0.01, false], [1, 20, 0.01, false], [3, 3, 0.01, true], [3, 150, 0.01, false], [5, 150, 0.01, true], [1, 1000, 0, true], [1100, 100_000, 0.01, true], [1010, 100_000, 0.01, false], [900, 100_000, 0.01, false], [100_000, 100_000, 0.01, true]];
    for (const [f, n, a, is] of cases) expect(tooMany(f, n, a), `${f} of ${n}`).toBe(is);
  });
  it("cannot hide behind a bigger one", () => {
    const x = city([{ node: "maps", effect: "slow", factor: 10, start_s: 40, end_s: 70 }]);
    const r = study(x);
    const v = verdict(x, r);
    expect(r.success_rate!.mean).toBeGreaterThan(0.98);
    expect(weakest(r)!.id).toBe("riders");
    expect(v).toMatchObject({ state: "breaks", title: "It breaks at Prices and ETA", node: "pricing" });
    expect(v.detail[0]).toMatch(/^[1-9]\d\.\d% of requests from Rider apps: cars and prices failed\. .* turned away by Prices and ETA/);
    expect(v.detail[1]).toBe("Every request from Driver apps: location and Rider apps: request a ride succeeded.");
    expect(passes(x, r)).toBe(false);
    expect(goalOf(x)).toMatch(/for each group of users$/);
    const told = story(x, r.first).map((m) => m.text).join("\n");
    expect(told).toMatch(/The first requests from Rider apps: cars and prices fail/);
    expect(advice(x, r, v).length).toBeGreaterThan(0);
    const [html, text] = [page(x, r), report(x, r, null, null, "")];
    for (const t of [html, text]) { expect(t).toMatch(/misses the goal/); expect(t).toMatch(/Driver apps: location/); expect(t).not.toMatch(/undefined|NaN/); }
    expect(text).toMatch(/Not met/);
  }, 30_000);
  it("are all fine on a normal evening", () => {
    const x = city();
    const r = study(x);
    expect(verdict(x, r)).toMatchObject({ state: "holds", title: "It holds" });
    expect(passes(x, r)).toBe(true);
  }, 30_000);
  it("share a cause when they share a part", () => {
    const x = city([{ node: "geo", effect: "crash", start_s: 40, end_s: 60 }]);
    const v = verdict(x, study(x));
    expect(v.title).toBe("It breaks when Driver positions (ElastiCache) goes down");
    expect(v.detail[1]).toMatch(/^So did [\d.]+% from .* and [\d.]+% from .*, mostly for the same reason\.$/);
  }, 30_000);
  it("are not told about a busy part they never use", () => {
    // Pages is overloaded a little, but it is the buyers who suffer most.
    const x = two({ kind: "database", config: { connections: 10, read_ms: 10.5, cv: 0.5, queue_limit: 50 } }, external(0.5));
    const r = study(x);
    const v = verdict(x, r);
    expect(r.first.bottleneck).toMatchObject({ node: "x", saturated: true });
    expect(v).toMatchObject({ state: "breaks", title: "It breaks at Orders", node: "y" });
    expect(v.detail[1]).toMatch(/of requests from Browsers failed\. They were turned away by Pages/);
  });
  it("all have to meet the goal, but nobody waits for a job", () => {
    const targets = { success: 0.99, p99_ms: 100 };
    const slow = two(external(0), external(0, 400), { targets });
    expect(passes(slow, study(slow))).toBe(false);
    const job = two(external(0), external(0, 400), { targets, look: "job" });
    expect(passes(job, study(job))).toBe(true);
    const failing = two(external(0), external(0.3), { targets, look: "job" });
    expect(passes(failing, study(failing))).toBe(false);
  });
  it("count in the stress tests", async () => {
    const good = two(external(0), external(0));
    const bad = two(external(0), external(0.3));
    expect(shown(study(bad)).success!.mean).toBeLessThan(0.8);
    expect(compare(study({ ...good, runs: 5 }), study({ ...bad, runs: 5 }))).toBe(1);
    expect(compare(study({ ...bad, runs: 5 }), study({ ...good, runs: 5 }))).toBe(-1);
    const d = (await runDrill(good, ask, quiet))!;
    expect(d.rows.find((r) => r.part === "y" && r.what === "down")).toMatchObject({ during: 0 });
    expect(d.rows.find((r) => r.part === "y" && r.what === "down")!.recovers).toBeLessThan(2);
  }, 30_000);
});
