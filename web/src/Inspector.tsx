import { useEffect, useId, useState, type ReactNode } from "react";
import { fitPercentiles, fitSamples, readTraffic, type Fit } from "./measured";
import { faultText } from "./faults";
import { boxLook, lookOf } from "./library";
import { clusterOf, KINDS, nameOf, type Box, type Fault, type Field, type Part, type Shape, type Traffic } from "./model";
import { useStore } from "./store";

const tidy = (v: number) => String(+v.toFixed(6));

/** Commits a number as soon as it is valid, and says what is wrong if not. */
export function NumberBox({ label, value, unit, help, min, max, whole, percent, empty, onChange }: Omit<Field, "key"> & { value: number | null; empty?: string; onChange(v: number | null): void }) {
  const id = useId();
  const shown = value == null ? "" : tidy(percent ? value * 100 : value);
  const [draft, setDraft] = useState(shown);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => { setDraft((d) => (d.trim() !== "" && Number(d) === Number(shown) && shown !== "" ? d : shown)); setError(null); }, [shown]);
  const scale = percent ? 100 : 1;
  const change = (text: string) => {
    setDraft(text);
    if (text.trim() === "" && empty != null) { setError(null); return onChange(null); }
    const v = Number(text);
    const [lo, hi] = [min * scale, max * scale];
    if (text.trim() === "" || !Number.isFinite(v)) return setError("Enter a number");
    if (v < lo || v > hi) return setError(v < lo ? `At least ${tidy(lo)}` : `At most ${hi.toLocaleString("en-US")}`);
    if (whole && !Number.isInteger(v)) return setError("Use a whole number");
    setError(null);
    onChange(v / scale);
  };
  return (
    <div className={`field${error ? " is-wrong" : ""}`}>
      <label htmlFor={id}>{label}</label>
      <span className="box">
        <input id={id} inputMode="decimal" autoComplete="off" value={draft} placeholder={empty} aria-invalid={!!error} aria-describedby={error || help ? `${id}-h` : undefined}
          onChange={(e) => change(e.target.value)} onBlur={() => { if (error) { setDraft(shown); setError(null); } }} />
        {unit && <span>{unit}</span>}
      </span>
      {(error || help) && <small id={`${id}-h`}>{error ?? help}</small>}
    </div>
  );
}

function Choice<T extends string>({ label, value, options, onChange }: { label: string; value: T; options: [T, string][]; onChange(v: T): void }) {
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <select id={id} value={value} onChange={(e) => onChange(e.target.value as T)}>
        {options.map(([v, t]) => <option key={v} value={v}>{t}</option>)}
      </select>
    </div>
  );
}

function Group({ title, children }: { title: string; children: ReactNode }) {
  return <section className="group"><h3>{title}</h3>{children}</section>;
}

