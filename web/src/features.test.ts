import { describe, expect, it } from "vitest";
import { changes, sameCrowd } from "./changes";
import { costOf, unitsOf } from "./costs";
import { parseSaved } from "./files";
import { fitPercentiles, fitSamples, gammaAt, gammaBelow, lnGamma, readTraffic } from "./measured";
import type { Saved } from "./model";
import { mermaid, report } from "./report";
import { verdict } from "./results";
import { BLANK, useStore } from "./store";
import { ask, example, quiet, study, tuned } from "./testkit";
import { findLimit, runDrill, scaled } from "./tests";

describe("new behaviours reach the engine", () => {
  it("reads every new setting", () => {
    const page = example("Product page");
    const race = example("Autoscaling race");
    const of = (x: Saved) => JSON.stringify(study({ ...x, runs: 1 }).first);
    const cases: [Saved, string, Record<string, unknown>][] = [
      [page, "page", { parallel: false }], [page, "page", { breaker: 0 }], [page, "page", { breaker_s: 1 }],
      [page, "recs", { rate_limit: 100 }], [page, "recs", { rate_limit: 100, burst: 5 }],
      [race, "api", { max_instances: 8 }], [race, "api", { scale_target: 0.3 }], [race, "api", { start_s: 5 }], [race, "api", { shrink_s: 0 }],
      [tuned(race, "api", { max_instances: 0 }), "api", { max_instances: 40 }],
      [example("Cache outage"), "cache", { bypass: true }],
    ];
    for (const [x, id, c] of cases) expect(of(tuned(x, id, c)), JSON.stringify(c)).not.toBe(of(x));
    expect(of({ ...page, design: { ...page.design, edges: page.design.edges.map((e) => ({ ...e, optional: false })) } })).not.toBe(of(page));
    for (const effect of [{ effect: "errors", rate: 0.5 }, { effect: "lose", share: 0.5 }] as const) {
      expect(of({ ...page, design: { ...page.design, faults: [{ node: "page", start_s: 10, end_s: 20, ...effect }] } })).not.toBe(of({ ...page, design: { ...page.design, faults: [] } }));
    }
  }, 30_000);
  it("explains optional parts, scaling and rate limits", () => {
    const page = example("Product page");
    const v = verdict(page, study(page));
    expect(v.detail.join(" ")).toMatch(/Page service answered [\d,]+ requests without Recommendations/);
    const race = example("Autoscaling race");
    expect(verdict(race, study(race)).detail.join(" ")).toMatch(/API ran on 4 to \d+ instances/);
    const limited = tuned({ ...page, design: { ...page.design, faults: [], edges: page.design.edges.map((e) => ({ ...e, optional: false })) } }, "recs", { rate_limit: 100 });
    const w = verdict(tuned(limited, "page", { breaker: 0 }), study(tuned(limited, "page", { breaker: 0 })));
    expect(w.title).toBe("It goes over the rate limit of Recommendations");
  });
});

