import { beforeEach, describe, expect, it } from "vitest";
import { advice } from "./advice";
import { changes } from "./changes";
import { parseSaved } from "./files";
import { BOXES, lookOf, LOOKS } from "./library";
import { inside, KINDS, regroup, type Saved } from "./model";
import { story } from "./moments";
import { page } from "./page";
import { mermaid } from "./report";
import { percent, verdict } from "./results";
import { hundred } from "./Story";
import { example, run, s, study } from "./testkit";
import { BLANK, EXAMPLES, useStore } from "./store";
import { ideas } from "./tests";

beforeEach(() => useStore.setState({ saved: BLANK, past: [], future: [], selection: [], lastEdit: null, issues: [], notice: null }));
const one = (x: Saved): Saved => ({ ...x, runs: 1 });
const once = (x: Saved) => study(one(x));

describe("the library", () => {
  it("only sets what its kind of part has, and every entry runs", () => {
    expect(new Set(LOOKS.map((l) => l.id)).size).toBe(LOOKS.length);
    for (const l of LOOKS) {
      const known = { ...KINDS[l.kind].defaults, ...KINDS[l.kind].fresh, items: 0, skew: 0 };
      for (const k of Object.keys(l.config ?? {})) expect(known, `${l.id}.${k}`).toHaveProperty(k);
      useStore.setState({ saved: BLANK, selection: [] });
      if (l.kind !== "client") s().add("client");
      s().add(l.id);
      if (["client", "load_balancer", "dns"].includes(l.kind)) s().add("service");
      const mine = s().saved.design.nodes.find((n) => lookOf(n).id === l.id)!;
      if (l.kind === "client") s().connect(mine.id, "service");
      const x = { ...s().saved, runs: 1, run: { ...s().saved.run, duration_s: 5, warmup_s: 0 } };
      expect("study" in run(x), `${l.id}: ${JSON.stringify(run(x)).slice(0, 200)}`).toBe(true);
      expect(parseSaved(JSON.parse(JSON.stringify(x)))).toEqual(x);
    }
  });
});

describe("boxes", () => {
  it("hold what is drawn inside them, also in each other", () => {
    s().add("service", 100, 100);
    s().select([]);
    s().addBox("cluster");
    const box = s().saved.design.groups[0];
    expect(s().saved.design.nodes[0].group).toBeUndefined();
    s().place(new Map([[box.id, { x: 50, y: 50, w: 400, h: 300 }]]));
    expect(s().saved.design.nodes[0].group).toBe(box.id);
    s().addBox("region", 0, 0);
    const region = s().saved.design.groups[1];
    s().place(new Map([[region.id, { x: 0, y: 0, w: 900, h: 700 }]]));
    expect(s().saved.design.groups[0].group).toBe(region.id);
    expect(inside(s().saved.design, region.id).sort()).toEqual([box.id, "service"].sort());
    s().place(new Map([["service", { x: 600, y: 500 }]]));
    expect(s().saved.design.nodes[0].group).toBe(region.id);
    s().remove([region.id]);
    expect(s().saved.design.nodes.length).toBe(1);
    expect(s().saved.design.nodes[0].group).toBeUndefined();
    s().undo();
    expect(s().saved.design.nodes[0].group).toBe(region.id);
  });
  it("can be drawn around a selection", () => {
    s().add("client", 0, 0);
    s().add("service", 300, 0);
    s().add("database", 600, 0);
    s().select(["service", "database"]);
    s().addBox("zone");
    expect(s().saved.design.nodes.map((n) => n.group)).toEqual([undefined, "zone", "zone"]);
  });
  it("matter to the engine", () => {
    const x = example("Machine failure");
    const roomy = { ...x, design: { ...x.design, groups: x.design.groups.map((g) => ({ ...g, config: { ...g.config, replace_s: 5, notice_s: 5 } })) } };
    expect(once(roomy).success_rate!.mean).toBeGreaterThan(once(x).success_rate!.mean);
    expect(changes(x, roomy).length).toBe(2);
  }, 30_000);
  it("take their faults with them, and refuse the wrong ones", () => {
    const x = example("Machine failure");
    useStore.setState({ saved: x });
    s().remove(["cluster"]);
    expect(s().saved.design.faults).toEqual([]);
    const odd = parseSaved({ design: { nodes: [{ id: "a", kind: "service" }], groups: [{ id: "g", kind: "zone" }, { id: "a", kind: "zone" }, { id: "z", kind: "moon" }], faults: [{ node: "g", effect: "primary" }, { node: "g", effect: "crash" }, { node: "a", effect: "cut" }] } });
    expect(odd.design.groups.map((g) => g.id)).toEqual(["g"]);
    expect(odd.design.faults.map((f) => f.effect)).toEqual(["crash"]);
  });
  it("in the examples match the drawing", () => {
    for (const x of EXAMPLES) expect(regroup(x.design), x.name).toBe(x.design);
  });
  it("every box kind can be added", () => {
    for (const b of BOXES) s().addBox(b.kind, 0, 0);
    expect(s().saved.design.groups.length).toBe(4);
  });
});

