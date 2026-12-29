/** Questions answered by many simulations: how much can it take, what if a
 *  part fails, and which single change helps most. */
import { inside, peakRate, scales, type Fault, type Part, type Saved, type Traffic, type Wire } from "./model";
import { passes, shown, unsure, verdict, type Estimate, type Study } from "./results";

/** Runs one design. Null means stopped. */
export type Ask = (saved: Saved) => Promise<Study | null>;
export type Tell = (done: number, total: number) => void;

const few = (s: Saved): Saved => ({ ...s, runs: Math.min(3, Math.max(2, s.runs)) });
const withParts = (s: Saved, change: (p: Part) => Part): Saved => ({ ...s, design: { ...s.design, nodes: s.design.nodes.map(change) } });

export function scaled(saved: Saved, times: number): Saved {
  return withParts(saved, (p) => {
    if (p.kind !== "client") return p;
    const t = p.config.traffic as Traffic;
    let traffic: Traffic;
    if (t.mode === "closed") traffic = { ...t, users: Math.max(1, Math.round(t.users * times)) };
    else {
      const s = t.shape;
      const shape = s.type === "ramp" ? { ...s, to_rate: s.to_rate * times }
        : s.type === "recorded" ? { ...s, points: s.points.map(([a, b]): [number, number] => [a, b * times]) } : s;
      traffic = { ...t, rate: t.rate * times, shape };
    }
    return { ...p, config: { ...p.config, traffic } };
  });
}
export function peakOf(saved: Saved): number {
  return saved.design.nodes.filter((n) => n.kind === "client").reduce((sum, n) => sum + peakRate(n.config.traffic as Traffic), 0);
}

export interface Load { times: number; success: Estimate | null; p99: Estimate | null; ok: boolean }
export interface Limit {
  points: Load[];
  /** The most traffic that met the goal, and the least that did not, as multiples of today's. */
  holds: number | null;
  breaks: number | null;
  /** What gives way just past the limit. */
  why: string | null;
  node: string | null;
  /** Stopped because more traffic would take too long to simulate. */
  capped: boolean;
}

/** Climbs until the goal is missed, then narrows the gap to about 5%. */
export async function findLimit(saved: Saved, ask: Ask, tell: Tell, width = 3): Promise<Limit | null> {
  const points: Load[] = [];
  let capped = false;
  const missed: { times: number; study: Study }[] = [];
  let done = 0;
  const look = async (all: number[]): Promise<boolean> => {
    const studies = await Promise.all(all.map((t) => ask(few(scaled(saved, t)))));
    if (studies.some((s) => !s)) return false;
    // More runs where the first few cannot tell.
    const again = await Promise.all(studies.map((s, i) => (unsure(saved, s!) ? ask({ ...scaled(saved, all[i]), runs: 10 }) : s)));
    if (again.some((s) => !s)) return false;
    again.forEach((study, i) => {
      const s = study!;
      if (s.first.truncated) { capped = true; return; }
      const ok = passes(saved, s);
      points.push({ times: all[i], success: shown(s).success, p99: shown(s).p99, ok });
      if (!ok) missed.push({ times: all[i], study: s });
    });
    points.sort((a, b) => a.times - b.times);
    done += all.length;
    tell(done, Math.max(done + 4, 14));
    return true;
  };
  // Less traffic can fare worse, for example while everything is cold. Only a
  // miss above a level that passes is a limit.
  const failed = () => { const from = points.findIndex((p) => p.ok); return points.find((p, i) => !p.ok && i > from); };
  const climb = [0.5, 1, 1.5, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64];
  while (climb.length && !failed() && !capped) if (!(await look(climb.splice(0, width)))) return null;
  const down = [0.25, 0.1, 0.05, 0.02, 0.01];
  while (down.length && !points.some((p) => p.ok)) if (!(await look(down.splice(0, width)))) return null;
  for (let n = 0; n < 5; n++) {
    const hi = failed()?.times;
    const lo = points.filter((p) => p.ok && (hi == null || p.times < hi)).at(-1)?.times;
    if (hi == null || lo == null || hi / lo < 1.06) break;
    const step = (hi / lo) ** (1 / (width + 1));
    if (!(await look(Array.from({ length: width }, (_, i) => +(lo * step ** (i + 1)).toFixed(3))))) return null;
  }
  const hi = failed()?.times ?? null;
  const lo = points.filter((p) => p.ok && (hi == null || p.times < hi)).at(-1)?.times ?? null;
  const at = missed.find((m) => m.times === hi) ?? null;
  const v = at ? verdict(scaled(saved, at.times), at.study) : null;
  const why = at && v?.state === "holds" ? "Requests still succeed, but the slowest 1% take too long." : v ? v.detail.slice(0, 2).join(" ") : null;
  return { points, holds: lo, breaks: hi, why, node: v?.node ?? null, capped };
}

