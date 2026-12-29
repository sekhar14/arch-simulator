/** Tells a run as a list of moments, in the order they happened. Every
 *  moment comes from the simulation or from the plan; nothing is made up. */
import { faultOver, faultText } from "./faults";
import { nameOf, type Saved, type Traffic } from "./model";
import { count, focus, ms, percent, refill, type RunResult, type What } from "./results";

export type Tone = "plan" | "info" | "bad" | "good";
export interface Moment { at: number; text: string; tone: Tone; ids: string[]; weight: number }

const HAPPENED: Record<What, (n: string, c: number) => [string, Tone, number]> = {
  scaled_up: (n, c) => [`${n} is busy, so it grows to ${c} instances`, "info", 4],
  scaled_down: (n, c) => [`${n} is quiet, so it shrinks to ${c} instances`, "info", 1],
  no_room: (n, c) => [`${n} has no room for ${c} more pod${c > 1 ? "s" : ""}, so ${c > 1 ? "they wait" : "it waits"}`, "bad", 6],
  all_placed: (n) => [`Every pod in ${n} has a place again`, "good", 5],
  machine_ordered: (n, c) => [`${n} orders ${c} more machine${c > 1 ? "s" : ""}`, "info", 4],
  machine_added: (n) => [`A new machine joins ${n}`, "good", 3],
  machines_lost: (n, c) => [`${c} machine${c > 1 ? "s" : ""} of ${n} died with everything on ${c > 1 ? "them" : "it"}`, "bad", 0],
  machine_noticed: (n, c) => [`${n} notices, and stops sending requests to ${c} dead pods`, "info", 7],
  pods_replaced: (n, c) => [`${n} starts ${c} new pods on other machines`, "good", 7],
  release_began: (n) => [`${n} begins to replace its old version, a few instances at a time`, "plan", 0],
  release_done: (n) => [`Every instance of ${n} runs the new version`, "info", 6],
  rollback_began: (n) => [`${n} goes back to the old version`, "plan", 7],
  rollback_done: (n) => [`Every instance of ${n} runs the old version again`, "good", 7],
  promoted: (n) => [`A replica of ${n} becomes the new primary, and writes work again`, "good", 8],
  checked_out: (n) => [`Health checks notice that ${n} does not answer, so no new callers are sent there`, "info", 6],
  checked_in: (n) => [`${n} passes its health checks and gets requests again`, "good", 5],
  breaker_opened: (n) => [`The circuit breaker opens: no more calls over ${n} for a while`, "info", 5],
  breaker_closed: (n) => [`The circuit breaker closes: calls over ${n} are tried again`, "good", 4],
};

/** The first window from which `is` holds for `run` windows in a row. */
const onset = (n: number, is: (w: number) => boolean, from = 0, run = 1) => {
  for (let w = from; w <= n - run; w++) if (Array.from({ length: run }, (_, i) => is(w + i)).every(Boolean)) return w;
  return -1;
};
const upper = (s: string) => s.replace(/^./, (c) => c.toUpperCase());

