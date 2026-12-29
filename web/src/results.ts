/** What the engine returns. Mirrors crates/engine/src/report.rs. */
import { around, nameOf, type Fault, type Saved } from "./model";

export interface Estimate { mean: number; low: number; high: number }
export type Reason = "timeout" | "overloaded" | "crashed" | "error" | "limited" | "blocked" | "full";
export interface Summary {
  offered: number; succeeded: number; failed: number; unfinished: number; attempts: number;
  offered_rps: number; goodput_rps: number; success_rate: number | null;
  mean_ms: number | null; p50_ms: number | null; p95_ms: number | null; p99_ms: number | null; max_ms: number | null;
  failures: { reason: Reason; node: string; count: number }[];
}
export interface PoolResult {
  name: string; slots: number | null; utilisation: number; mean_busy: number; mean_waiting: number; max_waiting: number;
  mean_wait_ms: number | null; rejected: number; calling_share: number;
  utilisation_series: number[]; waiting_series: number[]; rejected_series: number[];
  /** Only when the part has a limited number of processor cores. */
  processor?: number; processor_series?: number[];
}
/** How busy a pool is: its slots or its processor, whichever is closer to full. */
export const busyAt = (p: PoolResult, w: number) => Math.max(p.slots == null ? -1 : p.utilisation_series[w], p.processor_series?.[w] ?? -1);
export interface NodeResult {
  id: string; arrivals: number; completed: number; failed: number; wasted: number; mean_stay_ms: number | null; throughput_rps: number;
  arrivals_series: number[]; completed_series: number[]; failed_series: number[]; down_series: boolean[]; pools: PoolResult[];
  limited?: number; limited_series?: number[]; instances_series?: number[]; mean_instances?: number;
  misrouted?: number; hit_series?: (number | null)[]; no_primary_series?: boolean[]; lost_writes?: number;
  cold?: number; cold_series?: number[]; lookups?: number;
}
export interface EdgeResult { id: string; calls: number; failed: number; calls_series: number[]; failed_series: number[]; blocked?: number; blocked_series?: number[]; skipped?: number; full?: number }
export interface GroupResult { id: string; machines_series: number[]; used_series: number[]; waiting_series: number[] }
export type What = "scaled_up" | "scaled_down" | "no_room" | "all_placed" | "machine_ordered" | "machine_added" | "machines_lost" | "machine_noticed" | "pods_replaced"
  | "release_began" | "release_done" | "rollback_began" | "rollback_done" | "promoted" | "checked_out" | "checked_in" | "breaker_opened" | "breaker_closed";
export interface Happening { at_s: number; at: string; what: What; n: number }
export interface Span {
  node: string; parent: number | null; sent_ms: number; reached_ms: number | null; work_ms: number | null; worked_ms: number | null;
  ended_ms: number | null; gave_up_ms: number | null; failure: Reason | null;
}
export interface Trace { what: "typical" | "slow" | "failed"; began_s: number; took_ms: number | null; spans: Span[] }
type Series = { offered_rps: number[]; succeeded_rps: number[]; failed_rps: number[]; p50_ms: (number | null)[]; p99_ms: (number | null)[] };
/** One traffic source in one run. */
export interface SourceResult { id: string; summary: Summary; series: Series }
/** One traffic source over all runs. The counts are of all runs together. */
export interface SourceStudy { id: string; succeeded: number; failed: number; success_rate: Estimate | null; goodput_rps: Estimate | null; p50_ms: Estimate | null; p99_ms: Estimate | null }
export interface RunResult {
  seed: number; simulated_s: number; measured_s: number; window_s: number; events: number; truncated: boolean;
  summary: Summary; nodes: NodeResult[]; edges: EdgeResult[];
  series: Series;
  /** Only when there are several traffic sources. */
  sources?: SourceResult[];
  bottleneck: { node: string; pool: string; saturated: boolean; since_s: number | null; utilisation: number; peak_utilisation: number; calling_share: number; processor?: boolean } | null;
  groups?: GroupResult[]; happenings?: Happening[];
}
export interface Study {
  runs: number;
  success_rate: Estimate | null; goodput_rps: Estimate | null;
  mean_ms: Estimate | null; p50_ms: Estimate | null; p95_ms: Estimate | null; p99_ms: Estimate | null;
  /** Only when there are several traffic sources. */
  sources?: SourceStudy[];
  first: RunResult;
  traces?: Trace[];
}
export interface Issue { at: string | null; message: string }
export type Answer = { study: Study } | { issues: Issue[] };

