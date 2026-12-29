import { useEffect, useRef, useState, type ReactNode } from "react";
import { costOf, money } from "./costs";
import { nameOf, type Saved } from "./model";
import { count, goalOf, ms, percent, shown } from "./results";
import { testPrint, useStore, type TestName } from "./store";
import { peakOf, type Limit } from "./tests";

function Test({ name, title, ask, button, children, print }: { name: TestName; title: string; ask: string; button: string; children?: ReactNode; print?: string }) {
  const testing = useStore((s) => s.testing);
  const old = useStore((s) => print != null && print !== testPrint(s.saved));
  const { test, stopTest } = useStore.getState();
  const busy = testing?.name === name;
  return (
    <section className="test">
      <div className="test-head">
        <h3>{title}</h3>
        <p>{ask}</p>
        {busy && <progress aria-label={`${title}, progress`} value={testing.done} max={testing.total} />}
        <button type="button" className="plain" disabled={!!testing && !busy} onClick={() => (busy ? stopTest() : void test(name))}>{busy ? "Stop" : print ? "Test again" : button}</button>
      </div>
      {old && !busy && <p className="old">You changed the design since this test.</p>}
      {children}
    </section>
  );
}

const times = (t: number) => `${+t.toFixed(t < 10 ? 2 : 1)} times`;

/** Success against traffic, on a log scale so doublings are evenly spaced. */
function Ladder({ limit }: { limit: Limit }) {
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(500);
  useEffect(() => {
    const o = new ResizeObserver(([e]) => setWidth(Math.max(240, e.contentRect.width)));
    o.observe(box.current!);
    return () => o.disconnect();
  }, []);
  const p = limit.points;
  if (p.length < 2) return <div ref={box} />;
  const [L, R, T, B, H] = [46, 24, 10, 22, 120];
  const [a, b] = [Math.log(p[0].times), Math.log(p[p.length - 1].times)];
  const x = (t: number) => L + 8 + ((Math.log(t) - a) / (b - a)) * (width - L - R - 8);
  const y = (s: number) => T + (1 - s) * (H - T - B);
  let last = -100;
  return (
    <div ref={box} className="ladder">
      <svg width={width} height={H} role="img" aria-label="Share of requests that succeed at each amount of traffic">
        {[0, 0.5, 1].map((v) => <g key={v}><line x1={L} x2={width - R} y1={y(v)} y2={y(v)} className="grid" /><text x={L - 7} y={y(v) + 4} textAnchor="end">{v * 100}%</text></g>)}
        <path d={p.map((q, i) => `${i ? "L" : "M"}${x(q.times).toFixed(1)} ${y(q.success?.mean ?? 0).toFixed(1)}`).join("")} fill="none" stroke="#6b7479" strokeWidth="2" />
        {p.map((q) => {
          const label = x(q.times) - last > 44;
          if (label) last = x(q.times);
          return (
            <g key={q.times}>
              <circle cx={x(q.times)} cy={y(q.success?.mean ?? 0)} r="5" fill={q.ok ? "#14854a" : "#fff"} stroke={q.ok ? "#14854a" : "#d92b2b"} strokeWidth="2.5">
                <title>{`${times(q.times)} today's traffic: ${q.success ? percent(q.success.mean) : "nothing"} succeeded, 99% within ${ms(q.p99?.mean)}. ${q.ok ? "Meets" : "Misses"} the goal.`}</title>
              </circle>
              {label && <text x={x(q.times)} y={H - 5} textAnchor="middle">{+q.times.toFixed(2)}x</text>}
            </g>
          );
        })}
      </svg>
      <p className="hint">Filled points meet the goal, open ones miss it. 1x is the traffic you drew.</p>
    </div>
  );
}

const WHAT = { down: "goes down", slow: "gets 10 times slower", lose: "loses one instance", primary: "loses its primary", machine: "loses a machine" };