export interface Drill {
  part: string;
  what: "down" | "slow" | "lose" | "primary" | "machine";
  /** Share of requests that succeeded while it lasted, for the group of users that fared worst. */
  during: number;
  /** Seconds until things were normal again; null if they never were. */
  recovers: number | null;
}

/** Breaks one part at a time for a sixth of the run, starting at a third. */
export async function runDrill(saved: Saved, ask: Ask, tell: Tell): Promise<{ rows: Drill[]; from: number; to: number } | null> {
  const from = saved.run.duration_s / 3;
  const to = saved.run.duration_s / 2;
  const calm: Saved = { ...saved, runs: 1, design: { ...saved.design, faults: [] } };
  const plans: [{ id: string }, Drill["what"], Fault][] = saved.design.nodes.filter((n) => n.kind !== "client").flatMap((p) => {
    const base = { node: p.id, start_s: from, end_s: to };
    const out: [{ id: string }, Drill["what"], Fault][] = [[p, "down", { ...base, effect: "crash" }]];
    const n = p.config.instances as number;
    if (p.kind === "service" && n > 1) out.push([p, "lose", { ...base, effect: "lose", share: 1 / n }]);
    if (p.kind === "database" && (p.config.replicas as number) > 0) out.push([p, "primary", { ...base, end_s: saved.run.duration_s, effect: "primary" }]);
    if (p.kind !== "load_balancer" && p.kind !== "dns") out.push([p, "slow", { ...base, effect: "slow", factor: 10 }]);
    return out;
  });
  const clients = saved.design.nodes.filter((n) => n.kind === "client").map((n) => n.id);
  for (const g of saved.design.groups) {
    const base = { node: g.id, start_s: from, end_s: to };
    if (inside(saved.design, g.id).some((id) => saved.design.nodes.some((n) => n.id === id && !clients.includes(id)))) plans.push([g, "down", { ...base, effect: "crash" }]);
    if (g.kind === "cluster") plans.push([g, "machine", { ...base, end_s: saved.run.duration_s, effect: "machines", count: 1 }]);
  }
  let done = 0;
  const go = async (s: Saved) => { const r = await ask(s); tell(++done, plans.length + 1); return r; };
  const [normal, ...studies] = await Promise.all([go(calm), ...plans.map(([, , f]) => go({ ...calm, design: { ...calm.design, faults: [f] } }))]);
  if (!normal || studies.some((s) => !s)) return null;
  const usual = normal.first;
  const w0 = Math.floor(from / usual.window_s);
  const w1 = Math.ceil(to / usual.window_s);
  const rows = plans.map(([p, what], i): Drill => {
    const s = studies[i]!.first.series;
    // Each group of users by itself; the one that fares worst counts.
    const groups = studies[i]!.first.sources ?? [];
    const share = (s: typeof usual.series) => {
      let good = 0;
      let bad = 0;
      for (let w = w0; w < w1; w++) { good += s.succeeded_rps[w]; bad += s.failed_rps[w]; }
      return good + bad > 0 ? good / (good + bad) : null;
    };
    const shares = (groups.length ? groups.map((g) => g.series) : [s]).map(share).filter((x) => x != null);
    // One failure more than usual is luck in a small group.
    const calm = (w: number) => groups.every((g, k) => g.series.failed_rps[w] <= usual.sources![k].series.failed_rps[w] + 0.01 * g.series.offered_rps[w] + 1.5 / usual.window_s);
    const fine = (w: number) => calm(w) && s.failed_rps[w] <= usual.series.failed_rps[w] + 0.01 * s.offered_rps[w]
      && (s.p99_ms[w] ?? Infinity) <= Math.max(1, usual.series.p99_ms[w] ?? 0) * 2 + 5;
    let back: number | null = null;
    // A lost machine does not come back, so its clock starts at the loss.
    const stays = what === "primary" || what === "machine";
    const start = stays ? w0 + 1 : w1;
    for (let w = start; w < s.offered_rps.length - 2 && back == null; w++) if ((s.offered_rps[w] === 0 || fine(w)) && fine(w + 1) && fine(w + 2)) back = (w - (stays ? w0 : w1)) * usual.window_s;
    return { part: p.id, what, during: shares.length ? Math.min(...shares) : 0, recovers: back };
  });
  rows.sort((a, b) => a.during - b.during || (b.recovers ?? 1e9) - (a.recovers ?? 1e9));
  return { rows, from, to };
}