describe("measurements", () => {
  it("computes the gamma distribution correctly", () => {
    expect(Math.exp(lnGamma(5))).toBeCloseTo(24, 9);
    expect(Math.exp(lnGamma(0.5))).toBeCloseTo(Math.sqrt(Math.PI), 10);
    for (const x of [0.1, 1, 3, 9]) {
      expect(gammaBelow(1, x)).toBeCloseTo(1 - Math.exp(-x), 12);
      // Shape 3: the chance of three or more Poisson events.
      expect(gammaBelow(3, x)).toBeCloseTo(1 - Math.exp(-x) * (1 + x + (x * x) / 2), 12);
    }
    expect(gammaAt(1, 0.99)).toBeCloseTo(Math.log(100), 9);
  });
  it("recovers what the engine was given", () => {
    // An exponential time: the median is mean x ln 2, and 99% is mean x ln 100.
    const f = fitPercentiles(20 * Math.LN2, 20 * Math.log(100));
    expect(f).toMatchObject({ cv: 1 });
    expect((f as { mean: number }).mean).toBeCloseTo(20, 1);
    // And from the engine's own response times.
    const d = parseSaved({ design: { nodes: [{ id: "c", kind: "client", config: { traffic: { mode: "open", rate: 2000 }, timeout_ms: 0 } }, { id: "x", kind: "external", config: { latency_ms: 80, cv: 0.6, error_rate: 0 } }], edges: [{ id: "e", from: "c", to: "x", latency_ms: 0 }] }, run: { duration_s: 100 } });
    const got = study(d);
    const g = fitPercentiles(got.p50_ms!.mean, got.p99_ms!.mean) as { mean: number; cv: number };
    expect(Math.abs(g.mean / 80 - 1)).toBeLessThan(0.01);
    expect(Math.abs(g.cv / 0.6 - 1)).toBeLessThan(0.02);
    expect(fitPercentiles(10, 5)).toMatch(/at least the median/);
    expect(fitPercentiles(1, 1e6)).toMatch(/too far/);
  });
  it("reads pasted times and traffic", () => {
    expect(fitSamples("1 ".repeat(30))).toEqual({ mean: 1, cv: 0 });
    expect(fitSamples("1 2 3")).toMatch(/at least 20/);
    expect(readTraffic("time,rps\n0,10\n60,20")).toEqual([[0, 10], [60, 20]]);
    expect(readTraffic('"2026-01-05 09:01";7\n"2026-01-05 09:00";5')).toEqual([[0, 5], [60, 7]]);
    expect(readTraffic("1767600000000\t5\n1767600060000\t6")).toEqual([[0, 5], [60, 6]]);
    expect(readTraffic("0,1\nbad,line\n3,4")).toMatch(/Line 2/);
    expect(readTraffic("0,1\n0,2")).toMatch(/same time/);
  });
});