function TrafficFields({ part }: { part: Part }) {
  const update = useStore((s) => s.updatePart);
  const run = useStore((s) => s.saved.run);
  const t = part.config.traffic as Traffic;
  const put = (traffic: Traffic, tag: string) => update(part.id, { config: { ...part.config, traffic } }, `${part.id}.${tag}`);
  const seconds = { min: 0, max: 86_400, unit: "s" };
  const shapes: Record<Shape["type"], (rate: number) => Shape> = {
    steady: () => ({ type: "steady" }),
    spike: () => ({ type: "spike", multiplier: 5, start_s: Math.round(run.duration_s / 3), end_s: Math.round(run.duration_s / 2) }),
    ramp: (rate) => ({ type: "ramp", to_rate: rate * 5, start_s: run.warmup_s, end_s: run.duration_s }),
    pulse: () => ({ type: "pulse", multiplier: 10, every_s: Math.round(run.duration_s / 3), for_s: Math.max(1, Math.round(run.duration_s / 30)) }),
    wave: () => ({ type: "wave", low: 0.2, period_s: run.duration_s }),
    recorded: (rate) => ({ type: "recorded", points: [[0, rate], [run.duration_s, rate]] }),
  };
  return (
    <>
      <Choice label="Kind of traffic" value={t.mode} options={[["open", "Keeps coming, like a public site"], ["closed", "A fixed group who wait for answers"]]}
        onChange={(mode) => put(mode === "open" ? { mode, rate: 100, shape: { type: "steady" } } : { mode, users: 100, think_ms: 1000 }, "mode")} />
      {t.mode === "closed" ? (
        <>
          <NumberBox label="Users" value={t.users} min={1} max={1_000_000} whole onChange={(v) => put({ ...t, users: v! }, "users")} />
          <NumberBox label="Pause between requests" unit="ms" value={t.think_ms} min={0} max={86_400_000} onChange={(v) => put({ ...t, think_ms: v! }, "think")} />
        </>
      ) : (
        <>
          {t.shape.type !== "recorded" && <NumberBox label="Requests per second" value={t.rate} min={0} max={10_000_000} onChange={(v) => put({ ...t, rate: v! }, "rate")} />}
          <Choice label="Pattern" value={t.shape.type} options={[["steady", "Steady"], ["spike", "Spike"], ["ramp", "Grows over time"], ["pulse", "Bursts, again and again"], ["wave", "Rises and falls, like a day"], ["recorded", "Recorded, from your monitoring"]]} onChange={(type) => put({ ...t, shape: shapes[type](t.rate) }, "shape")} />
          {t.shape.type === "recorded" && <Recording part={part} points={t.shape.points} />}
          {t.shape.type === "spike" && ((s) => (
            <>
              <NumberBox label="Spike size" unit="times" value={s.multiplier} min={0} max={10_000} onChange={(v) => put({ ...t, shape: { ...s, multiplier: v! } }, "mult")} />
              <NumberBox label="Starts at" {...seconds} value={s.start_s} max={s.end_s} onChange={(v) => put({ ...t, shape: { ...s, start_s: v! } }, "start")} />
              <NumberBox label="Ends at" {...seconds} value={s.end_s} min={s.start_s} onChange={(v) => put({ ...t, shape: { ...s, end_s: v! } }, "end")} />
            </>
          ))(t.shape)}
          {t.shape.type === "pulse" && ((s) => (
            <>
              <NumberBox label="Burst size" unit="times" value={s.multiplier} min={0} max={10_000} onChange={(v) => put({ ...t, shape: { ...s, multiplier: v! } }, "mult")} />
              <NumberBox label="One every" unit="s" value={s.every_s} min={Math.max(0.001, s.for_s)} max={86_400} onChange={(v) => put({ ...t, shape: { ...s, every_s: v! } }, "every")} />
              <NumberBox label="Lasts" unit="s" value={s.for_s} min={0} max={s.every_s} onChange={(v) => put({ ...t, shape: { ...s, for_s: v! } }, "for")} />
            </>
          ))(t.shape)}
          {t.shape.type === "wave" && ((s) => (
            <>
              <NumberBox label="At its quietest" unit="%" percent help="Compared with the rate above, which is the peak" value={s.low} min={0} max={1} onChange={(v) => put({ ...t, shape: { ...s, low: v! } }, "low")} />
              <NumberBox label="From quiet to quiet" unit="s" help="Squeeze a day into the simulated time" value={s.period_s} min={0.001} max={864_000} onChange={(v) => put({ ...t, shape: { ...s, period_s: v! } }, "period")} />
            </>
          ))(t.shape)}
          {t.shape.type === "ramp" && ((s) => (
            <>
              <NumberBox label="Grows to" unit="/s" value={s.to_rate} min={0} max={10_000_000} onChange={(v) => put({ ...t, shape: { ...s, to_rate: v! } }, "to")} />
              <NumberBox label="Starts at" {...seconds} value={s.start_s} max={s.end_s} onChange={(v) => put({ ...t, shape: { ...s, start_s: v! } }, "start")} />
              <NumberBox label="Ends at" {...seconds} value={s.end_s} min={s.start_s} onChange={(v) => put({ ...t, shape: { ...s, end_s: v! } }, "end")} />
            </>
          ))(t.shape)}
        </>
      )}
    </>
  );
}

