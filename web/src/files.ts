/** Saving, opening and sharing. Opened files and links are untrusted, so
 *  everything is rebuilt field by field; nothing unknown gets through. */
import { boxLook, lookOf, LOOKS } from "./library";
import { CLUSTER, KINDS, type Box, type BoxKind, type Config, type Design, type Fault, type KindName, type Part, type Saved, type Shape, type Traffic, type Wire } from "./model";

type Obj = Record<string, unknown>;
const obj = (v: unknown): Obj => (v && typeof v === "object" && !Array.isArray(v) ? (v as Obj) : {});
const list = (v: unknown): unknown[] => (Array.isArray(v) ? v.slice(0, 2000) : []);
const num = (v: unknown, or: number): number => (typeof v === "number" && Number.isFinite(v) ? v : or);
const text = (v: unknown, or: string, max = 80): string => (typeof v === "string" ? v.slice(0, max) : or);

function shape(v: unknown): Shape {
  const s = obj(v);
  if (s.type === "spike") return { type: "spike", multiplier: num(s.multiplier, 5), start_s: num(s.start_s, 20), end_s: num(s.end_s, 30) };
  if (s.type === "ramp") return { type: "ramp", to_rate: num(s.to_rate, 500), start_s: num(s.start_s, 10), end_s: num(s.end_s, 50) };
  if (s.type === "pulse") return { type: "pulse", multiplier: num(s.multiplier, 10), every_s: num(s.every_s, 30), for_s: num(s.for_s, 3) };
  if (s.type === "wave") return { type: "wave", low: num(s.low, 0.2), period_s: num(s.period_s, 60) };
  if (s.type === "recorded") {
    const points = list(s.points).flatMap((p): [number, number][] => (Array.isArray(p) ? [[num(p[0], 0), num(p[1], 0)]] : []));
    if (points.length) return { type: "recorded", points };
  }
  return { type: "steady" };
}
function traffic(v: unknown): Traffic {
  const t = obj(v);
  if (t.mode === "closed") return { mode: "closed", users: num(t.users, 100), think_ms: num(t.think_ms, 1000) };
  return { mode: "open", rate: num(t.rate, 100), shape: shape(t.shape) };
}
function config(kind: KindName, v: unknown): Config {
  const given = obj(v);
  const out: Config = {};
  for (const [k, d] of Object.entries(KINDS[kind].defaults)) {
    if (k === "traffic") out[k] = traffic(given[k]);
    else if (k === "policy") out[k] = ["round_robin", "least_outstanding", "random", "weighted", "failover"].includes(given[k] as string) ? (given[k] as string) : d;
    else if (typeof d === "boolean") out[k] = typeof given[k] === "boolean" ? (given[k] as boolean) : d;
    else out[k] = num(given[k], d as number);
  }
  return out;
}