export function StressTests() {
  const several = useStore((s) => s.saved.design.nodes.filter((n) => n.kind === "client").length > 1);
  const saved = useStore((s) => s.saved);
  const { limit, drill, fixes, path } = useStore((s) => s.tests);
  const [all, setAll] = useState(false);
  const { select, edit, run } = useStore.getState();
  // Keeps the layout and names, which may have changed since the test.
  const use = (from: Saved) => {
    edit((s) => ({ ...s, design: { ...from.design, nodes: from.design.nodes.map((n) => { const o = s.design.nodes.find((o) => o.id === n.id); return o ? { ...n, x: o.x, y: o.y, name: o.name } : n; }), groups: from.design.groups.map((g) => { const o = s.design.groups.find((o) => o.id === g.id); return o ? { ...o, config: g.config } : g; }) } }));
    void run();
  };
  const peak = limit ? peakOf(limit.saved) : 0;
  const amount = (t: number) => `${times(t)} this traffic${peak ? `, a peak of ${count(peak * t)}/s` : ""}`;
  return (
    <>
      <p className="hint">The goal: {goalOf(saved)}. Change it by selecting nothing on the board.{several && " The figures here are for the group that fares worst."}</p>
      <Test name="limit" title="How much can it take?" ask="Raises the traffic until the goal is missed." button="Find the limit" print={limit?.print}>
        {limit && (
          <>
            <p className="answer">{limit.value.holds == null ? "It misses the goal even with far less traffic" : `It holds up to ${amount(limit.value.holds)}`}</p>
            {limit.value.breaks != null && <p>At {times(limit.value.breaks)}: {limit.value.why} {limit.value.node && <button type="button" className="link" onClick={() => select([limit.value.node!])}>Show it</button>}</p>}
            {limit.value.breaks == null && <p>{limit.value.capped ? "More traffic than that takes too long to simulate, so the limit may be higher." : "No limit was found up to 64 times this traffic."}</p>}
            <Ladder limit={limit.value} />
          </>
        )}
      </Test>
      <Test name="drill" title="What if a part fails?" ask="Breaks each part in turn, without your planned faults." button="Run the drill" print={drill?.print}>
        {drill && (
          <div className="table">
            <table>
              <thead><tr><th>What happens</th><th>Requests that succeed meanwhile{several && ", for the group of users that fares worst"}</th><th>Back to normal</th></tr></thead>
              <tbody>
                {drill.value.rows.map((r) => (
                  <tr key={r.part + r.what}>
                    <th scope="row"><button type="button" className="link" onClick={() => select([r.part])}>{nameOf(drill.saved.design, r.part)}</button> {WHAT[r.what]}</th>
                    <td className={r.during >= 0.99 ? "good" : r.during < 0.5 ? "bad" : ""}>{percent(r.during)}</td>
                    <td className={r.recovers == null ? "bad" : ""}>{r.recovers == null ? "not within the run" : r.recovers < 1 ? "at once" : `after ${Math.round(r.recovers)} s`}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            <p className="hint">Each lasts from {Math.round(drill.value.from)} s to {Math.round(drill.value.to)} s of one run. A lost primary or machine stays away, and its time counts from the loss.</p>
          </div>
        )}
      </Test>
      <Test name="fixes" title="What would help most?" ask="Tries single changes to every part and ranks them." button="Try changes" print={fixes?.print}>
        {fixes && (fixes.value.fixes.length === 0
          ? <p>None of the {fixes.value.tried} changes clearly helped. {(shown(fixes.value.base).success?.mean ?? 0) < 0.99 ? "It may need two changes at once, or a different shape, such as a queue or a cache." : "It is already doing well."}</p>
          : (
            <div className="table">
              <table>
                <thead><tr><th>Change</th><th>Succeeded</th><th>99% within</th>{costOf(fixes.saved, null) && <th>Cost per month</th>}<th /></tr></thead>
                <tbody>
                  <tr><th scope="row">As it is now</th><td>{percent(shown(fixes.value.base).success?.mean ?? 0)}</td><td>{ms(shown(fixes.value.base).p99?.mean)}</td>{costOf(fixes.saved, null) && <td>{money(costOf(fixes.saved, fixes.value.base.first)!.month, saved.currency)}</td>}<td /></tr>
                  {fixes.value.fixes.slice(0, all ? undefined : 6).map((f) => {
                    const cost = costOf(f.saved, f.study.first);
                    return (
                      <tr key={f.label}>
                        <th scope="row" className="left">{f.label}</th>
                        <td>{percent(shown(f.study).success?.mean ?? 0)}</td>
                        <td>{ms(shown(f.study).p99?.mean)}</td>
                        {cost && <td>{money(cost.month, saved.currency)}</td>}
                        <td><button type="button" className="link" disabled={fixes.print !== testPrint(saved)} onClick={() => use(f.saved)}>Use it</button></td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
              <p className="hint">{fixes.value.fixes.length} of {fixes.value.tried} changes clearly helped, each tried on its own over 5 runs. {fixes.value.fixes.length > 6 && <button type="button" className="link" onClick={() => setAll(!all)}>{all ? "Show fewer" : "Show all"}</button>}</p>
            </div>
          ))}
      </Test>
      <Test name="path" title="What would it take?" ask="Stacks the best changes until the goal is met." button="Find a way" print={path?.print}>
        {path && (path.value.steps.length === 0
          ? <p>{path.value.met ? "Nothing. It already meets the goal." : "No single change helps, so there is no first step. It may need a different shape, such as a queue or a cache."}</p>
          : (
            <>
              <p className="answer">{path.value.met ? `${path.value.steps.length} change${path.value.steps.length > 1 ? "s" : ""} would meet the goal` : `Still short of the goal after ${path.value.steps.length} change${path.value.steps.length > 1 ? "s" : ""}`}</p>
              <ol className="steps">
                {path.value.steps.map((f) => {
                  const cost = costOf(f.saved, f.study.first);
                  return <li key={f.label}>{f.label}. <span className="hint">Then {percent(shown(f.study).success?.mean ?? 0)} succeed, 99% within {ms(shown(f.study).p99?.mean)}{cost && `, ${money(cost.month, saved.currency)} a month`}.</span></li>;
                })}
              </ol>
              <p><button type="button" className="plain" disabled={path.print !== testPrint(saved)} onClick={() => use(path.value.steps.at(-1)!.saved)}>Use {path.value.steps.length > 1 ? "all of them" : "it"}</button> <span className="hint">This is one way, not always the cheapest.</span></p>
            </>
          ))}
      </Test>
    </>
  );
}