function Recording({ part, points }: { part: Part; points: [number, number][] }) {
  const edit = useStore((s) => s.edit);
  const [text, setText] = useState("");
  const [error, setError] = useState<string | null>(null);
  const id = useId();
  const last = points[points.length - 1][0];
  const use = () => {
    const read = readTraffic(text);
    if (typeof read === "string") return setError(read);
    setError(null);
    setText("");
    const end = Math.max(1, read[read.length - 1][0]);
    // The run lasts as long as the recording.
    edit((s) => ({
      ...s,
      run: { ...s.run, duration_s: end, warmup_s: Math.min(s.run.warmup_s, end / 10) },
      design: { ...s.design, nodes: s.design.nodes.map((n) => (n.id === part.id ? { ...n, config: { ...n.config, traffic: { mode: "open", rate: 100, shape: { type: "recorded", points: read } } } } : n)) },
    }));
  };
  return (
    <div className="paste">
      <small>{points.length} points over {last.toLocaleString("en-US")} s, up to {Math.max(...points.map((p) => p[1])).toLocaleString("en-US")}/s</small>
      <label htmlFor={id}>Paste a time and requests per second on each line</label>
      <textarea id={id} rows={4} value={text} placeholder={"2026-01-05 09:00, 120\n2026-01-05 09:01, 180"} onChange={(e) => setText(e.target.value)} />
      {error && <small className="bad">{error}</small>}
      <button type="button" className="plain" disabled={!text.trim()} onClick={use}>Use this traffic</button>
    </div>
  );
}

/** Fills in a time and its variation from real measurements. */
function Measured({ options, onFit }: { options: [string, string][]; onFit(key: string, fit: Fit): void }) {
  const [key, setKey] = useState(options[0][0]);
  const [p50, setP50] = useState("");
  const [p99, setP99] = useState("");
  const [list, setList] = useState("");
  const id = useId();
  const fit = list.trim() ? fitSamples(list) : p50.trim() && p99.trim() ? fitPercentiles(Number(p50), Number(p99)) : null;
  return (
    <details className="measured">
      <summary>Fill in from measurements</summary>
      <div className="paste">
        {options.length > 1 && <Choice label="These are" value={key} options={options} onChange={setKey} />}
        <div className="pair">
          <label>Half within, ms<input inputMode="decimal" value={p50} onChange={(e) => setP50(e.target.value)} /></label>
          <label>99% within, ms<input inputMode="decimal" value={p99} onChange={(e) => setP99(e.target.value)} /></label>
        </div>
        <label htmlFor={id}>Or paste a list of times in ms</label>
        <textarea id={id} rows={2} value={list} onChange={(e) => setList(e.target.value)} />
        <small>Measure at low traffic, without the time spent on other parts. Otherwise waiting is counted twice.</small>
        {typeof fit === "string" && <small className="bad">{fit}</small>}
        {fit && typeof fit === "object" && <button type="button" className="plain" onClick={() => onFit(key, fit)}>Use {+fit.mean.toPrecision(3)} ms, variation {+fit.cv.toFixed(2)}</button>}
      </div>
    </details>
  );
}

function Switch({ label, help, on, onChange }: { label: string; help?: string; on: boolean; onChange(on: boolean): void }) {
  return <label className="check"><input type="checkbox" checked={on} onChange={(e) => onChange(e.target.checked)} /><span>{label}{help && <small>{help}</small>}</span></label>;
}

type NewFault = Fault extends infer F ? (F extends Fault ? Omit<F, "node" | "start_s" | "end_s"> : never) : never;