describe("explaining a run", () => {
  const told = (name: string) => { const x = one(example(name)); const r = study(x); return { x, r, v: verdict(x, r), m: story(x, r.first) }; };
  it("tells a region failure in the order it happened", () => {
    const { v, m } = told("Region failover");
    expect(v).toMatchObject({ title: "It breaks when Region A goes down", node: "region-a" });
    const at = (t: RegExp) => m.find((x) => t.test(x.text))!.at;
    const order = [/^Region A goes down/, /notice that Load balancer A/, /Everyone gets an answer again/, /^Region A is back/, /Load balancer A passes/].map(at);
    expect(order).toEqual([...order].sort((a, b) => a - b));
    expect(m.length).toBeLessThanOrEqual(14);
  }, 30_000);
  it("names a bad release, a dead machine and a hot key", () => {
    expect(told("Bad release").v.title).toBe("It breaks when Shop gets a bad release");
    expect(told("Machine failure").v.title).toBe("It loses requests when Kubernetes loses a machine");
    expect(told("Viral post").v.title).toBe("One partition of Posts is over its limit");
  }, 30_000);
  it("says so when a system does not recover, and stays quiet when nothing happens", () => {
    expect(told("Retry storm").m.at(-1)!.text).toMatch(/has not recovered by the end: 100%/);
    const calm = one({ ...example("Bad release"), design: { ...example("Bad release").design, faults: [] } });
    expect(story(calm, study(calm).first)).toEqual([]);
    expect(advice(calm, study(calm), verdict(calm, study(calm)))).toEqual([]);
  }, 30_000);
  it("counts out 100 requests without losing a failure", () => {
    for (const n of ["Region failover", "Ticket site", "Machine failure", "Product page"]) {
      const h = hundred(told(n).r.first);
      expect(h.ok + h.bad.reduce((a, [, c]) => a + c, 0), n).toBe(100);
    }
    const r = structuredClone(told("Ticket site").r.first);
    r.summary = { ...r.summary, succeeded: 1_000_000, failed: 1, failures: [{ node: "app", reason: "error", count: 1 }] };
    expect(hundred(r)).toMatchObject({ ok: 99, few: true });
    expect(percent(1_000_000 / 1_000_001)).not.toBe("100%");
  }, 30_000);
});

