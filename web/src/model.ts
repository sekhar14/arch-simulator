/** What a design is made of. Mirrors crates/engine/src/model.rs. */

export type KindName = "client" | "load_balancer" | "service" | "cache" | "database" | "queue" | "external" | "dns" | "function" | "stream" | "store";
export type Shape =
  | { type: "steady" }
  | { type: "spike"; multiplier: number; start_s: number; end_s: number }
  | { type: "ramp"; to_rate: number; start_s: number; end_s: number }
  | { type: "pulse"; multiplier: number; every_s: number; for_s: number }
  | { type: "wave"; low: number; period_s: number }
  | { type: "recorded"; points: [number, number][] };
export type Traffic = { mode: "open"; rate: number; shape: Shape } | { mode: "closed"; users: number; think_ms: number };
export type Config = { [key: string]: number | string | boolean | Traffic };

export interface Part {
  id: string;
  name: string;
  kind: KindName;
  x: number;
  y: number;
  config: Config;
  /** A month of one machine, or 1,000 calls to an external API. */
  cost: number;
  /** Which entry of the library it was made from. */
  look?: string;
  /** The innermost box it sits in. */
  group?: string;
}
export interface Wire {
  id: string;
  from: string;
  to: string;
  latency_ms: number;
  probability: number;
  /** The caller carries on without this call when it fails. */
  optional: boolean;
  /** Calls at once; 0 for no limit. */
  limit: number;
}
export type BoxKind = "region" | "zone" | "network" | "cluster";
export interface ClusterConfig { machines: number; max_machines: number; cpu: number; machine_start_s: number; notice_s: number; replace_s: number }
/** Drawn around parts. What lies inside its frame belongs to it. */
export interface Box {
  id: string;
  name: string;
  kind: BoxKind;
  x: number;
  y: number;
  w: number;
  h: number;
  group?: string;
  config: ClusterConfig;
  /** A month of one machine of a cluster. */
  cost: number;
}
export const CLUSTER: ClusterConfig = { machines: 3, max_machines: 0, cpu: 4, machine_start_s: 120, notice_s: 50, replace_s: 300 };
export type Fault = { node: string; start_s: number; end_s: number } & (
  | { effect: "crash" }
  | { effect: "slow"; factor: number }
  | { effect: "errors"; rate: number }
  | { effect: "lose"; share: number }
  | { effect: "primary" }
  | { effect: "machines"; count: number }
  | { effect: "release"; errors: number }
  | { effect: "cut" }
  | { effect: "delay"; ms: number }
);
export interface Design {
  nodes: Part[];
  edges: Wire[];
  faults: Fault[];
  groups: Box[];
}
export interface RunSettings {
  seed: number;
  duration_s: number;
  warmup_s: number;
}
/** What the design has to achieve. Null means no target. */
export interface Targets {
  success: number | null;
  p99_ms: number | null;
}
export interface Saved {
  version: 1;
  name: string;
  about: string;
  design: Design;
  run: RunSettings;
  runs: number;
  targets: Targets;
  currency: string;
}

export interface Field {
  key: string;
  label: string;
  unit?: string;
  min: number;
  max: number;
  whole?: boolean;
  /** Stored as 0-1, shown as a percentage. */
  percent?: boolean;
  help?: string;
}
export interface KindInfo {
  title: string;
  what: string;
  defaults: Config;
  /** Where new parts differ. The defaults stay as they are, so that older
   *  files keep their results. */
  fresh?: Config;
  fields: Field[];
  calls: boolean;
}

const f = (key: string, label: string, min: number, max: number, rest: Partial<Field> = {}): Field => ({ key, label, min, max, ...rest });
const DAY = 86_400_000;
const spread = f("cv", "Variation", 0, 10, { help: "0 is always the same, 1 is very uneven" });
const patience = [
  f("timeout_ms", "Give up after", 0, DAY, { unit: "ms", help: "0 waits for ever" }),
  f("retries", "Retries", 0, 20, { whole: true }),
  f("backoff_ms", "Wait before retry", 0, DAY, { unit: "ms", help: "Doubles each time" }),
];
const line = f("queue_limit", "Waiting line", 0, 4_000_000_000, { whole: true, help: "Requests beyond this are turned away" });