/** Planned failures of a part, a box or a connection. */
function Faults({ id, can }: { id: string; can: [string, NewFault][] }) {
  const all = useStore((s) => s.saved.design.faults);
  const run = useStore((s) => s.saved.run);
  const design = useStore((s) => s.design);
  const mine = all.map((f, i) => [f, i] as const).filter(([f]) => f.node === id);
  const put = (i: number, f: Fault, tag: string) => design((d) => ({ ...d, faults: d.faults.map((x, n) => (n === i ? f : x)) }), `fault${i}.${tag}`);
  const add = (f: NewFault) =>
    design((d) => ({ ...d, faults: [...d.faults, { node: id, start_s: Math.round(run.duration_s / 3), end_s: Math.round(run.duration_s / 2), ...f } as Fault] }));
  return (
    <Group title="Break it">
      {mine.map(([f, i]) => (
        <div key={i} className="fault">
          <div className="fault-head">
            <strong>{faultText(f).replace(/^./, (c) => c.toUpperCase())}</strong>
            <button type="button" className="link" onClick={() => design((d) => ({ ...d, faults: d.faults.filter((_, n) => n !== i) }))}>Remove</button>
          </div>
          {f.effect === "slow" && <NumberBox label="Slower by" unit="times" value={f.factor} min={0.01} max={10_000} onChange={(v) => put(i, { ...f, factor: v! }, "factor")} />}
          {f.effect === "errors" && <NumberBox label="Requests that fail" unit="%" percent value={f.rate} min={0} max={1} onChange={(v) => put(i, { ...f, rate: v! }, "rate")} />}
          {f.effect === "lose" && <NumberBox label="Instances lost" unit="%" percent help="As when one of three zones fails" value={f.share} min={0} max={1} onChange={(v) => put(i, { ...f, share: v! }, "share")} />}
          {f.effect === "machines" && <NumberBox label="Machines lost" whole value={f.count} min={1} max={10_000} onChange={(v) => put(i, { ...f, count: v! }, "count")} />}
          {f.effect === "release" && <NumberBox label="Requests it fails" unit="%" percent help="0 for a release that works" value={f.errors} min={0} max={1} onChange={(v) => put(i, { ...f, errors: v! }, "errors")} />}
          {f.effect === "delay" && <NumberBox label="Longer by" unit="ms" help="Each way" value={f.ms} min={0} max={86_400_000} onChange={(v) => put(i, { ...f, ms: v! }, "ms")} />}
          <NumberBox label={f.effect === "release" ? "Starts at" : "From"} unit="s" value={f.start_s} min={0} max={f.end_s} onChange={(v) => put(i, { ...f, start_s: v! }, "from")} />
          <NumberBox label={f.effect === "release" ? "Rolled back at" : "Until"} unit="s" help={f.effect === "release" ? "Only if it fails requests" : undefined} value={f.end_s} min={f.start_s} max={86_400} onChange={(v) => put(i, { ...f, end_s: v! }, "to")} />
        </div>
      ))}
      <div className="pair wrap">{can.map(([label, f]) => <button key={label} type="button" className="plain" onClick={() => add(f)}>{label}</button>)}</div>
    </Group>
  );
}
function partFaults(p: Part): [string, NewFault][] {
  const out: [string, NewFault][] = [["Take it down", { effect: "crash" }]];
  if (p.kind !== "dns" && p.kind !== "load_balancer") out.push(["Slow it down", { effect: "slow", factor: 5 }]);
  if (!["load_balancer", "queue", "dns", "stream"].includes(p.kind)) out.push(["Return errors", { effect: "errors", rate: 0.2 }]);
  if (p.kind === "service") out.push(["Lose instances", { effect: "lose", share: 0.333 }], ["Ship a bad release", { effect: "release", errors: 0.5 }], ["Ship a good release", { effect: "release", errors: 0 }]);
  if (p.kind === "database") out.push(["Lose the primary", { effect: "primary" }]);
  return out;
}

function About({ look }: { look: { why: string; watch: string; guess?: string } }) {
  return (
    <details className="about">
      <summary>What is this for?</summary>
      <p>{look.why}</p>
      <p><strong>Watch out:</strong> {look.watch}</p>
      {look.guess && <p className="hint">{look.guess} Replace them with your own.</p>}
    </details>
  );
}

const TIMES: Partial<Record<Part["kind"], [string, string][]>> = {
  service: [["service_ms", "Own work"]],
  cache: [["latency_ms", "Lookups"]],
  database: [["read_ms", "Reads"], ["write_ms", "Writes"]],
  queue: [["work_ms", "Work per message"]],
  external: [["latency_ms", "Answers"]],
  function: [["service_ms", "Own work"]],
  stream: [["work_ms", "Work per event"]],
  store: [["read_ms", "Reads"], ["write_ms", "Writes"]],
};