export function parseSaved(input: unknown): Saved {
  const root = obj(input);
  if (!Array.isArray(obj(root.design).nodes)) throw new Error("This is not an Arch Simulator design.");
  const d = obj(root.design);
  const nodes: Part[] = list(d.nodes).map((v, i) => {
    const n = obj(v);
    const kind = n.kind as KindName;
    if (typeof kind !== "string" || !Object.hasOwn(KINDS, kind)) throw new Error(`This design uses a part this version does not know: "${text(n.kind, "?", 40)}".`);
    const id = text(n.id, `part-${i}`);
    const look = LOOKS.find((l) => l.id === n.look && l.kind === kind)?.id;
    const title = lookOf({ kind, look }).title;
    return {
      id, kind, name: text(n.name, title) || title, x: num(n.x, i * 240), y: num(n.y, 180), config: config(kind, n.config), cost: Math.max(0, num(n.cost, 0)),
      ...(look && look !== kind && { look }), ...(typeof n.group === "string" && { group: text(n.group, "") }),
    };
  });
  const ids = new Set(nodes.map((n) => n.id));
  if (ids.size !== nodes.length) throw new Error("Two parts in this design share an id.");
  const seen = new Set<string>();
  const edges: Wire[] = list(d.edges).flatMap((v, i) => {
    const e = obj(v);
    const w = { id: text(e.id, `wire-${i}`, 170), from: text(e.from, ""), to: text(e.to, ""), latency_ms: num(e.latency_ms, 1), probability: num(e.probability, 1), optional: e.optional === true, limit: Math.max(0, Math.floor(num(e.limit, 0))) };
    if (!ids.has(w.from) || !ids.has(w.to) || seen.has(w.id)) return [];
    seen.add(w.id);
    return [w];
  });
  const groups: Box[] = list(d.groups).flatMap((v, i): Box[] => {
    const g = obj(v);
    const kind = (["region", "zone", "network", "cluster"] as BoxKind[]).find((k) => k === g.kind);
    const id = text(g.id, `box-${i}`);
    if (!kind || ids.has(id) || seen.has(id)) return [];
    seen.add(id);
    const c = obj(g.config);
    const config = Object.fromEntries(Object.entries(CLUSTER).map(([k, d]) => [k, num(c[k], d)])) as unknown as typeof CLUSTER;
    return [{
      id, kind, name: text(g.name, boxLook(kind).title) || boxLook(kind).title, x: num(g.x, 0), y: num(g.y, 0), w: Math.max(200, num(g.w, 560)), h: Math.max(140, num(g.h, 320)),
      config, cost: Math.max(0, num(g.cost, 0)), ...(typeof g.group === "string" && { group: text(g.group, "") }),
    }];
  });
  const boxes = new Set(groups.map((g) => g.id));
  for (const x of [...nodes, ...groups]) if (x.group != null && !boxes.has(x.group)) delete x.group;
  const wires = new Set(edges.map((e) => e.id));
  const faults: Fault[] = list(d.faults).flatMap((v): Fault[] => {
    const x = obj(v);
    const base = { node: text(x.node, ""), start_s: num(x.start_s, 20), end_s: num(x.end_s, 30) };
    if (wires.has(base.node) && x.effect === "cut") return [{ ...base, effect: "cut" }];
    if (wires.has(base.node) && x.effect === "delay") return [{ ...base, effect: "delay", ms: num(x.ms, 100) }];
    if (boxes.has(base.node) && x.effect === "machines") return [{ ...base, effect: "machines", count: num(x.count, 1) }];
    if (boxes.has(base.node) && x.effect !== "crash" && x.effect !== "slow") return [];
    if (!ids.has(base.node) && !boxes.has(base.node)) return [];
    if (x.effect === "release") return [{ ...base, effect: "release", errors: num(x.errors, 0) }];
    if (x.effect === "crash") return [{ ...base, effect: "crash" }];
    if (x.effect === "primary") return [{ ...base, effect: "primary" }];
    if (x.effect === "errors") return [{ ...base, effect: "errors", rate: num(x.rate, 0.2) }];
    if (x.effect === "lose") return [{ ...base, effect: "lose", share: num(x.share, 0.5) }];
    if (x.effect === "slow") return [{ ...base, effect: "slow", factor: num(x.factor, 5) }];
    return [];
  });
  const design: Design = { nodes, edges, faults, groups };
  const run = obj(root.run);
  const t = obj(root.targets);
  return {
    version: 1,
    name: text(root.name, "Untitled design"),
    about: text(root.about, "", 400),
    design,
    run: { seed: Math.max(0, Math.floor(num(run.seed, 1))), duration_s: num(run.duration_s, 60), warmup_s: num(run.warmup_s, 5) },
    runs: Math.min(30, Math.max(1, Math.round(num(root.runs, 5)))),
    targets: { success: typeof t.success === "number" ? num(t.success, 0.99) : null, p99_ms: typeof t.p99_ms === "number" ? num(t.p99_ms, 500) : null },
    currency: text(root.currency, "$", 3),
  };
}

async function pipe(bytes: Uint8Array, through: CompressionStream | DecompressionStream, limit = Infinity): Promise<Uint8Array> {
  const reader = new Blob([bytes as BlobPart]).stream().pipeThrough(through as unknown as ReadableWritablePair<Uint8Array, Uint8Array>).getReader();
  const parts: Uint8Array[] = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > limit) throw new Error("This link is too large to open.");
    parts.push(value);
  }
  const out = new Uint8Array(size);
  let at = 0;
  for (const p of parts) { out.set(p, at); at += p.length; }
  return out;
}

/** The whole design travels in the part of the link browsers never send to a server. */
export async function toLink(saved: Saved, page: string): Promise<string> {
  const bytes = await pipe(new TextEncoder().encode(JSON.stringify(saved)), new CompressionStream("deflate-raw"));
  let s = "";
  for (const b of bytes) s += String.fromCharCode(b);
  return `${page.split("#")[0]}#d=${btoa(s).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "")}`;
}
export async function fromLink(hash: string): Promise<Saved | null> {
  const m = /^#d=([\w-]+)$/.exec(hash);
  if (!m) return null;
  const raw = Uint8Array.from(atob(m[1].replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));
  const bytes = await pipe(raw, new DecompressionStream("deflate-raw"), 5_000_000);
  return parseSaved(JSON.parse(new TextDecoder().decode(bytes)));
}

export function fileName(saved: Saved): string {
  return saved.name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "design";
}

export const designText = (saved: Saved) => JSON.stringify(saved, null, 2);
export function download(saved: Saved) {
  const url = URL.createObjectURL(new Blob([designText(saved)], { type: "application/json" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = `${fileName(saved)}.json`;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