describe("processor cores", () => {
  const busy = (cores: number): Saved => one(parseSaved({
    design: {
      nodes: [
        { id: "u", kind: "client", name: "Users", config: { traffic: { mode: "open", rate: 500, shape: { type: "steady" } }, write_ratio: 0, timeout_ms: 1000, retries: 0, backoff_ms: 100 } },
        { id: "d", kind: "database", name: "Orders", config: { connections: 20, read_ms: 5, cv: 0.3, queue_limit: 100, cores } },
      ],
      edges: [{ id: "e", from: "u", to: "d" }],
    }, run: { duration_s: 30, warmup_s: 3, seed: 1 },
  }));
  it("are named when they are the limit, with advice that fits", () => {
    const x = busy(2);
    const r = study(x);
    const v = verdict(x, r);
    expect(v).toMatchObject({ state: "breaks", title: "It breaks at Orders" });
    expect(v.detail.join(" ")).toMatch(/processor of Orders was fully busy/);
    expect(story(x, r.first).map((m) => m.text).join(" ")).toMatch(/processor of Orders is fully busy/);
    expect(story(x, r.first).map((m) => m.text).join(" ")).not.toMatch(/usual/);
    expect(story(x, r.first).at(-1)!.text).toMatch(/has not recovered/);
    expect(advice(x, r, v).map((a) => a.title)[0]).toBe("Make each request cheaper");
    const more = ideas(x).find((i) => /processor cores instead/.test(i.label))!;
    const slots = ideas(x).find((i) => /queries at once instead/.test(i.label))!;
    expect(study(more.saved).success_rate!.mean).toBe(1);
    expect(study(slots.saved).success_rate!.mean).toBeLessThan(0.9);
    expect(page(x, r)).not.toMatch(/undefined|NaN/);
  });
  it("change nothing for designs made before them", () => {
    expect(busy(0).design.nodes[1].config.cores).toBe(0);
    expect(study(busy(0)).success_rate!.mean).toBe(1);
    for (const x of EXAMPLES) for (const n of x.design.nodes) if ("cores" in n.config) expect(n.config.cores).toBe(0);
  });
});

describe("the report page", () => {
  it("cannot run anything hidden in a shared design", () => {
    const bad = '"><img src=x onerror=alert(1)><script>alert(1)</script>';
    const x = example("Machine failure");
    const evil = one(parseSaved({ ...x, name: bad, about: bad, currency: bad, design: { ...x.design, nodes: x.design.nodes.map((n) => ({ ...n, name: bad, cost: 3 })), groups: x.design.groups.map((g) => ({ ...g, name: bad })) } }));
    const html = page(evil, study(evil));
    expect(html).not.toMatch(/<script|<img/i);
    expect(html).toContain("default-src 'none'");
  }, 30_000);
  it("is complete for every example", () => {
    for (const x of ["Online shop", "Viral post", "Product page"].map(example)) {
      const html = page(one(x), once(x));
      expect(html, x.name).not.toMatch(/undefined|NaN|\[object|>null</);
      for (const n of x.design.nodes) expect(html).toContain(n.name.split(" ")[0]);
      expect(mermaid(x).match(/subgraph/g)?.length ?? 0).toBe(x.design.groups.length);
      expect(mermaid(x).match(/\bend\b/g)?.length ?? 0).toBeGreaterThanOrEqual(x.design.groups.length);
    }
  }, 60_000);
});

describe("suggested changes", () => {
  it("never mix up what a gateway keeps apart", () => {
    expect(ideas(example("Online shop")).filter((i) => i.part === "gateway").map((i) => i.label).join()).not.toMatch(/least busy/);
    const x = example("Machine failure");
    const two = { ...x, design: { ...x.design, edges: [...x.design.edges, { ...x.design.edges[1], id: "second", to: "db" }] } };
    expect(ideas(two).map((i) => i.label).join()).toMatch(/Load balancer: send to the least busy/);
  });
  it("are all things the engine accepts", () => {
    for (const x of EXAMPLES) for (const i of ideas(x)) {
      const a = run({ ...i.saved, runs: 1, run: { ...x.run, duration_s: 1, warmup_s: 0 } });
      expect("study" in a, `${x.name}, ${i.label}: ${JSON.stringify(a).slice(0, 200)}`).toBe(true);
    }
  }, 60_000);
});