export interface Fix { label: string; part: string; saved: Saved; study: Study }

const n = (v: number) => (+v.toPrecision(3)).toLocaleString("en-US");

/** Single changes worth trying. Each keeps everything else as it is. */
export function ideas(saved: Saved): { label: string; part: string; saved: Saved }[] {
  const out: { label: string; part: string; saved: Saved }[] = [];
  const d = saved.design;
  for (const p of d.nodes) {
    const c = p.config as Record<string, number>;
    const put = (label: string, config: Record<string, number | boolean | string>) =>
      out.push({ label, part: p.id, saved: withParts(saved, (x) => (x === p ? { ...p, config: { ...p.config, ...config } } : x)) });
    const outgoing = d.edges.filter((e) => e.from === p.id);
    const targets = outgoing.map((e) => d.nodes.find((x) => x.id === e.to)!);
    if (c.retries > 0) put(`${p.name}: stop retrying`, { retries: 0 });
    else if (outgoing.length && c.retries === 0) put(`${p.name}: retry twice`, { retries: 2 });
    if (p.kind === "service") {
      if (c.cores > 0) put(`${p.name}: ${n(c.cores * 2)} processor cores on each instance instead of ${n(c.cores)}`, { cores: c.cores * 2 });
      if (scales(p)) put(`${p.name}: scale out twice as far, to ${n(c.max_instances * 2)}`, { max_instances: c.max_instances * 2 });
      put(`${p.name}: ${n(c.instances * 2)} instances instead of ${n(c.instances)}`, { instances: c.instances * 2, max_instances: scales(p) ? Math.max(c.max_instances, c.instances * 2) : c.max_instances });
      put(`${p.name}: ${n(c.concurrency * 2)} slots per instance instead of ${n(c.concurrency)}`, { concurrency: c.concurrency * 2 });
      if (c.service_ms > 0) put(`${p.name}: do its own work twice as fast`, { service_ms: c.service_ms / 2 });
      if (outgoing.length > 1 && !p.config.parallel) put(`${p.name}: call its parts all at once`, { parallel: true });
    }
    if (p.kind === "dns") {
      if (c.ttl_s > 10) put(`${p.name}: keep answers for ${n(c.ttl_s / 2)} s instead of ${n(c.ttl_s)}`, { ttl_s: c.ttl_s / 2 });
      if (p.config.health_checks && c.check_every_s > 10) put(`${p.name}: check health every 10 s instead of ${n(c.check_every_s)}`, { check_every_s: 10 });
      if (!p.config.health_checks) put(`${p.name}: skip parts that are down`, { health_checks: true });
    }
    if (p.kind === "function") {
      if (!c.ready) put(`${p.name}: keep 10 copies ready`, { ready: Math.min(10, c.max_copies) });
      put(`${p.name}: ${n(c.max_copies * 2)} copies at once instead of ${n(c.max_copies)}`, { max_copies: c.max_copies * 2 });
      if (c.service_ms > 0) put(`${p.name}: do its own work twice as fast`, { service_ms: c.service_ms / 2 });
      if (outgoing.length > 1 && !p.config.parallel) put(`${p.name}: call its parts all at once`, { parallel: true });
    }
    if (p.kind === "stream") {
      if (c.consumers < c.partitions) put(`${p.name}: ${n(Math.min(c.partitions, c.consumers * 2))} consumers instead of ${n(c.consumers)}`, { consumers: Math.min(c.partitions, c.consumers * 2) });
      else put(`${p.name}: twice the partitions and consumers`, { partitions: c.partitions * 2, consumers: c.partitions * 2 });
      if (c.hot > 0) put(`${p.name}: split the busiest key in two`, { hot: c.hot / 2 });
      if (c.work_ms > 0) put(`${p.name}: do its work twice as fast`, { work_ms: c.work_ms / 2 });
    }
    if (p.kind === "store") {
      put(`${p.name}: twice the partitions`, { partitions: c.partitions * 2 });
      if (c.hot > 0) put(`${p.name}: spread the busiest item over two keys`, { hot: c.hot / 2 });
      if (c.concurrency > 0) put(`${p.name}: twice the requests at once`, { concurrency: c.concurrency * 2 });
    }
    if ((p.kind === "service" || p.kind === "queue" || p.kind === "function" || p.kind === "stream") && outgoing.length && !c.breaker) put(`${p.name}: add circuit breakers`, { breaker: 0.5 });
    if (p.kind === "service" || p.kind === "function") {
      outgoing.forEach((e, i) => {
        if (!e.optional) out.push({ label: `${p.name}: carry on without ${targets[i].name} when it fails`, part: e.id, saved: { ...saved, design: { ...d, edges: d.edges.map((x): Wire => (x === e ? { ...e, optional: true } : x)) } } });
      });
    }
    if (p.kind === "cache") {
      if (c.hit_ratio < 1) put(`${p.name}: halve the misses, to ${n((1 + c.hit_ratio) * 50)}% hits`, { hit_ratio: (1 + c.hit_ratio) / 2 });
      if (!p.config.bypass) put(`${p.name}: go straight on when it is down`, { bypass: true });
    }
    if (p.kind === "database") {
      put(`${p.name}: ${n(c.connections * 2)} queries at once instead of ${n(c.connections)}`, { connections: c.connections * 2 });
      put(`${p.name}: ${c.replicas ? "one more" : "a"} read replica`, { replicas: c.replicas + 1 });
      if (c.replicas > 0 && !p.config.failover) put(`${p.name}: let a replica take over`, { failover: true });
      if (c.replicas > 0 && p.config.failover && c.failover_s > 5) put(`${p.name}: take over in ${n(c.failover_s / 2)} s instead of ${n(c.failover_s)}`, { failover_s: c.failover_s / 2 });
      if (c.cores > 0) put(`${p.name}: ${n(c.cores * 2)} processor cores instead of ${n(c.cores)}`, { cores: c.cores * 2 });
      put(`${p.name}: reads twice as fast`, { read_ms: c.read_ms / 2 });
      put(`${p.name}: writes twice as fast`, { write_ms: c.write_ms / 2 });
    }
    if (p.kind === "queue") put(`${p.name}: ${n(c.workers * 2)} workers instead of ${n(c.workers)}`, { workers: c.workers * 2 });
    if (p.kind === "load_balancer") {
      if ((p.config.policy === "round_robin" || p.config.policy === "random") && outgoing.length > 1) put(`${p.name}: send to the least busy part`, { policy: "least_outstanding" });
      if (p.config.health_checks && c.check_every_s > 1) put(`${p.name}: check health every ${n(c.check_every_s / 2)} s instead of ${n(c.check_every_s)}`, { check_every_s: c.check_every_s / 2 });
      if (!p.config.health_checks) put(`${p.name}: skip parts that are down`, { health_checks: true });
    }
    if (c.rate_limit > 0) put(`${p.name}: double the rate limit, to ${n(c.rate_limit * 2)}/s`, { rate_limit: c.rate_limit * 2 });
  }
  for (const g of d.groups.filter((g) => g.kind === "cluster")) {
    const put = (label: string, config: Partial<typeof g.config>) => out.push({ label, part: g.id, saved: { ...saved, design: { ...d, groups: d.groups.map((x) => (x === g ? { ...g, config: { ...g.config, ...config } } : x)) } } });
    const c = g.config;
    put(`${g.name}: ${n(c.machines + 1)} machines instead of ${n(c.machines)}`, { machines: c.machines + 1, max_machines: c.max_machines > c.machines ? Math.max(c.max_machines, c.machines + 2) : 0 });
    if (c.max_machines <= c.machines) put(`${g.name}: add machines when pods have no room`, { max_machines: c.machines * 3 });
    if (c.replace_s > 30) put(`${g.name}: replace the pods of a dead machine after 30 s instead of ${n(c.replace_s)}`, { replace_s: 30 });
  }
  return out;
}

