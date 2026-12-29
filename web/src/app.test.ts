import { beforeEach, describe, expect, it } from "vitest";
import { fromLink, parseSaved, toLink } from "./files";
import { LOOKS } from "./library";
import { KIND_ORDER, KINDS, whyNot } from "./model";
import { meets, percent, verdict } from "./results";
import { example, run, s, study } from "./testkit";
import { BLANK, EXAMPLES, fingerprint, useStore } from "./store";

beforeEach(() => useStore.setState({ saved: BLANK, past: [], future: [], selection: [], lastEdit: null, issues: [], notice: null }));

describe("the engine and the app agree", () => {
  it("accepts every part with the app's defaults", () => {
    for (const k of KIND_ORDER) {
      useStore.setState({ saved: BLANK, selection: [] });
      s().add("client");
      if (k !== "client") s().add(LOOKS.find((l) => l.kind === k)!.id);
      if (k === "client" || k === "load_balancer" || k === "dns") s().add("service");
      if (k === "client") s().connect("client", "service");
      const a = run(s().saved);
      expect("study" in a, `${k}: ${JSON.stringify(a)}`).toBe(true);
    }
  });
  it("reads settings the way the app wrote them", () => {
    // The engine ignores names it does not know, so a typo would be silent.
    const base = example("Ticket site");
    const before = study(base).first.summary;
    const tweak = (id: string, key: string, v: number) => study({ ...base, design: { ...base.design, nodes: base.design.nodes.map((n) => (n.id === id ? { ...n, config: { ...n.config, [key]: v } } : n)) } }).first.summary;
    for (const [id, key, v] of [["db", "connections", 40], ["db", "write_ms", 30], ["db", "queue_limit", 5], ["db", "cv", 3], ["app", "timeout_ms", 50], ["app", "service_ms", 40], ["app", "instances", 1], ["users", "write_ratio", 0], ["users", "timeout_ms", 100]] as const) {
      expect(tweak(id, key, v), `${id}.${key}`).not.toEqual(before);
    }
    // Retries only show where calls fail, as they do at the payment API.
    const shop = example("Slow payment provider");
    const retrying = { ...shop, design: { ...shop.design, nodes: shop.design.nodes.map((n) => (n.id === "shop" ? { ...n, config: { ...n.config, retries: 3 } } : n)) } };
    expect(study(retrying).first.summary).not.toEqual(study(shop).first.summary);
  });
});

describe("the verdict", () => {
  it("names the database when the ticket site breaks, and the queue fixes it", () => {
    const broken = verdict(example("Ticket site"), study(example("Ticket site")));
    expect(broken).toMatchObject({ state: "breaks", title: "It breaks at Database", node: "db" });
    expect(broken.detail).toContain("App filled up because its slots were waiting for Database.");
    const fixed = verdict(example("Ticket site with a queue"), study(example("Ticket site with a queue")));
    expect(fixed.state).toBe("holds");
    expect(fixed.detail.join(" ")).toMatch(/held up to [\d,]+ messages/);
  });
  it("blames a crash on the crashed part", () => {
    expect(verdict(example("Cache outage"), study(example("Cache outage"))).title).toBe("It breaks when Cache goes down");
  });
  it("connects a jam to the slowdown that caused it", () => {
    const v = verdict(example("Slow payment provider"), study(example("Slow payment provider")));
    expect(v.title).toBe("It breaks at Shop");
    expect(v.detail).toContain("That was while Payment API was slowed down 12 times.");
  });
  it("never rounds a failure away", () => {
    expect(percent(0.99999)).toBe("99.99%");
    expect(percent(1)).toBe("100%");
  });
  it("judges targets on the cautious end", () => {
    const e = { mean: 100, low: 90, high: 110 };
    expect(meets(105, e, "lower")).toBe(false);
    expect(meets(110, e, "lower")).toBe(true);
    expect(meets(95, e, "higher")).toBe(false);
    expect(meets(null, e, "higher")).toBe(null);
  });
});

describe("editing", () => {
  it("adds, connects, deletes and undoes", () => {
    s().add("client");
    s().add("service");
    s().add("database");
    expect(s().saved.design.edges.map((e) => [e.from, e.to])).toEqual([["client", "service"], ["service", "database"]]);
    s().remove(["service"]);
    expect(s().saved.design.edges).toEqual([]);
    s().undo();
    expect(s().saved.design.edges.length).toBe(2);
    s().redo();
    expect(s().saved.design.nodes.length).toBe(2);
  });
  it("treats typing in one box as one change", () => {
    s().add("service");
    const steps = s().past.length;
    for (const v of [1, 12, 120]) s().updatePart("service", { config: { ...KINDS.service.defaults, service_ms: v } }, "service.service_ms");
    expect(s().past.length).toBe(steps + 1);
  });
  it("refuses loops and explains why", () => {
    const d = example("Checkout") ?? example("Slow payment provider");
    expect(whyNot(d.design, "db", "shop")).toMatch(/cannot call/);
    expect(whyNot(d.design, "shop", "users")).toMatch(/traffic source/);
    const chain = parseSaved({ design: { nodes: ["a", "b"].map((id) => ({ id, kind: "service" })), edges: [{ id: "x", from: "a", to: "b" }] } });
    expect(whyNot(chain.design, "b", "a")).toMatch(/loop/);
  });
  it("knows that moving a part does not change the result", () => {
    const a = example("Ticket site");
    const moved = { ...a, design: { ...a.design, nodes: a.design.nodes.map((n) => ({ ...n, x: n.x + 50, name: "x" })) } };
    expect(fingerprint(moved)).toBe(fingerprint(a));
    expect(fingerprint({ ...a, runs: 9 })).not.toBe(fingerprint(a));
  });
});

describe("files and links", () => {
  it("survive a round trip", async () => {
    for (const x of EXAMPLES) {
      expect(parseSaved(JSON.parse(JSON.stringify(x)))).toEqual(x);
      const link = await toLink(x, "https://example.org/app/#old");
      expect(link.startsWith("https://example.org/app/#d=")).toBe(true);
      expect(await fromLink(new URL(link).hash)).toEqual(x);
    }
  });
  it("drop anything unexpected", async () => {
    const odd = parseSaved({ design: { nodes: [{ id: "a", kind: "service", evil: "<script>", config: { instances: "9", cv: null, extra: 1, service_ms: 3 } }], edges: [{ id: "e", from: "a", to: "ghost" }], faults: [{ node: "ghost", effect: "crash" }] } });
    expect(odd.design.nodes[0].config).toEqual({ ...KINDS.service.defaults, service_ms: 3 });
    expect(odd.design.nodes[0]).not.toHaveProperty("evil");
    expect([odd.design.edges, odd.design.faults]).toEqual([[], []]);
    expect(() => parseSaved({ design: { nodes: [{ id: "a", kind: "toString" }] } })).toThrow(/does not know/);
    expect(() => parseSaved(null)).toThrow(/not an Arch Simulator design/);
    expect(await fromLink("#nothing")).toBe(null);
    await expect(fromLink("#d=AAAA")).rejects.toThrow();
  });
});