function PartPanel({ part }: { part: Part }) {
  const update = useStore((s) => s.updatePart);
  const remove = useStore((s) => s.remove);
  const currency = useStore((s) => s.saved.currency);
  const cluster = useStore((s) => clusterOf(s.saved.design, part));
  const releases = useStore((s) => s.saved.design.faults.some((f) => f.node === part.id && f.effect === "release"));
  const targets = useStore((s) => s.saved.design.edges.filter((e) => e.from === part.id).map((e) => nameOf(s.saved.design, e.to)).join(", then "));
  const info = KINDS[part.kind];
  const look = lookOf(part);
  const c = part.config;
  const grows = (c.max_instances as number) > (c.instances as number);
  const set = (config: Part["config"]) => update(part.id, { config: { ...c, ...config } });
  const nameId = useId();
  const own = info.fields.filter((f) => !["timeout_ms", "retries", "backoff_ms"].includes(f.key));
  const waits = info.fields.filter((f) => !own.includes(f));
  const box = ({ key, ...rest }: Field) => (
    <NumberBox key={key} {...rest} value={c[key] as number} onChange={(v) => update(part.id, { config: { ...c, [key]: v! } }, `${part.id}.${key}`)} />
  );
  return (
    <>
      <header>
        <label htmlFor={nameId} className="sr">Name</label>
        <input id={nameId} className="name" maxLength={80} value={part.name} onChange={(e) => update(part.id, { name: e.target.value }, `${part.id}.name`)} onBlur={() => !part.name.trim() && update(part.id, { name: look.title })} />
        <p>{look.what}.</p>
        <About look={look} />
      </header>
      <Group title={part.kind === "client" ? "Who is calling" : "How it works"}>
        {part.kind === "client" && <TrafficFields part={part} />}
        {(part.kind === "load_balancer" || part.kind === "dns") && (
          <>
            <Choice label={part.kind === "dns" ? "Sends callers to" : "Sends each request to"} value={c.policy as string}
              options={part.kind === "dns"
                ? [["round_robin", "The next one in turn"], ["weighted", "Each one's share"], ["failover", "The first that works"]]
                : [["round_robin", "The next one in turn"], ["least_outstanding", "The least busy one"], ["random", "A random one"], ["weighted", "Each one's share"], ["failover", "The first that works"]]}
              onChange={(policy) => update(part.id, { config: { ...c, policy } })} />
            {c.policy === "weighted" && <p className="hint">Set the shares by selecting its connections.</p>}
            {c.policy === "failover" && targets && <p className="hint">In this order: {targets}.</p>}
            <Switch label="Skip parts that are down" help="By checking each one regularly" on={c.health_checks as boolean} onChange={(health_checks) => set({ health_checks })} />
            {c.health_checks && (
              <>
                {box({ key: "check_every_s", label: "Checks each one every", min: 0, max: 86_400, unit: "s", help: "0 notices everything at once, which real ones cannot" })}
                {(c.check_every_s as number) > 0 && box({ key: "fail_after", label: "Failed checks to skip it", min: 1, max: 100, whole: true })}
                {(c.check_every_s as number) > 0 && box({ key: "pass_after", label: "Passed checks to use it", min: 1, max: 100, whole: true })}
              </>
            )}
          </>
        )}
        {own.map(box)}
        {"cores" in c && (
          <>
            {box({ key: "cores", label: "Processor cores", min: 0, max: 10_000, help: `On each ${part.kind === "service" ? "instance" : "machine"}. Whatever runs at once shares them. 0 means no limit, which is rarely true` })}
            {(c.cores as number) > 0 && part.kind === "service" && box({ key: "work_cpu", label: "Own work that needs it", min: 0, max: 1, percent: true, unit: "%", help: "The rest is waiting, for a disk for example" })}
            {(c.cores as number) > 0 && part.kind === "database" && box({ key: "read_cpu", label: "Of a read, on the processor", min: 0, max: 1, percent: true, unit: "%", help: "Processor time used, divided by queries and by their time. Near 100% when the data fits in memory" })}
            {(c.cores as number) > 0 && part.kind === "database" && box({ key: "write_cpu", label: "Of a write, on the processor", min: 0, max: 1, percent: true, unit: "%", help: "Small writes mostly wait for the disk" })}
          </>
        )}
        {part.kind === "cache" && <Switch label="Go straight on when it is down" help="Instead of failing the request" on={c.bypass as boolean} onChange={(bypass) => set({ bypass })} />}
        {part.kind === "cache" && <Switch label="Comes back empty after a crash" help="Then it has to fetch everything again" on={(c.items as number) > 0} onChange={(on) => set({ items: on ? 100_000 : 0 })} />}
        {part.kind === "cache" && (c.items as number) > 0 && (
          <>
            {box({ key: "items", label: "Different items it holds", min: 1, max: 1_000_000, whole: true })}
            {box({ key: "skew", label: "Popularity skew", min: 0, max: 3, help: "0 wants all equally often. Web traffic is around 0.6 to 0.9" })}
          </>
        )}
        {cluster && box({ key: "cpu", label: "Processor per pod", min: 0.001, max: 1000, unit: "cores", help: `Each machine of ${cluster.name} has ${cluster.config.cpu}` })}
        {(cluster || releases) && !grows && box({ key: "start_s", label: "Starting one takes", min: 0, max: 86_400, unit: "s" })}
        {(part.kind === "service" || part.kind === "function") && <Switch label="Call its parts all at once" help="Instead of one after another" on={c.parallel as boolean} onChange={(parallel) => set({ parallel })} />}
        {part.kind in TIMES && <Measured options={TIMES[part.kind]!} onFit={(key, fit) => set({ [key]: +fit.mean.toPrecision(4), cv: fit.cv })} />}
      </Group>
      {part.kind === "service" && (
        <Group title="Scaling">
          <Switch label="Add instances automatically" help="By the rules Kubernetes uses" on={grows} onChange={(on) => set({ max_instances: on ? (c.instances as number) * 5 : 0 })} />
          {grows && (
            <>
              {box({ key: "max_instances", label: "At most", min: (c.instances as number) + 1, max: 100_000, whole: true })}
              {box({ key: "scale_target", label: "Keep slots busy", min: 0.01, max: 1, percent: true, unit: "%" })}
              {box({ key: "start_s", label: "Starting one takes", min: 0, max: 86_400, unit: "s" })}
              {box({ key: "shrink_s", label: "Wait before removing", min: 0, max: 86_400, unit: "s" })}
            </>
          )}
        </Group>
      )}
      {part.kind === "database" && (
        <Group title="If the primary is lost">
          {(c.replicas as number) > 0 ? (
            <>
              <Switch label="A replica takes over" help="Until then, writes fail and reads go on" on={c.failover as boolean} onChange={(failover) => set({ failover })} />
              {c.failover && box({ key: "failover_s", label: "Taking over takes", min: 0, max: 86_400, unit: "s" })}
              {c.failover && box({ key: "lag_ms", label: "Replicas run behind by", min: 0, max: 86_400_000, unit: "ms", help: "Writes this fresh are lost. 0 if they share storage or confirm every write" })}
            </>
          ) : <p className="hint">Nothing can take over. Add a read replica first.</p>}
        </Group>
      )}
      {"rate_limit" in c && (
        <Group title="Rate limit">
          {box({ key: "rate_limit", label: "Requests per second", min: 0, max: 10_000_000, help: "0 means no limit" })}
          {(c.rate_limit as number) > 0 && box({ key: "burst", label: "Burst", min: 1, max: 10_000_000, help: "Requests it lets through at once after a quiet time" })}
        </Group>
      )}
      {waits.length > 0 && (
        <Group title="When it waits for an answer">
          {waits.map(box)}
          {part.kind !== "client" && <Switch label="Stop calling a part that keeps failing" help="A circuit breaker, judged on the last 100 calls" on={(c.breaker as number) > 0} onChange={(on) => set({ breaker: on ? 0.5 : 0 })} />}
          {part.kind !== "client" && (c.breaker as number) > 0 && (
            <>
              {box({ key: "breaker", label: "When this many fail", min: 0.01, max: 1, percent: true, unit: "%" })}
              {box({ key: "breaker_s", label: "Try again after", min: 0.001, max: 86_400, unit: "s" })}
            </>
          )}
        </Group>
      )}
      {part.kind !== "client" && <Faults id={part.id} can={partFaults(part)} />}
      {part.kind !== "client" && (
        <Group title="Price">
          <NumberBox label={part.kind === "external" || part.kind === "function" ? "Per 1,000 calls" : part.kind === "service" || part.kind === "database" ? "Each machine, per month" : "Per month"} unit={currency} value={part.cost} min={0} max={1e9} onChange={(v) => update(part.id, { cost: v! }, `${part.id}.cost`)} />
        </Group>
      )}
      <button type="button" className="link danger" onClick={() => remove([part.id])}>Delete {part.name}</button>
    </>
  );
}