export const KINDS: Record<KindName, KindInfo> = {
  client: {
    title: "Traffic",
    what: "People or systems sending requests",
    calls: true,
    defaults: { traffic: { mode: "open", rate: 100, shape: { type: "steady" } }, write_ratio: 0.1, timeout_ms: 2000, retries: 0, backoff_ms: 100, breaker: 0, breaker_s: 10 },
    fields: [f("write_ratio", "Writes", 0, 1, { percent: true, unit: "%" }), ...patience],
  },
  load_balancer: {
    title: "Load balancer",
    what: "Shares requests between the parts it connects to",
    calls: true,
    defaults: { policy: "round_robin", health_checks: true, check_every_s: 0, fail_after: 3, pass_after: 1, rate_limit: 0, burst: 100 },
    fresh: { check_every_s: 10 },
    fields: [],
  },
  service: {
    title: "Service",
    what: "Your code. Holds a slot while it waits for the parts it calls",
    calls: true,
    defaults: { instances: 2, concurrency: 16, service_ms: 10, cv: 0.5, queue_limit: 200, parallel: false, max_instances: 0, scale_target: 0.6, start_s: 30, shrink_s: 300, cpu: 0.5, cores: 0, work_cpu: 1, timeout_ms: 1000, retries: 0, backoff_ms: 50, breaker: 0, breaker_s: 10 },
    fresh: { cores: 1 },
    fields: [
      f("instances", "Instances", 1, 100_000, { whole: true }),
      f("concurrency", "Slots per instance", 1, 100_000, { whole: true, help: "Requests each one handles at once" }),
      f("service_ms", "Own work", 0, DAY, { unit: "ms", help: "Without the time spent waiting on other parts" }),
      spread,
      line,
      ...patience,
    ],
  },
  cache: {
    title: "Cache",
    what: "Answers hits itself, passes misses and writes on",
    calls: true,
    defaults: { hit_ratio: 0.8, latency_ms: 1, cv: 0.5, concurrency: 256, queue_limit: 1000, bypass: false, items: 0, skew: 0.8 },
    fresh: { items: 100_000 },
    fields: [
      f("hit_ratio", "Hit rate", 0, 1, { percent: true, unit: "%" }),
      f("latency_ms", "Lookup time", 0, DAY, { unit: "ms" }),
      spread,
      f("concurrency", "Slots", 1, 1_000_000, { whole: true }),
      line,
    ],
  },
  database: {
    title: "Database",
    what: "Writes go to the primary, reads to replicas if there are any",
    calls: false,
    defaults: { replicas: 0, connections: 20, read_ms: 5, write_ms: 10, cv: 0.8, queue_limit: 200, failover: true, failover_s: 30, lag_ms: 0, cores: 0, read_cpu: 1, write_cpu: 0.1 },
    fresh: { cores: 4 },
    fields: [
      f("replicas", "Read replicas", 0, 1000, { whole: true }),
      f("connections", "Queries at once", 1, 100_000, { whole: true, help: "On each machine" }),
      f("read_ms", "Read time", 0, DAY, { unit: "ms", help: "One query alone, at a quiet moment" }),
      f("write_ms", "Write time", 0, DAY, { unit: "ms" }),
      spread,
      line,
    ],
  },
  queue: {
    title: "Queue",
    what: "Accepts at once; its workers do the work later",
    calls: true,
    defaults: { max_depth: 10_000, workers: 8, work_ms: 5, cv: 0.5, timeout_ms: 5000, retries: 3, backoff_ms: 200, breaker: 0, breaker_s: 10 },
    fields: [
      f("max_depth", "Holds up to", 0, 4_000_000_000, { whole: true, unit: "msgs" }),
      f("workers", "Workers", 1, 100_000, { whole: true }),
      f("work_ms", "Work per message", 0, DAY, { unit: "ms" }),
      spread,
      ...patience,
    ],
  },
  external: {
    title: "External API",
    what: "Someone else's service, which can be slow or fail",
    calls: false,
    defaults: { latency_ms: 120, cv: 0.6, error_rate: 0.01, max_concurrent: 0, rate_limit: 0, burst: 100 },
    fields: [
      f("latency_ms", "Answers in", 0, DAY, { unit: "ms" }),
      spread,
      f("error_rate", "Errors", 0, 1, { percent: true, unit: "%" }),
      f("max_concurrent", "Calls at once", 0, 1_000_000, { whole: true, help: "0 means no limit" }),
    ],
  },
  dns: {
    title: "DNS",
    what: "Tells callers which address to use",
    calls: true,
    defaults: { policy: "round_robin", ttl_s: 60, lookup_ms: 20, resolvers: 1000, health_checks: true, check_every_s: 30, fail_after: 3, pass_after: 3 },
    fields: [
      f("ttl_s", "Answers are kept for", 0, 864_000, { unit: "s", help: "Callers use an old answer until this runs out" }),
      f("lookup_ms", "A lookup takes", 0, DAY, { unit: "ms" }),
      f("resolvers", "Resolvers that ask it", 1, 1_000_000, { whole: true, help: "Each one remembers the answer for everyone behind it" }),
    ],
  },
  function: {
    title: "Function",
    what: "Code that runs on demand, one request per copy",
    calls: true,
    defaults: { max_copies: 1000, service_ms: 50, cv: 0.5, cold_ms: 400, keep_s: 300, ready: 0, parallel: false, timeout_ms: 3000, retries: 0, backoff_ms: 100, breaker: 0, breaker_s: 10 },
    fields: [
      f("service_ms", "Own work", 0, DAY, { unit: "ms", help: "Without the time spent waiting on other parts" }),
      spread,
      f("max_copies", "Copies at once", 1, 1_000_000, { whole: true, help: "Requests beyond this are turned away" }),
      f("cold_ms", "Starting a copy takes", 0, DAY, { unit: "ms" }),
      f("keep_s", "Idle copies stay for", 0, 86_400, { unit: "s" }),
      f("ready", "Copies always ready", 0, 1_000_000, { whole: true, help: "These never need a cold start" }),
      ...patience,
    ],
  },
  stream: {
    title: "Event stream",
    what: "Keeps events in order, in partitions read by one consumer each",
    calls: true,
    defaults: { partitions: 12, consumers: 4, work_ms: 5, cv: 0.5, hot: 0, max_depth: 1_000_000, timeout_ms: 5000, retries: 3, backoff_ms: 200, breaker: 0, breaker_s: 10 },
    fields: [
      f("partitions", "Partitions", 1, 1000, { whole: true, help: "Each is read by one consumer, in order" }),
      f("consumers", "Consumers", 1, 100_000, { whole: true, help: "More than there are partitions do nothing" }),
      f("work_ms", "Work per event", 0, DAY, { unit: "ms" }),
      spread,
      f("hot", "Events with the busiest key", 0, 1, { percent: true, unit: "%", help: "All of them go to the same partition" }),
      f("max_depth", "Holds up to", 0, 4_000_000_000, { whole: true, unit: "events" }),
      ...patience,
    ],
  },
  store: {
    title: "Partitioned store",
    what: "Data split over partitions, each with its own limit",
    calls: false,
    defaults: { partitions: 4, concurrency: 0, queue_limit: 100, read_ms: 5, write_ms: 8, cv: 0.5, read_limit: 3000, write_limit: 1000, hot: 0 },
    fields: [
      f("partitions", "Partitions", 1, 1000, { whole: true }),
      f("read_ms", "Read time", 0, DAY, { unit: "ms" }),
      f("write_ms", "Write time", 0, DAY, { unit: "ms" }),
      spread,
      f("hot", "Requests for the busiest item", 0, 1, { percent: true, unit: "%", help: "All of them go to the same partition" }),
      f("read_limit", "Reads per second", 0, 10_000_000, { help: "For each partition. 0 means no limit" }),
      f("write_limit", "Writes per second", 0, 10_000_000, { help: "For each partition. 0 means no limit" }),
      f("concurrency", "Requests at once", 0, 1_000_000, { whole: true, help: "In each partition. 0 means no limit" }),
    ],
  },
};
export const KIND_ORDER = Object.keys(KINDS) as KindName[];