export function ms(v: number | null | undefined): string {
  if (v == null) return "none";
  if (v === 0) return "0 ms";
  if (v >= 10_000) return `${(v / 1000).toFixed(1)} s`;
  if (v >= 1000) return `${(v / 1000).toFixed(2)} s`;
  return `${v >= 100 ? v.toFixed(0) : v >= 10 ? v.toFixed(1) : v.toFixed(2)} ms`;
}
export function count(v: number): string {
  if (v >= 1_000_000) return `${(v / 1e6).toFixed(1)}M`;
  return (v >= 10 ? Math.round(v) : Math.round(v * 10) / 10).toLocaleString("en-US");
}
/** Never rounds up to 100% when something failed. */
export function percent(v: number): string {
  if (v >= 1) return "100%";
  const p = v * 100;
  if (p > 0 && p < 0.05) return "<0.1%";
  const text = p > 99 ? (Math.floor(p * 100) / 100).toFixed(2) : p.toFixed(1);
  return `${text}%`;
}

/** Whether clearly more than the allowed share failed. In a small group one bad
 *  request is a large share, so it has to be more than luck explains: under 5%
 *  likely if the group did fail as often as allowed. Mirrors too_many() in
 *  crates/engine/src/report.rs. */
export function tooMany(failed: number, total: number, allowed: number): boolean {
  if (!total || failed / total <= allowed) return false;
  const mean = total * allowed;
  if (mean > 500) return (failed - mean) / Math.sqrt(mean) > 1.645;
  // Poisson: the chance of fewer failures than these.
  let term = Math.exp(-mean);
  let fewer = 0;
  for (let k = 0; k < failed; k++) { fewer += term; term *= mean / (k + 1); }
  return 1 - fewer < 0.05;
}
const lossOf = (failed: number, ok: number) => (failed + ok ? failed / (failed + ok) : 0);
function hardest<T>(all: T[] | undefined, of: (x: T) => { failed: number; succeeded: number }): T | null {
  const rank = (x: T) => { const { failed, succeeded } = of(x); return lossOf(failed, succeeded) + (tooMany(failed, failed + succeeded, 0.01) ? 1 : 0); };
  return (all ?? []).reduce<T | null>((worst, x) => (rank(x) > (worst ? rank(worst) : 0) ? x : worst), null);
}
/** The group of users that fares worst. Null when nobody fails, or when there is only one group. */
export const weakest = (study: Pick<Study, "sources">) => hardest(study.sources, (x) => x);
/** The same for a single run. */
export const focus = (r: Pick<RunResult, "sources">) => hardest(r.sources, (x) => x.summary);
/** What to show for a study in one line: the group that fares worst, or everyone. */
export const shown = (study: Pick<Study, "sources" | "success_rate" | "p99_ms">): { success: Estimate | null; p99: Estimate | null } => ({
  success: weakest(study)?.success_rate ?? study.success_rate,
  p99: (study.sources ?? []).reduce((slow, x) => ((x.p99_ms?.mean ?? 0) > (slow?.mean ?? 0) ? x.p99_ms : slow), study.p99_ms),
});

export interface Verdict { state: "holds" | "strains" | "breaks"; title: string; detail: string[]; node: string | null }

const WHY: Record<Reason, (n: string) => string> = {
  timeout: (n) => `gave up waiting for ${n}`,
  overloaded: (n) => `were turned away by ${n}, whose waiting line was full`,
  crashed: (n) => `reached ${n} while it was down`,
  error: (n) => `got an error from ${n}`,
  limited: (n) => `went over the rate limit of ${n}`,
  full: (n) => `were held back by the limit on calls at once to ${n}`,
  blocked: (n) => `were stopped by a circuit breaker, because ${n} kept failing`,
};

export function calls(saved: Saved, from: string, to: string, seen = new Set<string>()): boolean {
  if (from === to) return true;
  if (seen.has(from)) return false;
  seen.add(from);
  return saved.design.edges.some((e) => e.from === from && calls(saved, e.to, to, seen));
}