function WirePanel({ id }: { id: string }) {
  const wire = useStore((s) => s.saved.design.edges.find((e) => e.id === id))!;
  const nodes = useStore((s) => s.saved.design.nodes);
  const only = useStore((s) => s.saved.design.edges.filter((e) => e.from === s.saved.design.edges.find((x) => x.id === id)!.from).length === 1);
  const update = useStore((s) => s.updateWire);
  const remove = useStore((s) => s.remove);
  const from = nodes.find((n) => n.id === wire.from)!;
  const to = nodes.find((n) => n.id === wire.to)!;
  return (
    <>
      <header><h2>{from.name} calls {to.name}</h2></header>
      <Group title="Connection">
        <NumberBox label="Network time" unit="ms" help="One way. The answer takes the same time back" value={wire.latency_ms} min={0} max={86_400_000} onChange={(v) => update(id, { latency_ms: v! }, `${id}.lat`)} />
        {((from.kind !== "load_balancer" && from.kind !== "dns") || from.config.policy === "weighted") && !(only && from.kind !== "service") && (
          <NumberBox label={["client", "load_balancer", "dns"].includes(from.kind) ? "Share of traffic" : "Used by"} unit="%" percent help={["client", "load_balancer", "dns"].includes(from.kind) ? "Compared with this source's other connections" : "Share of requests that need this call"} value={wire.probability} min={0} max={1} onChange={(v) => update(id, { probability: v! }, `${id}.p`)} />
        )}
        <NumberBox label="Calls at once" whole help="More fail right away, so one slow part cannot take every slot. 0 means no limit" value={wire.limit} min={0} max={1_000_000} onChange={(v) => update(id, { limit: v! }, `${id}.limit`)} />
        {["service", "queue", "function", "stream"].includes(from.kind) && <Switch label={`${from.name} can answer without it`} help="When the call fails, it carries on instead of failing too" on={wire.optional} onChange={(optional) => update(id, { optional })} />}
      </Group>
      <Faults id={id} can={[["Cut it", { effect: "cut" }], ["Slow it down", { effect: "delay", ms: 100 }]]} />
      <button type="button" className="link danger" onClick={() => remove([id])}>Delete connection</button>
    </>
  );
}

