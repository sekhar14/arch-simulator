/** Says in words what differs between two designs. */
import { faultText } from "./faults";
import { KINDS, nameOf, peakRate, type Part, type Saved, type Traffic } from "./model";

const EXTRA: Record<string, string> = {
  traffic: "Traffic", policy: "Sends requests to", health_checks: "Skips parts that are down", parallel: "Calls parts all at once",
  bypass: "Passed by when down", check_every_s: "Seconds between health checks", fail_after: "Failed checks to skip", pass_after: "Passed checks to use",
  items: "Items to fetch again after a crash", skew: "Popularity skew", failover: "Replica takes over", failover_s: "Seconds to take over", lag_ms: "Replication lag in ms", max_instances: "Most instances", scale_target: "Busy target", start_s: "Start time", shrink_s: "Scale-down hold",
  cpu: "Cores per instance", cores: "Processor cores", work_cpu: "Share of own work on the processor", read_cpu: "Share of reads on the processor", write_cpu: "Share of writes on the processor", ttl_s: "Seconds answers are kept",
  machines: "Machines", max_machines: "Most machines", machine_start_s: "Seconds to add a machine", notice_s: "Seconds to notice a dead machine", replace_s: "Seconds until its pods are replaced",
  breaker: "Circuit breaker", breaker_s: "Circuit breaker pause", rate_limit: "Rate limit", burst: "Burst",
};
/** Every setting that matters, in words. */
export function settings(p: Part): string {
  return Object.entries(p.config)
    .filter(([k, v]) => !(v === false || ((k === "breaker" || k === "rate_limit" || k === "max_instances" || k === "retries" || k === "items" || k === "check_every_s") && v === 0)))
    .filter(([k]) => !(k === "skew" && !p.config.items) && !((k === "fail_after" || k === "pass_after") && !p.config.check_every_s))
    .filter(([k]) => !(["failover", "failover_s", "lag_ms"].includes(k) && !p.config.replicas))
    .filter(([k]) => !(k === "breaker_s" && !p.config.breaker) && !(k === "burst" && !p.config.rate_limit) && !(["scale_target", "start_s", "shrink_s"].includes(k) && !p.config.max_instances))
    .filter(([k]) => !(k === "cpu" && !p.group) && !(["cores", "work_cpu", "read_cpu", "write_cpu"].includes(k) && !p.config.cores))
    .map(([k, v]) => { const label = KINDS[p.kind].fields.find((f) => f.key === k)?.label ?? EXTRA[k] ?? k; return v === true ? label.toLowerCase() : `${label.toLowerCase()} ${show(p, k, v)}`; })
    .join(", ");
}

function show(p: Part, key: string, v: unknown): string {
  if (key === "traffic") {
    const t = v as Traffic;
    if (t.mode === "closed") return `${t.users} users`;
    const s = t.shape;
    if (s.type === "recorded") return `recorded over ${s.points[s.points.length - 1][0]} s, up to ${peakRate(t)}/s`;
    if (s.type === "pulse") return `${t.rate}/s, ${s.multiplier} times that for ${s.for_s} s every ${s.every_s} s`;
    if (s.type === "wave") return `${t.rate}/s at the top, ${+(s.low * 100).toFixed(1)}% of it at the bottom, every ${s.period_s} s`;
    if (s.type === "spike") return `${t.rate}/s, ${s.multiplier} times that from ${s.start_s} to ${s.end_s} s`;
    if (s.type === "ramp") return `${t.rate}/s, growing to ${s.to_rate}/s from ${s.start_s} to ${s.end_s} s`;
    return `${t.rate}/s`;
  }
  if (typeof v === "boolean") return v ? "on" : "off";
  const f = KINDS[p.kind].fields.find((f) => f.key === key);
  if (f?.percent || key === "breaker" || key === "scale_target") return v === 0 && key === "breaker" ? "off" : `${+((v as number) * 100).toFixed(1)}%`;
  if (typeof v === "string") return v.replaceAll("_", " ");
  return `${v}${f?.unit ? ` ${f.unit}` : ""}`;
}