const list = (v: string[]) => (v.length < 2 ? v.join("") : `${v.slice(0, -1).join(", ")} and ${v[v.length - 1]}`);

export interface Refill { from: number; lowest: number; usual: number; back: number | null }
/** How a cache got on after coming back empty, in seconds since the start. */
export function refill(r: RunResult, node: NodeResult): Refill | null {
  const h = node.hit_series;
  const down = node.down_series.indexOf(true);
  if (!h || down < 1) return null;
  const before = h.slice(0, down).filter((x) => x != null) as number[];
  let from = down;
  while (from < h.length && node.down_series[from]) from++;
  const after = h.slice(from);
  if (!before.length || !after.some((x) => x != null)) return null;
  const usual = before.reduce((a, b) => a + b, 0) / before.length;
  // Back to normal once it stays within a tenth of its usual hit rate.
  let last = -1;
  after.forEach((x, i) => { if (x != null && x < usual * 0.9) last = i; });
  return { from: from * r.window_s, lowest: Math.min(...after.filter((x) => x != null) as number[]), usual, back: last === after.length - 1 ? null : (last + 1) * r.window_s };
}

/** Reads a study aloud. Every number comes from the engine. */
export function verdict(saved: Saved, study: Study): Verdict {
  const r = study.first;
  // With several groups of users, the one that fares worst leads.
  const group = weakest(study);
  const s = r.sources?.find((x) => x.id === group?.id)?.summary ?? r.summary;
  const name = (id: string) => nameOf(saved.design, id);
  const b = r.bottleneck;
  const top = s.failures[0];
  const whole = study.success_rate?.mean ?? null;
  const success = group?.success_rate?.mean ?? whole;
  const detail: string[] = [];
  if (success == null || whole == null) {
    return { state: "breaks", title: "Nothing was answered", detail: ["No request finished during the run. Try a longer run or more traffic."], node: null };
  }
  const kind = (id: string) => saved.design.nodes.find((n) => n.id === id)?.kind;
  /** The part, or the box around it, that a planned fault hits. */
  const hit = (effect: Fault["effect"], id: string): string | null => {
    const spots = [id, ...around(saved.design, saved.design.nodes.find((n) => n.id === id)?.group).map((g) => g.id)];
    return saved.design.faults.find((f) => f.effect === effect && spots.includes(f.node))?.node ?? null;
  };
  const failing = success < 1;
  type Failure = Summary["failures"][number];
  /** What lies behind a kind of failure, and how to say it. */
  const blame = (top: Failure | undefined) => {
    const at = top?.node ?? null;
    const crashed = at && top!.reason === "crashed";
    // A planned fault that causes the failures outranks any busy part.
    const crash = at && (crashed || top!.reason === "blocked") ? hit("crash", at) : null;
    const primary = crashed && !crash ? hit("primary", at) : null;
    const machine = crashed && !crash ? hit("machines", at) : null;
    const partly = crashed && !crash && !machine ? hit("lose", at) : null;
    const release = at && top!.reason === "error" ? saved.design.faults.find((f) => f.node === at && f.effect === "release" && f.errors > 0)?.node ?? null : null;
    const cut = at && top!.reason === "timeout" ? saved.design.faults.find((f) => f.effect === "cut" && calls(saved, at, saved.design.edges.find((e) => e.id === f.node)!.from) || f.effect === "cut" && saved.design.edges.find((e) => e.id === f.node)!.to === at)?.node ?? null : null;
    const limited = at && (top!.reason === "limited" || top!.reason === "full") ? at : null;
    const n = at ? name(at) : "";
    const why = !at ? ""
      : primary ? `reached ${n} while it had no primary`
      : machine ? `were sent to pods of ${n} on a machine that had died`
      : partly ? `reached instances of ${n} that had just failed`
      : release ? `met a bug in the new release of ${n}`
      : crash && crash !== at ? `needed ${n}, which was down with ${name(crash)}`
      : top!.reason === "limited" && kind(at) === "store" ? `were for a partition of ${n} that was over its limit`
      : top!.reason === "limited" && kind(at) === "function" ? `came faster than ${n} may start new copies`
      : top!.reason === "overloaded" && kind(at) === "function" ? `were turned away by ${n}, which already ran as many copies as it may`
      : WHY[top!.reason](n);
    return { at, crash, primary, machine, partly, release, cut, limited, why };
  };
  const { at, crash, primary, machine, partly, release, cut, limited, why } = blame(failing ? top : undefined);
  const mostly = (part: number) => (part > 0.99 ? "They" : part > 0.5 ? "Most of them" : "The largest group");
  if (failing && group) {
    detail.push(`${percent(1 - success)} of requests from ${name(group.id)} failed.${at ? ` ${mostly(top!.count / s.failed)} ${why}.` : ""}`);
    const others = study.sources!.filter((x) => x.id !== group.id);
    const lost = others.filter((x) => x.failed > 0 && x.success_rate);
    const alike = lost.filter((x) => { const t = r.sources!.find((y) => y.id === x.id)!.summary.failures[0]; return at && t && t.node === at && t.reason === top!.reason; });
    const say = (x: SourceStudy) => `${percent(1 - x.success_rate!.mean)} from ${name(x.id)}`;
    if (alike.length) detail.push(`So did ${list(alike.map(say))}, mostly for the same reason.`);
    for (const x of lost.filter((x) => !alike.includes(x))) {
      const one = r.sources!.find((y) => y.id === x.id)!.summary;
      const t = one.failures[0];
      detail.push(`${percent(1 - x.success_rate!.mean)} of requests from ${name(x.id)} failed.${t ? ` ${mostly(t.count / one.failed)} ${blame(t).why}.` : ""}`);
    }
    const fine = others.filter((x) => x.succeeded > 0 && !x.failed);
    if (fine.length) detail.push(`Every request from ${list(fine.map((x) => name(x.id)))} succeeded.`);
    const silent = others.filter((x) => !x.succeeded && !x.failed);
    if (silent.length) detail.push(`No request from ${list(silent.map((x) => name(x.id)))} finished during the run.`);
  } else if (at) {
    detail.push(`${percent(1 - success)} of requests failed. ${mostly(top!.count / s.failed)} ${why}.`);
  } else if (!failing) {
    detail.push("Every finished request succeeded.");
  }
  // A busy part explains nothing to users whose requests never go there.
  const near = b?.saturated && (!group || calls(saved, group.id, b.node));
  const cause = crash ?? primary ?? machine ?? partly ?? release ?? cut ?? limited ?? (near ? b!.node : group ? at : null);
  if (b && (!cause || cause === b.node) && !crash && !primary && !partly && !limited) {
    if (b.saturated) {
      const pool = r.nodes.find((n) => n.id === b.node)?.pools.find((p) => p.name === b.pool);
      const cores = saved.design.nodes.find((n) => n.id === b.node)?.config.cores as number;
      if (b.processor) detail.push(`The processor of ${name(b.node)} was fully busy ${b.since_s ? `from ${b.since_s.toFixed(1)} s on` : "from the start"}. Everything it runs shares ${cores === 1 ? "one core" : `${cores} cores`}, so the more it runs at once, the slower each gets.`);
      else detail.push(`${name(b.node)} hit its limit ${b.since_s ? `${b.since_s.toFixed(1)} s in` : "from the start"}${pool && pool.max_waiting ? `, with up to ${count(pool.max_waiting)} waiting` : ""}.`);
      const victim = failing && top?.reason === "overloaded" && top.node !== b.node ? r.nodes.find((n) => n.id === top.node)?.pools[0] : null;
      if (victim && victim.calling_share > 0.5 && calls(saved, top.node, b.node)) detail.push(`${name(top.node)} filled up because its slots were waiting for ${name(b.node)}.`);
      if (b.calling_share > 0.5) detail.push(`Its slots spend ${percent(b.calling_share)} of their busy time waiting for the parts it calls.`);
      const since = b.since_s ?? 0;
      const slow = saved.design.faults.find((f) => f.effect === "slow" && calls(saved, b.node, f.node) && since >= f.start_s - r.window_s && since <= f.end_s);
      if (slow?.effect === "slow") detail.push(`That was while ${name(slow.node)} was slowed down ${slow.factor} times.`);
    } else {
      detail.push(`${name(b.node)} is closest to its limit, ${b.processor ? "with its processor " : ""}${percent(b.peak_utilisation)} busy at its busiest moment.`);
    }
  }
  for (const g of saved.design.groups) {
    const w = r.groups?.find((x) => x.id === g.id)?.waiting_series;
    if (!w || Math.max(...w) < 0.5) continue;
    const last = w[w.length - 1];
    detail.push(`${g.name} had no room for ${Math.round(Math.max(...w)) === 1 ? "1 pod" : `up to ${count(Math.max(...w))} pods`}${last > 0.5 ? `, and ${count(last)} ${Math.round(last) === 1 ? "was" : "were"} still waiting at the end` : ", until machines were added or pods removed"}.`);
  }
  for (const n of saved.design.nodes.filter((n) => n.kind === "queue" || n.kind === "stream")) {
    const q = r.nodes.find((x) => x.id === n.id);
    const left = q ? q.arrivals - q.completed - q.failed : 0;
    const p = q?.pools[0];
    const hot = n.config.hot as number;
    if (n.kind === "stream" && p && q!.pools.length > 1 && p.max_waiting > 100 && hot > 0) detail.push(`${percent(hot)} of the events in ${n.name} have the same key, so one consumer has to handle all of them.`);
    if (p && p.max_waiting > 0) {
      detail.push(`${n.name} held up to ${count(p.max_waiting)} messages${left > 0 && p.waiting_series[p.waiting_series.length - 1] > 1 ? `, and about ${count(p.waiting_series[p.waiting_series.length - 1])} were still waiting at the end` : " and cleared them"}.`);
    }
    if (q && q.failed > 0) detail.push(`${count(q.failed)} messages failed for good in ${n.name}.`);
  }
  for (const n of saved.design.nodes.filter((n) => n.kind === "service")) {
    const s = r.nodes.find((x) => x.id === n.id)?.instances_series;
    if (!s?.length) continue;
    const [low, high] = [Math.min(...s), Math.max(...s)];
    detail.push(low === high ? `${n.name} stayed at ${count(low)} instances.` : `${n.name} ran on ${count(low)} to ${count(high)} instances.`);
  }
  for (const n of saved.design.nodes) {
    const x = r.nodes.find((x) => x.id === n.id);
    if (!x) continue;
    if (x.cold) detail.push(`${count(x.cold)} requests to ${n.name} waited for a new copy to start.`);
    if (n.kind === "store" && x.limited && (n.config.hot as number) > 0) detail.push(`${percent(n.config.hot as number)} of the requests to ${n.name} want the same item, and that item lives in one partition.`);
    const c = refill(r, x);
    if (c && c.lowest < c.usual * 0.9) detail.push(`${n.name} came back empty. It answered ${percent(c.lowest)} of reads at first, down from ${percent(c.usual)}, and ${c.back == null ? "was not back to normal by the end" : `took ${Math.round(c.back)} s to get back to normal`}.`);
    if (c) for (const d of saved.design.nodes) {
      // Everything the empty cache could not answer went on to the parts behind it.
      const after = Math.round(c.from / r.window_s);
      const lost = d.id === n.id || !calls(saved, n.id, d.id) ? 0 : r.nodes.find((x) => x.id === d.id)!.pools.reduce((sum, p) => sum + p.rejected_series.slice(after).reduce((a, b) => a + b, 0) * r.window_s, 0);
      if (lost >= 1) detail.push(`After ${n.name} was back, ${d.name} still turned away about ${count(+lost.toPrecision(2))} calls, retries included, because so many more went past the empty cache.`);
    }
    if (x.no_primary_series?.length) {
      const gone = x.no_primary_series.filter(Boolean).length * r.window_s;
      detail.push(`${n.name} had no primary for about ${Math.round(gone)} s, so it could not take writes.${x.lost_writes ? ` The replica that took over had not received ${count(x.lost_writes)} confirmed writes, and they are lost.` : ""}`);
    }
    if (x.misrouted) detail.push(n.kind === "dns"
      ? `${count(x.misrouted)} requests still went to an address that was down, because its checks take time and callers remember the old answer for up to ${n.config.ttl_s} s.`
      : n.kind === "load_balancer" ? `${n.name} sent ${count(x.misrouted)} requests to machines that were gone, before its checks noticed.`
      : `${n.name} sent ${count(x.misrouted)} requests to pods that were gone, before the cluster noticed.`);
  }
  for (const e of saved.design.edges) {
    const x = r.edges.find((x) => x.id === e.id);
    if (x?.skipped) detail.push(`${name(e.from)} answered ${count(x.skipped)} requests without ${name(e.to)}.`);
  }
  if (r.truncated) detail.push(`The run was cut short at ${r.simulated_s.toFixed(1)} s, because it reached the limit on simulated events. Lower the traffic or the duration.`);
  const lost = (study.sources ?? []).some((x) => tooMany(x.failed, x.failed + x.succeeded, 0.01));
  const state = whole < 0.99 || lost ? "breaks" : b?.saturated || success < 0.999 ? "strains" : "holds";
  const when = (what: string) => (state === "breaks" ? `It breaks when ${what}` : `It loses requests when ${what}`);
  const title =
    state === "holds" ? "It holds"
    : crash ? when(`${name(crash)} goes down`)
    : primary ? when(`${name(primary)} loses its primary`)
    : machine ? when(`${name(machine)} loses a machine`)
    : partly ? when(`${name(partly)} loses instances`)
    : release ? when(`${name(release)} gets a bad release`)
    : cut ? when(`${name(cut)} is cut`)
    : limited ? (top!.reason === "full" ? `It reaches the limit on calls to ${name(limited)}` : kind(limited) === "store" ? `One partition of ${name(limited)} is over its limit` : kind(limited) === "function" ? `${name(limited)} cannot grow fast enough` : `It goes over the rate limit of ${name(limited)}`)
    : cause ? (state === "breaks" ? `It breaks at ${name(cause)}` : `It strains at ${name(cause)}`)
    : `${state === "breaks" ? "It fails too many requests" : "It loses a few requests"}${group ? ` from ${name(group.id)}` : ""}`;
  return { state, title, detail, node: cause ?? (failing && top ? top.node : null) };
}