function BoxPanel({ box }: { box: Box }) {
  const update = useStore((s) => s.updateBox);
  const remove = useStore((s) => s.remove);
  const currency = useStore((s) => s.saved.currency);
  const design = useStore((s) => s.saved.design);
  const pods = design.nodes.filter((n) => clusterOf(design, n)?.id === box.id);
  const look = boxLook(box.kind);
  const nameId = useId();
  const c = box.config;
  const field = (key: keyof Box["config"], label: string, rest: Omit<Field, "key" | "label">) => (
    <NumberBox label={label} {...rest} value={c[key]} onChange={(v) => update(box.id, { config: { ...c, [key]: v! } }, `${box.id}.${key}`)} />
  );
  const asked = pods.reduce((s, p) => s + (p.config.instances as number) * (p.config.cpu as number), 0);
  const most = pods.reduce((s, p) => s + Math.max(p.config.instances as number, p.config.max_instances as number) * (p.config.cpu as number), 0);
  return (
    <>
      <header>
        <label htmlFor={nameId} className="sr">Name</label>
        <input id={nameId} className="name" maxLength={80} value={box.name} onChange={(e) => update(box.id, { name: e.target.value }, `${box.id}.name`)} onBlur={() => !box.name.trim() && update(box.id, { name: look.title })} />
        <p>{look.what}. Drag parts in or out, and drag its edges to resize it.</p>
        <About look={look} />
      </header>
      {box.kind === "cluster" && (
        <>
          <Group title="Machines">
            {field("machines", "Machines", { min: 1, max: 10_000, whole: true })}
            {field("cpu", "Cores on each", { min: 0.001, max: 10_000, help: "What is left for pods" })}
            <p className="hint">{pods.length ? `Its services ask for ${+asked.toFixed(2)} of ${+(c.machines * c.cpu).toFixed(2)} cores${most > asked ? `, and up to ${+most.toFixed(2)} when they scale` : ""}.` : "Put services inside to run them on these machines."}</p>
            <Switch label="Add machines when pods have no room" help="It looks every 10 seconds" on={c.max_machines > c.machines} onChange={(on) => update(box.id, { config: { ...c, max_machines: on ? c.machines * 3 : 0 } })} />
            {c.max_machines > c.machines && field("max_machines", "At most", { min: c.machines + 1, max: 10_000, whole: true })}
            {c.max_machines > c.machines && field("machine_start_s", "Adding one takes", { min: 0, max: 86_400, unit: "s", help: "A guess. Look at how long yours take" })}
          </Group>
          <Group title="If a machine dies">
            {field("notice_s", "Noticed after", { min: 0, max: 86_400, unit: "s", help: "Until then, requests still go to its pods" })}
            {field("replace_s", "Pods replaced after another", { min: 0, max: 86_400, unit: "s", help: "Kubernetes waits 300 s unless told otherwise" })}
          </Group>
        </>
      )}
      <Faults id={box.id} can={[...(box.kind === "cluster" ? [["Lose a machine", { effect: "machines", count: 1 }] as [string, NewFault]] : []), ["Take it all down", { effect: "crash" }], ["Slow it all down", { effect: "slow", factor: 5 }]]} />
      {box.kind === "cluster" && (
        <Group title="Price">
          <NumberBox label="Each machine, per month" unit={currency} value={box.cost} min={0} max={1e9} onChange={(v) => update(box.id, { cost: v! }, `${box.id}.cost`)} />
        </Group>
      )}
      <button type="button" className="link danger" onClick={() => remove([box.id])}>Delete the box, keep what is in it</button>
    </>
  );
}

