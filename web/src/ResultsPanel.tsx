import { useEffect, useId, useMemo, useRef, useState } from "react";
import { count, focus, meets, ms, percent, serves, verdict, type Estimate, type RunResult, type Study } from "./results";
import { sameCrowd } from "./changes";
import { costOf, money } from "./costs";
import { advice, TERMS } from "./advice";
import { nameOf, type Saved } from "./model";
import { StoryTab } from "./Story";
import { StressTests } from "./StressTests";
import { fingerprint, useStore } from "./store";
import { Traces } from "./Traces";
import { Versions } from "./Versions";

/** Moves the playhead: the whole run in about 12 seconds. */
function usePlayback() {
  const playing = useStore((s) => s.playing);
  useEffect(() => {
    if (!playing) return;
    let frame = 0;
    let last = performance.now();
    const tick = (now: number) => {
      const s = useStore.getState();
      const n = s.result?.study.first.series.offered_rps.length ?? 0;
      const at = s.at + ((now - last) / 12_000) * n;
      last = now;
      if (at >= n - 1) return useStore.setState({ at: n - 1, playing: false });
      useStore.setState({ at });
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [playing]);
}

interface Line { name: string; color: string; values: (number | null)[]; area?: boolean; dash?: boolean }

function niceTop(v: number) {
  if (v <= 0) return 1;
  const p = 10 ** Math.floor(Math.log10(v));
  return [1, 2, 2.5, 5, 10].map((m) => m * p).find((x) => x >= v)!;
}

function Chart({ title, lines, format, run, target }: { title: string; lines: Line[]; format(v: number): string; run: RunResult; target?: number | null }) {
  const at = useStore((s) => Math.floor(s.at));
  const seek = useStore((s) => s.seek);
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(420);
  const [hover, setHover] = useState<number | null>(null);
  useEffect(() => {
    const o = new ResizeObserver(([e]) => setWidth(Math.max(200, e.contentRect.width)));
    o.observe(box.current!);
    return () => o.disconnect();
  }, []);
  const n = lines[0].values.length;
  const [L, R, T, B, HT] = [58, 10, 8, 20, 132];
  const top = niceTop(Math.max(...lines.flatMap((l) => l.values.map((v) => v ?? 0)), target ?? 0));
  const x = (i: number) => L + ((i + 0.5) / n) * (width - L - R);
  const y = (v: number) => T + (1 - v / top) * (HT - T - B);
  const draw = (v: (number | null)[]) => {
    let d = "";
    let pen = false;
    v.forEach((q, i) => { if (q == null) { pen = false; return; } d += `${pen ? "L" : "M"}${x(i).toFixed(1)} ${y(q).toFixed(1)}`; pen = true; });
    return d;
  };
  const find = (clientX: number) => {
    const r = box.current!.getBoundingClientRect();
    return Math.max(0, Math.min(n - 1, Math.floor(((clientX - r.left - L) / (width - L - R)) * n)));
  };
  const total = n * run.window_s;
  const show = hover ?? at;
  const step = [1, 2, 5, 10, 15, 20, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 14400, 21600].find((s) => total / s <= 7) ?? total / 6;
  return (
    <figure className="chart">
      <figcaption>
        <strong>{title}</strong>
        {lines.map((l) => <span key={l.name}><i style={{ borderTopColor: l.color, borderTopStyle: l.dash ? "dashed" : "solid" }} />{l.name} <b>{l.values[show] == null ? "none" : format(l.values[show]!)}</b></span>)}
        <span className="when">at {(show * run.window_s).toFixed(1)} s</span>
      </figcaption>
      <div ref={box} onPointerMove={(e) => { setHover(find(e.clientX)); if (e.buttons & 1) seek(find(e.clientX)); }} onPointerLeave={() => setHover(null)} onPointerDown={(e) => { e.currentTarget.setPointerCapture(e.pointerId); seek(find(e.clientX)); }}>
        <svg width={width} height={HT} role="img" aria-label={`${title} over time. The table under "Every part" has the figures.`}>
          {[0, 0.5, 1].map((k) => <g key={k}><line x1={L} x2={width - R} y1={y(top * k)} y2={y(top * k)} className="grid" /><text x={L - 8} y={y(top * k) + 4} textAnchor="end">{k === 0 ? "0" : format(top * k)}</text></g>)}
          {Array.from({ length: Math.floor(total / step) + 1 }, (_, i) => i * step).map((s) => <text key={s} x={L + (s / total) * (width - L - R)} y={HT - 4} textAnchor={s === 0 ? "start" : s > total * 0.97 ? "end" : "middle"}>{s} s</text>)}
          {run.simulated_s - run.measured_s > 0 && <rect x={L} y={T} width={((run.simulated_s - run.measured_s) / total) * (width - L - R)} height={HT - T - B} className="warmup"><title>Warm-up, left out of the totals</title></rect>}
          {lines.filter((l) => l.area).map((l) => <path key={l.name} d={`${draw(l.values)}L${x(n - 1)} ${y(0)}L${x(0)} ${y(0)}Z`} fill={l.color} opacity="0.1" />)}
          {target != null && <><line x1={L} x2={width - R} y1={y(target)} y2={y(target)} className="target" /><text x={width - R} y={y(target) - 5} textAnchor="end">target {format(target)}</text></>}
          {lines.map((l) => <path key={l.name} d={draw(l.values)} fill="none" stroke={l.color} strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" strokeDasharray={l.dash ? "5 4" : undefined} />)}
          <line x1={x(at)} x2={x(at)} y1={T} y2={HT - B} className="playhead" />
          {hover != null && <line x1={x(hover)} x2={x(hover)} y1={T} y2={HT - B} className="cross-hair" />}
          {lines.map((l) => l.values[show] != null && <circle key={l.name} cx={x(show)} cy={y(l.values[show]!)} r="4" fill={l.color} className="ring" />)}
        </svg>
      </div>
    </figure>
  );
}

function Figure({ label, term, now, before, fair, format, better, target }: { fair: boolean; label: string; term: keyof typeof TERMS; now: Estimate | null; before: Estimate | null | undefined; format(v: number): string; better: "higher" | "lower"; target: number | null }) {
  const [open, setOpen] = useState(false);
  const ok = meets(target, now, better);
  // Only call it a change when the two ranges do not overlap.
  const moved = fair && now && before && (now.low > before.high || now.high < before.low);
  const improved = moved && now.mean > before.mean === (better === "higher");
  return (
    <div className={`figure${open ? " is-open" : ""}`}>
      <dt><button type="button" className="term" aria-expanded={open} title={TERMS[term]} onClick={() => setOpen(!open)}>{label}</button></dt>
      {open && <p className="meaning">{TERMS[term]}</p>}
      <dd>{now ? format(now.mean) : "none"}</dd>
      {now && now.low !== now.high && <small>{format(now.low)} to {format(now.high)}</small>}
      {before && <small className={moved ? (improved ? "good" : "bad") : ""}>{fair ? `${moved ? (improved ? "Better" : "Worse") : "No clear change"}, was ${format(before.mean)}` : `Was ${format(before.mean)}, under other conditions`}</small>}
      {ok != null && <small className={ok ? "good" : "bad"}>{ok ? "Meets" : "Misses"} the {format(target!)} target</small>}
    </div>
  );
}

function PartsTable({ run }: { run: RunResult }) {
  const nodes = useStore((s) => s.result!.saved.design.nodes);
  const select = useStore((s) => s.select);
  return (
    <div className="table">
      <table>
        <thead><tr><th>Part</th><th>Busy on average</th><th>At its busiest</th><th>Processor</th><th>Most waiting</th><th>Average wait</th><th>Turned away</th><th>Finished</th><th>Too late</th></tr></thead>
        <tbody>
          {run.nodes.flatMap((n) => {
            const part = nodes.find((p) => p.id === n.id)!;
            return n.pools.map((p) => (
              <tr key={n.id + p.name}>
                <th scope="row"><button type="button" className="link" onClick={() => select([n.id])}>{part.name}{n.pools.length > 1 ? ` (${p.name})` : ""}</button></th>
                <td>{p.slots == null ? "no limit" : percent(Math.min(1, p.utilisation))}</td>
                <td>{p.slots == null ? "no limit" : percent(Math.min(1, Math.max(...p.utilisation_series)))}</td>
                <td>{p.processor == null ? "not set" : percent(p.processor)}</td>
                <td>{count(p.max_waiting)}</td><td>{ms(p.mean_wait_ms)}</td><td>{count(p.rejected)}</td><td>{count(n.completed)}</td><td>{count(n.wasted)}</td>
              </tr>
            ));
          })}
        </tbody>
      </table>
      <p className="hint">Busy counts slots or connections. Processor is how much of its cores was used on average. Too late means the work was finished after its caller had given up.</p>
    </div>
  );
}

/** What each group of users got. The figures for everyone hide the small ones. */
function Groups({ saved, study }: { saved: Saved; study: Study }) {
  const select = useStore((s) => s.select);
  return (
    <div className="table groups">
      <table>
        <thead><tr><th>Each group of users</th><th>Succeeded</th><th>Half within</th><th>99% within</th></tr></thead>
        <tbody>
          {study.sources!.map((x) => {
            const ok = serves(saved, x);
            return (
              <tr key={x.id}>
                <th scope="row"><button type="button" className="link" onClick={() => select([x.id])}>{nameOf(saved.design, x.id)}</button></th>
                <td className={ok.success === false ? "bad" : ""}>{x.success_rate ? percent(x.success_rate.mean) : "none finished"}{ok.success === false && <small>misses the goal</small>}</td>
                <td>{ms(x.p50_ms?.mean)}</td>
                <td className={ok.p99 === false ? "bad" : ""}>{ms(x.p99_ms?.mean)}{ok.p99 === false && <small>misses the goal</small>}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

export function Results() {
  usePlayback();
  const { result, before, running, playing, saved } = useStore();
  const { play, select } = useStore.getState();
  const [tab, setTab] = useState<"story" | "time" | "parts" | "trace" | "tests" | "versions">("story");
  const tabs = useId();
  const [whose, setWhose] = useState<string | null>(null);
  const stale = useMemo(() => !!result && fingerprint(saved) !== result.print, [saved, result]);
  if (!result) {
    return <section className="results is-empty" aria-label="Results"><p>{running ? "Running the simulation" : "Press Run to send traffic through the design and see where it breaks."}</p></section>;
  }
  const { study } = result;
  const run = study.first;
  const v = verdict(result.saved, study);
  const ideas = advice(result.saved, study, v);
  const t = saved.targets;
  const several = !!study.sources?.length;
  // The charts start with the group that fares worst.
  const chosen = whose === "" ? undefined : run.sources?.find((x) => x.id === whose) ?? focus(run) ?? undefined;
  const lines = (chosen ?? run).series;
  const b = before?.study;
  const cost = costOf(result.saved, run);
  const fair = !before || sameCrowd(before.saved, result.saved);
  const was = before && costOf(before.saved, before.study.first);
  return (
    <section className={`results${(stale || running) && tab !== "tests" && tab !== "versions" ? " is-stale" : ""}`} aria-label="Results">
      <div className="summary">
        <div className={`verdict ${v.state}`} aria-live="polite">
          <h2>{v.title}</h2>
          {stale && <p className="stale">You changed the design since this run. Run it again to update.</p>}
          {v.detail.map((d) => <p key={d}>{d}</p>)}
          {v.node && <button type="button" className="link" onClick={() => select([v.node!])}>Show {nameOf(result.saved.design, v.node)}</button>}
        </div>
        {ideas.length > 0 && (
          <div className="ideas">
            <h3>What you could try</h3>
            <ul>{ideas.map((a) => <li key={a.title}><strong>{a.title}.</strong> {a.why}</li>)}</ul>
            <button type="button" className="link" onClick={() => { setTab("tests"); void useStore.getState().test("fixes"); }}>Measure which change helps most here</button>
          </div>
        )}
        {several && <Groups saved={{ ...result.saved, targets: t }} study={study} />}
        {several && <h3 className="everyone">All of them together</h3>}
        <dl className="figures">
          <Figure fair={fair} term="success" label="Succeeded" now={study.success_rate} before={b?.success_rate} format={percent} better="higher" target={several ? null : t.success} />
          <Figure fair={fair} term="goodput" label="Answered per second" now={study.goodput_rps} before={b?.goodput_rps} format={count} better="higher" target={null} />
          <Figure fair={fair} term="p50" label="Half answered within" now={study.p50_ms} before={b?.p50_ms} format={ms} better="lower" target={null} />
          <Figure fair={fair} term="p99" label="99% answered within" now={study.p99_ms} before={b?.p99_ms} format={ms} better="lower" target={several ? null : t.p99_ms} />
          {cost && (
            <div className="figure">
              <dt>Cost per month</dt>
              <dd>{money(cost.month, result.saved.currency)}</dd>
              {cost.perMillion != null && <small>{money(cost.perMillion, result.saved.currency)} per million answers, if this traffic lasted all month</small>}
              {was && was.month !== cost.month && <small>was {money(was.month, before!.saved.currency)}</small>}
            </div>
          )}
        </dl>
        <p className="hint">{study.runs > 1 ? `Averages of ${study.runs} runs, with 95% ranges. The board and charts show the first run.` : "One run. Add repeats to see how much luck matters."} Times cover successful requests only.</p>
      </div>
      <div className="detail">
        <div className="tabs" role="tablist" aria-label="Details">
          <button type="button" className="plain play" onClick={() => play(!playing)}>{playing ? "Pause" : "Replay"}</button>
          {([["story", "What happened"], ["time", "Over time"], ["parts", "Every part"], ["trace", "Follow a request"], ["tests", "Stress tests"], ["versions", "Versions"]] as const).map(([k, label]) => <button key={k} id={`${tabs}-${k}`} role="tab" type="button" aria-selected={tab === k} aria-controls={`${tabs}-panel`} onClick={() => setTab(k)}>{label}</button>)}
        </div>
        <div id={`${tabs}-panel`} role="tabpanel" aria-labelledby={`${tabs}-${tab}`}>
          {tab === "story" ? <StoryTab /> : tab === "time" ? (
            <>
              {several && <label className="whose">Show <select value={chosen?.id ?? ""} onChange={(e) => setWhose(e.target.value)}><option value="">everyone together</option>{run.sources!.map((x) => <option key={x.id} value={x.id}>{nameOf(result.saved.design, x.id)}</option>)}</select></label>}
              <Chart title="Requests per second" run={run} format={count} lines={[
                { name: "sent", color: "#6b7479", values: lines.offered_rps, dash: true },
                { name: "answered", color: "#1f5fd0", values: lines.succeeded_rps, area: true },
                { name: "failed", color: "#d92b2b", values: lines.failed_rps },
              ]} />
              <Chart title="Response time" run={run} format={(x) => ms(x)} target={t.p99_ms} lines={[
                { name: "half within", color: "#6b7479", values: lines.p50_ms, dash: true },
                { name: "99% within", color: "#db6a00", values: lines.p99_ms },
              ]} />
            </>
          ) : tab === "parts" ? <PartsTable run={run} /> : tab === "trace" ? <Traces /> : tab === "tests" ? <StressTests /> : <Versions />}
        </div>
      </div>
    </section>
  );
}
