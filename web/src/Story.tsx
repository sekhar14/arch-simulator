import { useMemo } from "react";
import { focus, type RunResult, type Study, count, type Reason } from "./results";
import { nameOf } from "./model";
import { useStore } from "./store";
import { clock, story, type Moment } from "./moments";

export function useStory(): Moment[] {
  const result = useStore((s) => s.result);
  return useMemo(() => (result ? story(result.saved, result.study.first) : []), [result]);
}
/** The latest moment at the time being shown. */
const current = (all: Moment[], t: number) => all.reduce((b, m, i) => (m.at <= t ? i : b), -1);
const now = (s: { at: number; result: { study: Study } | null }) => (s.result ? (s.at + 1) * s.result.study.first.window_s : 0);

const ENDED: Record<Reason, string> = {
  timeout: "gave up waiting", overloaded: "were turned away", crashed: "found a part down", error: "got an error", limited: "went over a limit", blocked: "were stopped by a circuit breaker", full: "met a limit on calls at once",
};
/** Out of 100 requests, whole ones, without ever rounding a failure away. */
export function hundred(r: Pick<RunResult, "summary">): { ok: number; bad: [Reason, number][]; few: boolean } {
  const s = r.summary;
  const total = s.succeeded + s.failed;
  if (!total) return { ok: 0, bad: [], few: false };
  const by = new Map<Reason, number>();
  for (const f of s.failures) by.set(f.reason, (by.get(f.reason) ?? 0) + f.count);
  const lost = s.failed ? Math.min(s.succeeded ? 99 : 100, Math.max(1, Math.round((s.failed / total) * 100))) : 0;
  // Largest remainders, so the groups add up.
  const parts = [...by].map(([k, n]) => ({ k, exact: (n / s.failed) * lost }));
  const got = parts.map((p) => Math.floor(p.exact));
  let left = lost - got.reduce((a, b) => a + b, 0);
  for (const { i } of parts.map((p, i) => ({ i, r: p.exact % 1 })).sort((a, b) => b.r - a.r)) if (left-- > 0) got[i]++;
  return { ok: 100 - lost, bad: parts.map((p, i) => [p.k, got[i]] as [Reason, number]).filter(([, n]) => n > 0).sort((a, b) => b[1] - a[1]), few: s.failed > 0 && s.failed / total < 0.005 };
}

export function Dots({ run }: { run: RunResult }) {
  const design = useStore((s) => s.result!.saved.design);
  const g = focus(run);
  const sum = (g ?? run).summary;
  const h = hundred(g ?? run);
  const lost = 100 - h.ok;
  return (
    <figure className="dots">
      <figcaption>Out of 100 requests{g && ` from ${nameOf(design, g.id)}`}</figcaption>
      <svg viewBox="0 0 200 200" role="img" aria-label={`${h.ok} got an answer and ${lost} failed`}>
        {Array.from({ length: 100 }, (_, i) => {
          const [x, y] = [(i % 10) * 20 + 10, Math.floor(i / 10) * 20 + 10];
          return i < h.ok ? <circle key={i} cx={x} cy={y} r="7" className="dot-ok" /> : <path key={i} d={`M${x - 6} ${y - 6}L${x + 6} ${y + 6}M${x + 6} ${y - 6}L${x - 6} ${y + 6}`} className="dot-bad" />;
        })}
      </svg>
      <p><b className="good">{h.few ? "Over 99" : h.ok}</b> got an answer</p>
      {h.few ? <p><b className="bad">Fewer than 1</b> failed, {count(sum.failed)} of {count(sum.failed + sum.succeeded)}</p>
        : h.bad.map(([why, n]) => <p key={why}><b className="bad">{n}</b> {ENDED[why]}</p>)}
    </figure>
  );
}

export function StoryTab() {
  const all = useStory();
  const run = useStore((s) => s.result!.study.first);
  const here = useStore((s) => current(all, now(s)));
  const { seek, select } = useStore.getState();
  return (
    <div className="story">
      <Dots run={run} />
      {all.length ? (
        <ol>
          {all.map((m, i) => (
            <li key={i} className={`tone-${m.tone}${i === here ? " is-now" : ""}`}>
              <button type="button" aria-current={i === here || undefined} title="Show this moment on the board" onClick={() => { seek(Math.min(run.series.offered_rps.length - 1, Math.floor(m.at / run.window_s))); if (m.ids.length) select(m.ids); }}>
                <time>{clock(m.at)}</time><span>{m.text}</span>
              </button>
            </li>
          ))}
        </ol>
      ) : <p>Nothing out of the ordinary. The traffic was steady and every part kept up. Try more traffic, or select a part and break it.</p>}
    </div>
  );
}

/** Under the drawing: what is happening now, and what the colours mean. */
export function Caption() {
  const all = useStory();
  const has = useStore((s) => !!s.result);
  const here = useStore((s) => current(all, now(s)));
  const from = useStore((s) => (s.result ? Math.floor(s.at) * s.result.study.first.window_s : 0));
  const playing = useStore((s) => s.playing);
  if (!has) return null;
  const m = here >= 0 ? all[here] : null;
  const time = clock(Math.max(m?.at ?? 0, from));
  return (
    <div className="caption">
      {m && <p className={`tone-${m.tone}`} aria-live={playing ? "off" : "polite"}><time>{time}</time>{m.text}</p>}
      <ul aria-label="What the colours mean">
        <li><i className="key-calm" />Has room</li><li><i className="key-busy" />Over 70% busy</li><li><i className="key-hot" />Overloaded</li><li><i className="key-down" />Down</li>
      </ul>
    </div>
  );
}