function DesignPanel() {
  const saved = useStore((s) => s.saved);
  const edit = useStore((s) => s.edit);
  const about = useId();
  const run = (k: keyof typeof saved.run, v: number) => edit((s) => ({ ...s, run: { ...s.run, [k]: v } }), `run.${k}`);
  return (
    <>
      <header>
        <label htmlFor={about} className="sr">Description</label>
        <textarea id={about} rows={3} maxLength={400} placeholder="What is this system for?" value={saved.about} onChange={(e) => edit((s) => ({ ...s, about: e.target.value }), "about")} />
      </header>
      <Group title="What has to hold">
        <NumberBox label="Requests that succeed" unit="%" percent empty="no target" value={saved.targets.success} min={0} max={1} onChange={(v) => edit((s) => ({ ...s, targets: { ...s.targets, success: v } }), "t.s")} />
        <NumberBox label="99% answered within" unit="ms" empty="no target" value={saved.targets.p99_ms} min={0} max={86_400_000} onChange={(v) => edit((s) => ({ ...s, targets: { ...s.targets, p99_ms: v } }), "t.p")} />
      </Group>
      <Group title="Each run">
        <NumberBox label="Simulated time" unit="s" value={saved.run.duration_s} min={saved.run.warmup_s + 0.1} max={86_400} onChange={(v) => run("duration_s", v!)} />
        <NumberBox label="Warm-up" unit="s" help="Left out of the totals" value={saved.run.warmup_s} min={0} max={Math.max(0, saved.run.duration_s - 0.1)} onChange={(v) => run("warmup_s", v!)} />
        <NumberBox label="Repeats" whole help="Each repeat gets different luck. More repeats give tighter ranges" value={saved.runs} min={1} max={30} onChange={(v) => edit((s) => ({ ...s, runs: v! }), "runs")} />
        <NumberBox label="Seed" whole help="The same seed always gives the same result" value={saved.run.seed} min={0} max={1_000_000_000} onChange={(v) => run("seed", v!)} />
      </Group>
      <p className="hint">Select a part or a connection to change it.</p>
    </>
  );
}

export function Inspector() {
  const selection = useStore((s) => s.selection);
  const design = useStore((s) => s.saved.design);
  const remove = useStore((s) => s.remove);
  const part = selection.length === 1 ? design.nodes.find((n) => n.id === selection[0]) : undefined;
  const box = selection.length === 1 ? design.groups.find((g) => g.id === selection[0]) : undefined;
  const wire = selection.length === 1 ? design.edges.find((e) => e.id === selection[0]) : undefined;
  return (
    <aside className="inspector" aria-label="Settings">
      {box ? <BoxPanel key={box.id} box={box} />
        : part ? <PartPanel key={part.id} part={part} />
        : wire ? <WirePanel key={wire.id} id={wire.id} />
        : selection.length > 1 ? <><header><h2>{selection.length} selected</h2></header><button type="button" className="link danger" onClick={() => remove(selection)}>Delete all of them</button></>
        : <DesignPanel />}
    </aside>
  );
}