describe("costs, versions and reports", () => {
  const priced = (x: Saved, prices: Record<string, number>): Saved => ({ ...x, design: { ...x.design, nodes: x.design.nodes.map((n) => ({ ...n, cost: prices[n.id] ?? 0 })) } });
  it("adds up prices", () => {
    const page = example("Product page");
    const x = priced({ ...page, design: { ...page.design, faults: [] } }, { page: 50, stock: 200, recs: 0.5 });
    const st = study(x);
    const c = costOf(x, st.first)!;
    // 400 calls a second for 730 hours is about 1,051 million.
    expect(unitsOf(x.design.nodes[4], st.first) / 1_051_200).toBeCloseTo(1, 1);
    expect(c.month).toBeCloseTo(4 * 50 + 2 * 200 + c.lines[2].month, 6);
    expect(costOf(example("Product page"), st.first)).toBe(null);
    // Autoscaling is paid for as it was used.
    const race = priced(example("Autoscaling race"), { api: 10 });
    const used = costOf(race, study(race).first)!.month;
    expect(used).toBeGreaterThan(40);
    expect(used).toBeLessThan(400);
  });
  it("says what changed", () => {
    const a = example("Ticket site");
    const b = tuned(a, "db", { connections: 25, write_ms: 4 });
    expect(changes(a, b)).toEqual(["Database: queries at once 10 to 25", expect.stringMatching(/^Database: write time \d+ ms to 4 ms$/)]);
    expect(changes(a, a)).toEqual([]);
    expect(sameCrowd(a, b)).toBe(true);
    expect(sameCrowd(a, scaled(a, 2))).toBe(false);
    expect(changes(a, example("Ticket site with a queue")).some((x) => x.startsWith("Added"))).toBe(true);
  });
  it("writes a report that needs no other tool", async () => {
    const x = { ...example("Product page"), name: "A | B" };
    const text = report(x, study(x), await findLimit(x, ask, quiet), (await runDrill(x, ask, quiet))!.rows, "https://example.org/#d=x");
    for (const part of ["# A | B", "```mermaid\nflowchart LR", "## How much it can take", "## When a part fails", "## Assumptions", "Planned fault: Recommendations gets 50 times slower, 20 to 40 s", "read time 8 ms", "carries on without it", "https://example.org/#d=x"]) expect(text).toContain(part);
    expect(text).not.toMatch(/undefined|NaN|null|\[object/);
    expect(mermaid(parseSaved({ design: { nodes: [{ id: "x", kind: "service", name: 'a"]; click x' }], edges: [] } }))).not.toMatch(/a"\]/);
  }, 60_000);
});

describe("failover, cold caches and health checks", () => {
  it("reads their settings", () => {
    const [cold, lost] = [example("Cold cache"), example("Lost primary")];
    const of = (x: Saved) => JSON.stringify(study({ ...x, runs: 1 }).first);
    // Two shops, or every target would be tried whatever the checks say.
    const shop = lost.design.nodes.find((n) => n.id === "shop")!;
    const twin = lost.design.edges.map((e) => ({ ...e, id: `${e.id}-2`, from: e.from === "shop" ? "shop2" : e.from, to: e.to === "shop" ? "shop2" : e.to })).filter((e) => e.from === "shop2" || e.to === "shop2");
    const dead: Saved = { ...lost, design: { groups: [], nodes: [...lost.design.nodes, { ...shop, id: "shop2" }], edges: [...lost.design.edges, ...twin], faults: [{ node: "shop", effect: "crash", start_s: 30, end_s: 70 }] } };
    const cases: [Saved, string, Record<string, unknown>][] = [
      [cold, "cache", { items: 0 }], [cold, "cache", { items: 5000 }], [cold, "cache", { skew: 1.2 }],
      [lost, "orders", { failover: false }], [lost, "orders", { failover_s: 10 }], [lost, "orders", { lag_ms: 0 }],
      [dead, "lb", { check_every_s: 0 }], [dead, "lb", { fail_after: 1 }], [dead, "lb", { pass_after: 3 }],
    ];
    for (const [x, id, c] of cases) expect(of(tuned(x, id, c)), JSON.stringify(c)).not.toBe(of(x));
  }, 60_000);
  it("explains a cold cache", () => {
    const x = example("Cold cache");
    const v = verdict(x, study(x));
    expect(v.title).toBe("It breaks when Cache goes down");
    expect(v.detail.join(" ")).toMatch(/After Cache was back, Database still turned away about 14,000 calls/);
    expect(v.detail.join(" ")).toMatch(/Cache came back empty\. It answered [\d.]+% of reads at first, down from 9\d\.\d%/);
  });
  it("explains a lost primary", () => {
    const x = example("Lost primary");
    const v = verdict(x, study(x));
    expect(v.title).toBe("It breaks when Orders database loses its primary");
    expect(v.detail.join(" ")).toMatch(/They reached Orders database while it had no primary\. .*had no primary for about 30 s.*had not received \d+ confirmed writes/);
  });
  it("explains slow health checks", () => {
    const x = example("Lost primary");
    const v = verdict(x, study({ ...x, design: { ...x.design, faults: [{ node: "shop", effect: "lose", share: 0.5, start_s: 30, end_s: 90 }] } }));
    expect(v.detail.join(" ")).toMatch(/Load balancer sent [\d,]+ requests to machines that were gone/);
  });
  it("drills the loss of a primary", async () => {
    const r = (await runDrill(example("Lost primary"), ask, quiet))!;
    const row = r.rows.find((q) => q.what === "primary")!;
    // One request in five writes; the rest read from the replicas.
    expect(row.during).toBeGreaterThan(0.7);
    expect(row.during).toBeLessThan(0.9);
    expect(row.recovers).toBeGreaterThan(28);
    expect(row.recovers).toBeLessThan(35);
  }, 60_000);
  it("starts new parts realistic and leaves old files alone", () => {
    useStore.setState({ saved: BLANK, selection: [] });
    useStore.getState().add("load_balancer");
    useStore.getState().add("cache");
    expect(useStore.getState().saved.design.nodes.map((n) => n.config)).toMatchObject([{ check_every_s: 10 }, { items: 100_000 }]);
    expect(parseSaved({ design: { nodes: [{ id: "a", kind: "cache" }, { id: "b", kind: "load_balancer" }] } }).design.nodes.map((n) => n.config)).toMatchObject([{ items: 0 }, { check_every_s: 0 }]);
  });
});
