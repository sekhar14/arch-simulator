import { useState } from "react";
import { ms, type Reason, type Span, type Trace } from "./results";
import { useStore } from "./store";

const NAMES = { typical: "A typical one", slow: "A slow one", failed: "A failed one" };
const ENDS: Record<Reason, string> = { timeout: "timed out", overloaded: "turned away", crashed: "part was down", error: "error", limited: "over the rate limit", blocked: "breaker open", full: "too many calls at once" };

interface Piece { kind: "wait" | "work" | "call"; from: number; to: number }
function pieces(s: Span, end: number): Piece[] {
  const stop = s.ended_ms ?? end;
  const out: Piece[] = [];
  const add = (kind: Piece["kind"], from: number | null, to: number | null) => { if (from != null && to != null && to > from) out.push({ kind, from, to }); };
  if (s.work_ms == null) add(s.parent == null ? "call" : "wait", s.reached_ms, stop);
  else {
    add("wait", s.reached_ms, s.work_ms);
    add("work", s.work_ms, s.worked_ms ?? stop);
    add("call", s.worked_ms, stop);
  }
  return out;
}

function depth(t: Trace, i: number): number {
  let d = 0;
  for (let p = t.spans[i].parent; p != null; p = t.spans[p].parent) d++;
  return d;
}

export function Traces() {
  const result = useStore((s) => s.result)!;
  const select = useStore((s) => s.select);
  const [what, setWhat] = useState<Trace["what"]>("slow");
  const traces = result.study.traces ?? [];
  const t = traces.find((x) => x.what === what) ?? traces[0];
  if (!t) return <p>No request finished, so there is none to follow.</p>;
  const part = (id: string) => result.saved.design.nodes.find((n) => n.id === id)!;
  const kind = (s: Span) => part(s.node).kind;
  const took = t.took_ms ?? 0;
  // Work that outlives the request is cut off a little past its end.
  const last = Math.max(...t.spans.map((s) => s.ended_ms ?? s.sent_ms), took);
  const end = Math.max(0.001, Math.min(last, took * 1.25));
  const own = t.spans.flatMap((s) => pieces(s, end).filter((p) => p.kind !== "call" && kind(s) !== "load_balancer" && kind(s) !== "dns").map((p) => ({ ...p, node: s.node, size: Math.min(p.to, took) - p.from })));
  const most = own.sort((a, b) => b.size - a.size)[0];
  const tries = t.spans.filter((s) => s.parent === 0).length;
  const x = (v: number) => `${Math.min(100, (v / end) * 100)}%`;
  return (
    <div className="traces">
      <div className="trace-pick">
        {traces.map((x) => <button key={x.what} type="button" className="plain" aria-pressed={x === t} onClick={() => setWhat(x.what)}>{NAMES[x.what]}, {ms(x.took_ms)}</button>)}
      </div>
      <p>
        {t.spans[0].failure ? `Sent ${t.began_s.toFixed(1)} s in. It failed: ${ENDS[t.spans[0].failure]}. ` : `Sent ${t.began_s.toFixed(1)} s in. `}
        {most && most.size > 0 && `The longest stretch was ${ms(most.size)} ${most.kind === "wait" ? "waiting for a free slot" : "of work"} at ${part(most.node).name}.`}
        {tries > 1 && ` The sender tried ${tries} times.`}
      </p>
      <div className="key">
        <span><i className="k-wait" />Waiting for a slot</span><span><i className="k-work" />Working</span><span><i className="k-call" />Waiting for other parts</span><span><i className="k-fail" />Failed here</span>
      </div>
      <div className="falls">
        {t.spans.slice(0, 80).map((s, i) => (
          <Row key={i} name={part(s.node).name} pad={depth(t, i)} onPick={() => select([s.node])}
            took={s.failure ? ENDS[s.failure] : s.gave_up_ms != null ? "too late" : ms((s.ended_ms ?? end) - s.sent_ms)} bad={!!s.failure || s.gave_up_ms != null}>
            {pieces(s, end).filter((p) => p.from < end).map((p, n) => <i key={n} className={`k-${p.kind}`} style={{ left: x(p.from), width: `calc(${x(Math.min(p.to, end))} - ${x(p.from)})` }} title={`${{ wait: "Waiting for a slot", work: "Working", call: "Waiting for other parts" }[p.kind]}: ${ms(p.to - p.from)}`} />)}
            {s.failure && s.ended_ms != null && s.ended_ms <= end && <i className="k-fail" style={{ left: `calc(${x(s.ended_ms)} - 4px)`, width: 4 }} title={ENDS[s.failure]} />}
            {s.gave_up_ms != null && <i className="k-fail" style={{ left: `calc(${x(s.gave_up_ms)} - 4px)`, width: 4 }} title="The caller stopped waiting" />}
          </Row>
        ))}
      </div>
      {t.spans.length > 80 && <p className="hint">Showing the first 80 of {t.spans.length} calls.</p>}
      <p className="hint">These are real requests from the first run. Work behind a queue goes on after the sender has its answer.</p>
    </div>
  );
}

function Row({ name, pad, took, bad, onPick, children }: { name: string; pad: number; took: string; bad: boolean; onPick(): void; children: React.ReactNode }) {
  return (
    <>
      <button type="button" className="who link" style={{ paddingLeft: Math.min(pad, 8) * 12, textAlign: "left" }} onClick={onPick}>{name}</button>
      <div className="lane">{children}</div>
      <span className={`took${bad ? " bad" : ""}`}>{took}</span>
    </>
  );
}