export function changes(from: Saved, to: Saved): string[] {
  const out: string[] = [];
  const old = new Map(from.design.nodes.map((n) => [n.id, n]));
  const name = (s: Saved, id: string) => nameOf(s.design, id);
  for (const p of to.design.nodes) {
    const q = old.get(p.id);
    if (!q || q.kind !== p.kind) { out.push(`Added ${p.name}`); continue; }
    for (const k of Object.keys(p.config)) {
      if (JSON.stringify(p.config[k]) === JSON.stringify(q.config[k])) continue;
      const label = KINDS[p.kind].fields.find((f) => f.key === k)?.label ?? EXTRA[k] ?? k;
      const [a, b] = [show(q, k, q.config[k]), show(p, k, p.config[k])];
      out.push(a === b ? `${p.name}: ${label.toLowerCase()} changed` : `${p.name}: ${label.toLowerCase()} ${a} to ${b}`);
    }
    const home = (s: Saved, g?: string) => (g ? name(s, g) : "no box");
    if (p.group !== q.group) out.push(`${p.name}: moved from ${home(from, q.group)} to ${home(to, p.group)}`);
    if (p.cost !== q.cost) out.push(`${p.name}: price ${q.cost} to ${p.cost}`);
  }
  for (const q of from.design.nodes) if (!to.design.nodes.some((p) => p.id === q.id && p.kind === q.kind)) out.push(`Removed ${q.name}`);
  for (const g of to.design.groups) {
    const q = from.design.groups.find((x) => x.id === g.id && x.kind === g.kind);
    if (!q) { out.push(`Added ${g.name}`); continue; }
    if (g.kind === "cluster") for (const k of Object.keys(g.config) as (keyof typeof g.config)[]) if (g.config[k] !== q.config[k]) out.push(`${g.name}: ${EXTRA[k === "cpu" ? "cpu" : k].toLowerCase().replace("instance", "machine")} ${q.config[k]} to ${g.config[k]}`);
    if (g.cost !== q.cost) out.push(`${g.name}: price ${q.cost} to ${g.cost}`);
  }
  for (const q of from.design.groups) if (!to.design.groups.some((g) => g.id === q.id && g.kind === q.kind)) out.push(`Removed ${q.name}`);
  const wires = (s: Saved) => new Map(s.design.edges.map((e) => [`${e.from}>${e.to}`, e]));
  const [a, b] = [wires(from), wires(to)];
  for (const [k, e] of b) {
    const o = a.get(k);
    const what = `${name(to, e.from)} to ${name(to, e.to)}`;
    if (!o) out.push(`Connected ${what}`);
    else if (o.latency_ms !== e.latency_ms || o.probability !== e.probability || o.optional !== e.optional || o.limit !== e.limit) out.push(`Changed the connection ${what}`);
  }
  for (const [k, e] of a) if (!b.has(k)) out.push(`Disconnected ${name(from, e.from)} from ${name(from, e.to)}`);
  const faults = (s: Saved) => s.design.faults.map((f) => `${name(s, f.node)} ${faultText(f)}, ${f.start_s} to ${f.end_s} s`);
  const [fa, fb] = [faults(from), faults(to)];
  for (const f of fb) if (!fa.includes(f)) out.push(`Planned fault: ${f}`);
  for (const f of fa) if (!fb.includes(f)) out.push(`Removed fault: ${f}`);
  if (JSON.stringify(from.run) !== JSON.stringify(to.run) || from.runs !== to.runs) out.push("Changed the run settings");
  return out;
}

/** Two results can only be compared when they faced the same traffic. */
export function sameCrowd(a: Saved, b: Saved): boolean {
  const key = (s: Saved) => JSON.stringify([s.run, s.design.nodes.filter((n) => n.kind === "client").map((n) => [n.id, n.config.traffic, n.config.write_ratio]), s.design.faults]);
  return key(a) === key(b);
}