/** Why two parts cannot be connected, or null when they can. */
export function whyNot(d: Design, from: string, to: string): string | null {
  const a = d.nodes.find((n) => n.id === from);
  const b = d.nodes.find((n) => n.id === to);
  if (!a || !b || a === b) return "Connect two different parts";
  if (!KINDS[a.kind].calls) return `${a.name} cannot call other parts`;
  if (b.kind === "client") return "Nothing can call a traffic source";
  if (d.edges.some((e) => e.from === from && e.to === to)) return "These are already connected";
  const seen = new Set<string>();
  const reaches = (id: string): boolean => {
    if (id === from) return true;
    if (seen.has(id)) return false;
    seen.add(id);
    return d.edges.some((e) => e.from === id && reaches(e.to));
  };
  return reaches(to) ? "That would make a loop, so a request would never finish" : null;
}

export function freeId(taken: Iterable<string>, base: string): string {
  const used = new Set(taken);
  for (let n = 1; ; n++) {
    const id = n === 1 ? base : `${base}-${n}`;
    if (!used.has(id)) return id;
  }
}

/** The highest rate the traffic asks for, in requests per second. */
export function peakRate(t: Traffic): number {
  if (t.mode === "closed") return 0;
  if (t.shape.type === "spike") return t.rate * Math.max(1, t.shape.multiplier);
  if (t.shape.type === "pulse") return t.rate * Math.max(1, t.shape.multiplier);
  if (t.shape.type === "ramp") return Math.max(t.rate, t.shape.to_rate);
  if (t.shape.type === "recorded") return Math.max(...t.shape.points.map((p) => p[1]));
  return t.rate;
}
export function scales(p: Part): boolean {
  return p.kind === "service" && (p.config.max_instances as number) > (p.config.instances as number);
}