/** 1 when `a` is clearly better than `b`, -1 when clearly worse, 0 otherwise.
 *  Speed only counts once nearly everything succeeds, and never at the price
 *  of more failures: a system that turns people away sooner looks faster. */
export function compare(a: Study, b: Study, enough = 0.99): number {
  const apart = (x: Estimate | null, y: Estimate | null) => (!x || !y ? 0 : x.low > y.high ? 1 : x.high < y.low ? -1 : 0);
  const [x, y] = [shown(a).success, shown(b).success];
  const rate = apart(x, y);
  // Helping one group is no help if everyone together is worse off.
  if (rate > 0 && apart(a.success_rate, b.success_rate) < 0) return 0;
  if (rate || Math.min(x?.mean ?? 0, y?.mean ?? 0) < enough) return rate;
  const pairs = a.sources?.length ? a.sources.map((g) => [g, b.sources?.find((h) => h.id === g.id) ?? g] as const) : [[a, b] as const];
  const speeds = pairs.map(([g, h]) => -apart(g.p99_ms, h.p99_ms));
  const speed = speeds.includes(1) ? (speeds.includes(-1) ? 0 : 1) : speeds.includes(-1) ? -1 : 0;
  return speed > 0 && (x?.mean ?? 0) < (y?.mean ?? 0) - 0.0005 ? 0 : speed;
}

