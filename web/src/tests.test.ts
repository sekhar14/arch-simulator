import { describe, expect, it } from "vitest";
import { parseSaved } from "./files";
import type { Saved } from "./model";
import { EXAMPLES } from "./store";
import { passes } from "./results";
import { ask, example, quiet, run, study, tuned } from "./testkit";
import { compare, findFixes, findLimit, findPath, ideas, runDrill, scaled } from "./tests";

describe("stress tests", () => {
  it("does not take a wide range for a limit", async () => {
    // At half the traffic, a few runs say little about the slowest 1%.
    const d: Saved = { ...example("Ticket site"), targets: { success: null, p99_ms: 100 } };
    const real = study(d);
    const asked: number[] = [];
    const fake = async (s: Saved) => {
      const times = (s.design.nodes[0].config.traffic as { rate: number }).rate / 200;
      asked.push(s.runs);
      const p99 = times > 4 ? { mean: 500, low: 480, high: 520 } : times < 1 && s.runs < 10 ? { mean: 60, low: 10, high: 110 } : { mean: 60, low: 55, high: 65 };
      return { ...real, success_rate: { mean: 1, low: 1, high: 1 }, p99_ms: p99 };
    };
    const l = (await findLimit(d, fake, quiet))!;
    expect(l.holds).toBeGreaterThan(3.7);
    expect(l.breaks).toBeLessThan(4.4);
    expect(asked.filter((n) => n === 10)).toHaveLength(1);
  });
  it("finds a limit that theory predicts", async () => {
    // One database, 20 queries at once of 10 ms each: 2,000 a second at most.
    const d = parseSaved({
      design: {
        nodes: [
          { id: "c", kind: "client", config: { traffic: { mode: "open", rate: 500, shape: { type: "steady" } }, write_ratio: 0, timeout_ms: 1000 } },
          { id: "d", kind: "database", name: "Database", config: { connections: 20, read_ms: 10, cv: 1, queue_limit: 100 } },
        ],
        edges: [{ id: "e", from: "c", to: "d", latency_ms: 0 }],
      },
      run: { duration_s: 60, warmup_s: 5, seed: 1 }, targets: { success: 0.99 },
    });
    const l = (await findLimit(d, ask, quiet))!;
    // With 100 places to wait, 1% is lost at almost exactly full load.
    expect(l.holds! * 500).toBeGreaterThan(1800);
    expect(l.breaks! * 500).toBeLessThan(2150);
    expect(l.breaks! / l.holds!).toBeLessThan(1.07);
    expect(l.node).toBe("d");
    // It also finds limits below today's traffic.
    const tight = (await findLimit(tuned(d, "c", { traffic: { mode: "open", rate: 20_000, shape: { type: "steady" } } }), ask, quiet))!;
    expect(tight.holds! * 20_000).toBeGreaterThan(1750);
    expect(tight.breaks! * 20_000).toBeLessThan(2150);
  }, 60_000);
  it("scales every kind of traffic", () => {
    const t = (traffic: unknown) => (scaled(tuned(example("Ticket site"), "users", { traffic }), 2).design.nodes[0].config.traffic);
    expect(t({ mode: "closed", users: 7, think_ms: 1 })).toMatchObject({ users: 14 });
    expect(t({ mode: "open", rate: 3, shape: { type: "ramp", to_rate: 5, start_s: 0, end_s: 1 } })).toMatchObject({ rate: 6, shape: { to_rate: 10 } });
    expect(t({ mode: "open", rate: 1, shape: { type: "recorded", points: [[0, 4], [9, 8]] } })).toMatchObject({ shape: { points: [[0, 8], [9, 16]] } });
  });
  it("shows which parts take the system down", async () => {
    const r = (await runDrill(example("Cache outage"), ask, quiet))!;
    const row = (part: string, what: string) => r.rows.find((x) => x.part === part && x.what === what)!;
    expect(row("cache", "down").during).toBeLessThan(0.05);
    // One of several web servers is no great loss, and it comes straight back.
    expect(row("web", "lose").during).toBeGreaterThan(0.97);
    expect(row("web", "lose").recovers).toBeLessThan(3);
    // Reads the cache can answer go on without the database.
    expect(row("db", "down").during).toBeGreaterThan(0.5);
    expect(r.rows[0].during).toBeLessThanOrEqual(r.rows[1].during);
  }, 60_000);
  it("finds changes that really help", async () => {
    const x = example("Ticket site");
    const f = (await findFixes(x, ask, quiet))!;
    expect(f.fixes[0].part).toBe("db");
    for (const fix of f.fixes) expect(compare(study({ ...fix.saved, runs: 5 }), f.base), fix.label).toBe(1);
    // More app instances only wait for the same database.
    expect(f.fixes.some((q) => q.part === "app")).toBe(false);
  }, 60_000);
  it("stacks changes until the goal is met", async () => {
    const x = example("Ticket site");
    const p = (await findPath(x, ask, quiet))!;
    expect(p.met).toBe(true);
    expect(p.steps.length).toBeGreaterThan(1);
    const last = p.steps.at(-1)!.saved;
    expect(passes(x, study({ ...last, runs: 5 }))).toBe(true);
    // A design that already holds needs nothing.
    expect(await findPath(example("Ticket site with a queue"), ask, quiet)).toMatchObject({ steps: [], met: true });
  }, 60_000);
  it("only suggests designs the engine accepts", () => {
    for (const x of EXAMPLES) for (const i of ideas(x)) {
      const a = run({ ...i.saved, runs: 1, run: { ...i.saved.run, duration_s: 6, warmup_s: 1 } });
      expect("study" in a, `${x.name}, ${i.label}: ${JSON.stringify(a).slice(0, 200)}`).toBe(true);
    }
  }, 60_000);
});