/** One line about a part's size, shown on the board. */
export function sizeOf(p: Part): string {
  const c = p.config as Record<string, number>;
  const n = (v: number) => v.toLocaleString("en-US");
  switch (p.kind) {
    case "client": {
      const t = p.config.traffic as Traffic;
      if (t.mode === "closed") return `${n(t.users)} users`;
      if (t.shape.type === "spike") return `${n(t.rate)}/s, spikes to ${n(t.rate * t.shape.multiplier)}`;
      if (t.shape.type === "pulse") return `${n(t.rate)}/s, bursts of ${n(t.rate * t.shape.multiplier)}`;
      if (t.shape.type === "wave") return `${n(t.rate * t.shape.low)} to ${n(t.rate)}/s`;
      if (t.shape.type === "recorded") return `recorded, up to ${n(peakRate(t))}/s`;
      if (t.shape.type === "ramp") return `${n(t.rate)}/s, grows to ${n(t.shape.to_rate)}`;
      return `${n(t.rate)}/s`;
    }
    case "load_balancer":
      return { round_robin: "takes turns", least_outstanding: "picks the least busy", random: "picks at random", weighted: "shares by weight", failover: "first that works" }[p.config.policy as string] ?? "";
    case "service":
      return `${n(c.instances)}${scales(p) ? ` to ${n(c.max_instances)}` : ""} x ${n(c.concurrency)} slots, ${n(c.service_ms)} ms`;
    case "cache":
      return `${n(Math.round(c.hit_ratio * 1000) / 10)}% hits, ${n(c.latency_ms)} ms`;
    case "database":
      return `${n(c.connections)} at once${c.cores ? `, ${n(c.cores)} cores` : ""}${c.replicas ? `, ${n(c.replicas)} replica${c.replicas > 1 ? "s" : ""}` : ""}`;
    case "queue":
      return `${n(c.workers)} workers, ${n(c.work_ms)} ms`;
    case "external":
      return `${n(c.latency_ms)} ms, ${n(Math.round(c.error_rate * 1000) / 10)}% errors`;
    case "dns":
      return `${p.config.policy === "failover" ? "first that works" : p.config.policy === "weighted" ? "shares by weight" : "takes turns"}, kept ${n(c.ttl_s)} s`;
    case "function":
      return `up to ${n(c.max_copies)}, ${n(c.service_ms)} ms`;
    case "stream":
      return `${n(c.partitions)} partitions, ${n(c.consumers)} consumers`;
    case "store":
      return `${n(c.partitions)} partition${c.partitions > 1 ? "s" : ""}, ${n(c.read_ms)} ms`;
  }
}

/** The boxes around a part or box, innermost first. */
export function around(d: Design, group: string | undefined): Box[] {
  const out: Box[] = [];
  for (let g = d.groups.find((x) => x.id === group); g && !out.includes(g); g = d.groups.find((x) => x.id === g!.group)) out.push(g);
  return out;
}
export const clusterOf = (d: Design, p: Part) => (p.kind === "service" ? around(d, p.group).find((g) => g.kind === "cluster") : undefined);

const PART = { w: 190, h: 116 };
/** Works out from the drawing what sits in which box: the smallest frame
 *  around its middle. */
export function regroup(d: Design): Design {
  const size = (g: Box) => g.w * g.h;
  const home = (x: number, y: number, over: number, self?: string) =>
    d.groups.filter((g) => g.id !== self && size(g) > over && x > g.x && x < g.x + g.w && y > g.y && y < g.y + g.h).sort((a, b) => size(a) - size(b))[0]?.id;
  let same = true;
  const put = <T extends { group?: string }>(o: T, group: string | undefined): T => {
    if (o.group === group) return o;
    same = false;
    const { group: _, ...rest } = o;
    return (group ? { ...rest, group } : rest) as T;
  };
  const nodes = d.nodes.map((p) => put(p, home(p.x + PART.w / 2, p.y + PART.h / 2, 0)));
  const groups = d.groups.map((g) => put(g, home(g.x + g.w / 2, g.y + g.h / 2, size(g), g.id)));
  return same ? d : { ...d, nodes, groups };
}
/** Everything inside a box, at any depth. */
export function inside(d: Design, box: string): string[] {
  return [...d.nodes, ...d.groups].filter((x) => x.id !== box && around(d, x.group).some((g) => g.id === box)).map((x) => x.id);
}
export function nameOf(d: Design, id: string): string {
  const e = d.edges.find((e) => e.id === id);
  if (e) return `the connection from ${nameOf(d, e.from)} to ${nameOf(d, e.to)}`;
  return d.nodes.find((n) => n.id === id)?.name ?? d.groups.find((g) => g.id === id)?.name ?? id;
}