export function story(saved: Saved, r: RunResult, most = 14): Moment[] {
  const out: Moment[] = [];
  const win = r.window_s;
  const n = r.series.offered_rps.length;
  const end = r.simulated_s;
  const name = (id: string) => nameOf(saved.design, id);
  const put = (at: number, text: string, tone: Tone, weight: number, ...ids: string[]) => { if (at >= 0 && at < end) out.push({ at, text: upper(text), tone, ids, weight }); };

  for (const p of saved.design.nodes.filter((p) => p.kind === "client")) {
    const t = p.config.traffic as Traffic;
    if (t.mode === "closed") continue;
    const s = t.shape;
    if (s.type === "spike") {
      put(s.start_s, `Traffic from ${p.name} ${s.multiplier >= 1 ? "jumps" : "drops"} from ${count(t.rate)} to ${count(t.rate * s.multiplier)} requests a second`, "plan", 9, p.id);
      put(s.end_s, `Traffic from ${p.name} is back to ${count(t.rate)} requests a second`, "plan", 8, p.id);
    } else if (s.type === "ramp") put(s.start_s, `Traffic from ${p.name} begins to grow, from ${count(t.rate)} to ${count(s.to_rate)} requests a second at ${count(s.end_s)} s`, "plan", 9, p.id);
    else if (s.type === "pulse") put(0, `${p.name} sends a burst of ${count(t.rate * s.multiplier)} requests a second for ${count(s.for_s)} s, and again every ${count(s.every_s)} s`, "plan", 7, p.id);
    else if (s.type === "wave") put(0, `Traffic from ${p.name} rises and falls between ${count(t.rate * s.low)} and ${count(t.rate)} requests a second`, "plan", 5, p.id);
  }
  for (const f of saved.design.faults) {
    put(f.start_s, `${name(f.node)} ${faultText(f)}`, f.effect === "release" && !f.errors ? "plan" : "bad", 10, f.node);
    const over = faultOver(f);
    if (over && f.end_s > f.start_s) put(f.end_s, `${name(f.node)} ${over}`, "good", 9, f.node);
  }
  for (const h of r.happenings ?? []) {
    if (h.what === "machines_lost" || h.what === "release_began") continue;
    const [text, tone, weight] = HAPPENED[h.what](name(h.at), h.n);
    put(h.at_s, text, tone, weight, h.at);
  }
  for (const x of r.nodes) {
    const p = saved.design.nodes.find((q) => q.id === x.id)!;
    const queue = p.kind === "queue" || p.kind === "stream";
    for (const pool of x.pools) {
      const who = x.pools.length > 1 ? `${p.name} (${pool.name})` : p.name;
      const refuses = onset(n, (w) => pool.rejected_series[w] > 0);
      const full = onset(n, (w) => pool.utilisation_series[w] >= 0.98 && pool.waiting_series[w] > 0.5, 0, 2);
      const hot = onset(n, (w) => (pool.processor_series?.[w] ?? 0) >= 0.98, 0, 2);
      if (hot >= 0) put(hot * win, `The processor of ${who} is fully busy, so everything it runs slows down`, "bad", 8, x.id);
      if (full >= 0 && !queue) {
        const stuck = pool.calling_share > 0.5;
        put(full * win, stuck ? `Every slot of ${who} is taken, mostly by requests waiting for the parts it calls` : `${who} is as busy as it can be, so requests start to wait in line`, "bad", 7, x.id);
      }
      if (refuses >= 0) put((refuses + 0.02) * win, p.kind === "function" ? `${who} runs as many copies as it may, and turns requests away` : `The waiting line of ${who} is full, and it turns requests away`, "bad", 8, x.id);
      if (queue) {
        const top = pool.waiting_series.indexOf(Math.max(...pool.waiting_series));
        if (pool.waiting_series[top] > 20) {
          put(top * win, `${count(pool.waiting_series[top])} messages wait in ${who}, the most of the run`, "info", 6, x.id);
          const clear = onset(n, (w) => pool.waiting_series[w] < 1, top);
          if (clear > 0) put(clear * win, `${who} has worked off its line`, "good", 6, x.id);
        }
      }
      const from = Math.max(full, refuses, hot);
      if (from >= 0 && !queue) {
        const calm = onset(n, (w) => pool.rejected_series[w] === 0 && pool.waiting_series[w] < 0.5 && (pool.processor_series?.[w] ?? 0) < 0.95, from + 1, 3);
        if (calm > 0) put(calm * win, `${who} has caught up`, "good", 6, x.id);
      }
    }
    if (x.limited_series?.length) put(onset(n, (w) => x.limited_series![w] > 0) * win, p.kind === "store" ? `One partition of ${p.name} reaches its limit and refuses requests` : p.kind === "function" ? `${p.name} cannot start new copies fast enough` : `${p.name} reaches its rate limit and refuses requests`, "bad", 8, x.id);
    const c = refill(r, x);
    if (c && c.lowest < c.usual * 0.9) {
      put(c.from + win * 0.1, `${p.name} is empty: it answers ${percent(c.lowest)} of reads instead of ${percent(c.usual)}, and the rest goes to the parts behind it`, "bad", 8, x.id);
      if (c.back != null) put(c.from + c.back, `${p.name} has filled up again`, "good", 7, x.id);
    }
  }
  // With several groups of users, follow the one that fares worst.
  const g = focus(r);
  const s = g?.series ?? r.series;
  const from = g ? ` from ${name(g.id)}` : "";
  const who = g ? [g.id] : [];
  // A few errors all the time are the usual state, not an event.
  const warm = Math.min(n - 1, Math.ceil(saved.run.warmup_s / win));
  const calmest = Math.max(warm + 3, Math.floor(n / 6));
  const share = (w: number) => (s.failed_rps[w] + s.succeeded_rps[w] > 0 ? s.failed_rps[w] / (s.failed_rps[w] + s.succeeded_rps[w]) : 0);
  const early = Array.from({ length: calmest - warm }, (_, i) => share(warm + i)).sort((a, b) => a - b);
  // Failing a lot from the start is not usual, it is overload.
  const middle = early[Math.floor(early.length / 2)] ?? 0;
  const norm = middle > 0.05 ? 0 : middle;
  const fails = (w: number) => share(w) > norm * 3 + 0.01 && (!g || s.failed_rps[w] * win > 1.5);
  const mean = (a: number, b: number) => { let x = 0; for (let w = a; w <= b; w++) x += share(w); return x / (b - a + 1); };
  const smooth = (w: number) => mean(Math.max(0, w - 1), Math.min(n - 1, w + 1));
  // One odd failure is luck. Two windows in a row, or many at once, is not.
  const first = onset(n, (w) => fails(w) && (share(w) > 0.05 || (w + 1 < n && fails(w + 1))));
  if (first >= 0) {
    put((first + 0.04) * win, norm > 0.002 ? `Many more requests${from} fail than usual` : `The first requests${from} fail`, "bad", 10, ...who);
    let worst = first;
    for (let w = first; w < n; w++) if (share(w) > share(worst)) worst = w;
    if (worst > first + 1) put((worst + 0.05) * win, `The worst moment: ${percent(share(worst))} of requests${from} fail`, "bad", 9, ...who);
    let last = n - 1;
    while (last > first && smooth(last) <= norm * 3 + 0.01) last--;
    if (last < n - 2) put((last + 1) * win, norm > 0.002 ? "Failures are back to the usual few" : g ? `Requests${from} get an answer again` : "Everyone gets an answer again", "good", 10, ...who);
    else put(end - win * 0.01, `It has not recovered by the end: ${percent(mean(Math.max(0, n - 6), n - 1))} of requests${from} still fail`, "bad", 10, ...who);
  }
  for (const [id, s] of r.sources?.length ? r.sources.map((x) => [x.id, x.series] as const) : [[null, r.series] as const]) {
    // The slowest of a handful of answers says little.
    const slowest = (w: number) => (id && s.succeeded_rps[w] * win < 10 ? null : s.p99_ms[w]);
    const calm = Array.from({ length: calmest - warm }, (_, i) => slowest(warm + i)).filter((x) => x != null).sort((a, b) => a! - b!) as number[];
    const usual = calm[Math.floor(calm.length / 2)];
    if (!(usual > 0)) continue;
    const slow = onset(n, (w) => (slowest(w) ?? 0) > usual * 3 + 20, warm, 2);
    if (slow >= 0) put((slow + 0.03) * win, `Answers${id ? ` to ${name(id)}` : ""} get slow: the slowest 1% now take over ${ms(s.p99_ms[slow])}, up from ${ms(usual)}`, "bad", 7, ...(id ? [id] : []));
  }

  // Say each thing once, and drop the least important if it gets long.
  const seen = new Set<string>();
  const unique = out.sort((a, b) => a.at - b.at || b.weight - a.weight).filter((m) => { const k = m.text.replace(/\d[\d,.]*/g, "#"); if (seen.has(k)) return false; seen.add(k); return true; });
  if (unique.length <= most) return unique;
  const keep = new Set([...unique].sort((a, b) => b.weight - a.weight || a.at - b.at).slice(0, most));
  return unique.filter((m) => keep.has(m));
}

export function clock(s: number): string {
  return s < 60 ? `${+s.toFixed(1)} s` : `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")} min`;
}