/** Whether one group of users gets what the goal asks. Null where nothing is
 *  asked: nobody waits for a scheduled job, so its time does not count. */
export function serves(saved: Saved, x: SourceStudy): { success: boolean | null; p99: boolean | null } {
  const { success, p99_ms } = saved.targets;
  const job = saved.design.nodes.find((n) => n.id === x.id)?.look === "job";
  return {
    success: x.failed + x.succeeded ? !tooMany(x.failed, x.failed + x.succeeded, 1 - (success ?? 0.99)) : null,
    p99: p99_ms == null || job || !x.p99_ms ? null : x.p99_ms.high <= p99_ms,
  };
}
/** Misses the goal only because the range is wide: the averages do meet it.
 *  With few runs and a small group of users, that says little. */
export function unsure(saved: Saved, study: Study): boolean {
  const sure = (e: Estimate | null) => e && { mean: e.mean, low: e.mean, high: e.mean };
  const at = { ...study, success_rate: sure(study.success_rate), p99_ms: sure(study.p99_ms), sources: study.sources?.map((x) => ({ ...x, p99_ms: sure(x.p99_ms) })) };
  return !passes(saved, study) && passes(saved, at);
}
/** The goal a design is held to: its targets, or else 99% success. Every group of users has to get it. */
export function passes(saved: Saved, study: Study): boolean {
  const { success, p99_ms } = saved.targets;
  const ok = success == null ? (study.success_rate?.mean ?? 0) >= 0.99 : meets(success, study.success_rate, "higher");
  if (!ok) return false;
  if (!study.sources?.length) return meets(p99_ms, study.p99_ms, "lower") !== false;
  return study.sources.every((x) => { const y = serves(saved, x); return y.success !== false && y.p99 !== false; });
}
export function goalOf(saved: Saved): string {
  const { success, p99_ms } = saved.targets;
  return `${+((success ?? 0.99) * 100).toFixed(3)}% of requests succeed${p99_ms == null ? "" : ` and 99% are answered within ${ms(p99_ms)}`}${saved.design.nodes.filter((n) => n.kind === "client").length > 1 ? ", for each group of users" : ""}`;
}

/** Judged on the cautious end of the interval. Null when there is no target. */
export function meets(target: number | null, e: Estimate | null, better: "higher" | "lower"): boolean | null {
  if (target == null) return null;
  if (!e) return false;
  return better === "higher" ? e.low >= target : e.high <= target;
}