/** Tries every idea on its own and keeps those that clearly help. */
export async function findFixes(saved: Saved, ask: Ask, tell: Tell): Promise<{ base: Study; fixes: Fix[]; tried: number } | null> {
  const all = ideas(saved);
  let done = 0;
  // Every idea faces the same crowds as the original.
  const go = async (s: Saved) => { const r = await ask({ ...s, runs: 5 }); tell(++done, all.length + 1); return r; };
  const [base, ...studies] = await Promise.all([go(saved), ...all.map((x) => go(x.saved))]);
  if (!base || studies.some((s) => !s)) return null;
  const fixes = all.map((x, i): Fix => ({ ...x, study: studies[i]! })).filter((f) => compare(f.study, base, saved.targets.success ?? 0.99) > 0);
  const lost = (s: Study) => 1 - (shown(s).success?.mean ?? 0);
  fixes.sort((a, b) => {
    const gap = lost(a.study) - lost(b.study);
    return Math.abs(gap) > 0.001 ? gap : (shown(a.study).p99?.mean ?? 1e12) - (shown(b.study).p99?.mean ?? 1e12);
  });
  return { base, fixes, tried: all.length };
}

export interface Path { base: Study; steps: Fix[]; met: boolean }

/** Stacks the best single change on the last until the goal is met, no
 *  change helps, or it has taken six. A good path, not always the cheapest. */
export async function findPath(saved: Saved, ask: Ask, tell: Tell): Promise<Path | null> {
  const steps: Fix[] = [];
  let base: Study | null = null;
  let now = saved;
  for (let round = 0; ; round++) {
    const found = await findFixes(now, ask, (done, total) => tell(round + done / total, 6));
    if (!found) return null;
    base ??= found.base;
    if (passes(saved, found.base)) return { base, steps, met: true };
    // Changes that reach the goal come before those that only come close.
    const best = found.fixes.find((f) => passes(saved, f.study)) ?? found.fixes[0];
    if (!best || steps.length === 6) return { base, steps, met: false };
    steps.push(best);
    now = best.saved;
    if (passes(saved, best.study)) return { base, steps, met: true };
  }
}
