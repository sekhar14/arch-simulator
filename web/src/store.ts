import { create } from "zustand";
import ticketSite from "../../examples/ticket-site.json";
import ticketQueue from "../../examples/ticket-site-queue.json";
import retryStorm from "../../examples/retry-storm.json";
import cacheAside from "../../examples/cache-aside.json";
import checkout from "../../examples/checkout.json";
import autoscaling from "../../examples/autoscaling-race.json";
import productPage from "../../examples/product-page.json";
import coldCache from "../../examples/cold-cache.json";
import lostPrimary from "../../examples/lost-primary.json";
import onlineShop from "../../examples/online-shop.json";
import regionFailover from "../../examples/region-failover.json";
import machineFailure from "../../examples/machine-failure.json";
import badRelease from "../../examples/bad-release.json";
import viralPost from "../../examples/viral-post.json";
import { helpers, runner } from "./engine";
import { costOf } from "./costs";
import { parseSaved } from "./files";
import { boxLook, lookOf, LOOKS } from "./library";
import { CLUSTER, freeId, KINDS, regroup, whyNot, type Box, type BoxKind, type Design, type Part, type Saved, type Wire } from "./model";
import { focus, verdict, type Issue, type Study, type Verdict } from "./results";
import { findFixes, findLimit, findPath, runDrill, type Ask, type Fix, type Limit, type Path } from "./tests";

export const EXAMPLES: Saved[] = [onlineShop, ticketSite, ticketQueue, retryStorm, cacheAside, checkout, autoscaling, productPage, coldCache, lostPrimary, regionFailover, machineFailure, badRelease, viralPost].map(parseSaved);
export const BLANK: Saved = parseSaved({ name: "Untitled design", design: { nodes: [], edges: [], faults: [], groups: [] } });

/** Everything that changes the numbers. Moving or renaming a part does not. */
export function fingerprint(s: Saved): string {
  return JSON.stringify([s.design.nodes.map((n) => [n.id, n.kind, n.config, n.group]), s.design.groups.map((g) => [g.id, g.kind, g.group, g.config]), s.design.edges, s.design.faults, s.run, s.runs]);
}

export interface Result { study: Study; saved: Saved; print: string }

type Drills = NonNullable<Awaited<ReturnType<typeof runDrill>>>;
type Fixes = { base: Study; fixes: Fix[]; tried: number };
export type TestName = "limit" | "drill" | "fixes" | "path";
/** Each remembers the design it was about. */
export interface Tests {
  limit?: { value: Limit; saved: Saved; print: string };
  drill?: { value: Drills; saved: Saved; print: string };
  fixes?: { value: Fixes; saved: Saved; print: string };
  path?: { value: Path; saved: Saved; print: string };
}
/** The goal matters here too, unlike in a plain run. */
export const testPrint = (s: Saved) => fingerprint(s) + JSON.stringify(s.targets);

/** A design kept for comparison, with what its last run showed. */
export interface Version {
  id: string;
  name: string;
  saved: Saved;
  study: Pick<Study, "success_rate" | "goodput_rps" | "p50_ms" | "p99_ms" | "sources">;
  verdict: Pick<Verdict, "state" | "title">;
  month: number | null;
}

interface State {
  saved: Saved;
  past: Saved[];
  future: Saved[];
  lastEdit: string | null;
  selection: string[];
  result: Result | null;
  /** The run before this one, for comparison. */
  before: Result | null;
  running: boolean;
  issues: Issue[];
  /** Position in the run, in windows. */
  at: number;
  playing: boolean;
  notice: string | null;
  tests: Tests;
  testing: { name: TestName; done: number; total: number } | null;
  versions: Version[];

  /** Edits that share a tag, such as typing in one box, undo as one. */
  edit(change: (s: Saved) => Saved, tag?: string): void;
  design(change: (d: Design) => Design, tag?: string): void;
  undo(): void;
  redo(): void;
  open(s: Saved): void;
  select(ids: string[]): void;
  /** Adds a part by its name in the library. */
  add(look: string, x?: number, y?: number): void;
  /** Draws a box: around what is selected, or at a place. */
  addBox(kind: BoxKind, x?: number, y?: number): void;
  updateBox(id: string, change: Partial<Box>, tag?: string): void;
  /** After dragging and resizing: new places, and so perhaps new boxes. */
  place(at: Map<string, { x: number; y: number; w?: number; h?: number }>): void;
  connect(from: string, to: string): void;
  remove(ids: string[]): void;
  updatePart(id: string, change: Partial<Part>, tag?: string): void;
  updateWire(id: string, change: Partial<Wire>, tag?: string): void;
  run(): Promise<void>;
  cancel(): void;
  test(name: TestName): Promise<void>;
  stopTest(): void;
  keep(): void;
  setVersions(change: (v: Version[]) => Version[]): void;
  seek(at: number): void;
  play(on: boolean): void;
  say(text: string | null): void;
}

/** Which design a state belongs to. Editing keeps it, opening another begins a
 *  new one, and undo finds the old one again. So "save" never puts one design
 *  into the file of another. */
const belongs = new WeakMap<Saved, number>();
let opened = 0;
const carry = (from: Saved, to: Saved) => { if (!belongs.has(to)) belongs.set(to, documentOf(from)); };
const begin = (s: Saved): Saved => { const copy = { ...s }; belongs.set(copy, ++opened); return copy; };
export const documentOf = (s: Saved): number => belongs.get(s) ?? 0;

export const useStore = create<State>((set, get) => ({
  saved: EXAMPLES[1],
  past: [],
  future: [],
  lastEdit: null,
  selection: [],
  result: null,
  before: null,
  running: false,
  issues: [],
  at: 0,
  playing: false,
  notice: null,
  tests: {},
  testing: null,
  versions: [],

  edit(change, tag) {
    const { saved, past, lastEdit } = get();
    const next = change(saved);
    if (next === saved) return;
    const merge = tag != null && tag === lastEdit;
    carry(saved, next);
    set({ saved: next, past: merge ? past : [...past.slice(-99), saved], future: [], lastEdit: tag ?? null, issues: [] });
  },
  design(change, tag) {
    get().edit((s) => {
      const design = change(s.design);
      return design === s.design ? s : { ...s, design };
    }, tag);
  },
  undo() {
    const { past, future, saved } = get();
    if (past.length) set({ saved: past[past.length - 1], past: past.slice(0, -1), future: [saved, ...future], lastEdit: null, selection: [], issues: [] });
  },
  redo() {
    const { past, future, saved } = get();
    if (future.length) set({ saved: future[0], future: future.slice(1), past: [...past, saved], lastEdit: null, selection: [], issues: [] });
  },
  open(s) {
    get().cancel();
    get().stopTest();
    get().edit(() => begin(s));
    set({ tests: {}, selection: [], result: null, before: null, at: 0, playing: false });
  },
  select(ids) {
    const old = get().selection;
    if (ids.length !== old.length || ids.some((id) => !old.includes(id))) set({ selection: ids });
  },
  add(look, x, y) {
    const { nodes, groups } = get().saved.design;
    const entry = LOOKS.find((l) => l.id === look)!;
    const { kind, title } = entry;
    const info = KINDS[kind];
    const id = freeId([...nodes, ...groups].map((n) => n.id), look.replace("_", "-"));
    const same = nodes.filter((n) => lookOf(n) === entry).length;
    // Clicked rather than dropped: continue from the selected part.
    const from = x == null ? nodes.find((n) => n.id === get().selection[0]) : undefined;
    let px = x ?? (from ? from.x + 280 : nodes.length ? Math.max(...nodes.map((n) => n.x)) + 280 : 0);
    let py = y ?? from?.y ?? (nodes.length ? nodes[nodes.length - 1].y : 180);
    if (x == null) while (nodes.some((n) => Math.abs(n.x - px) < 200 && Math.abs(n.y - py) < 130)) py += 160;
    px = Math.round(px);
    const part: Part = { id, kind, name: same ? `${title} ${same + 1}` : title, x: px, y: Math.round(py), config: structuredClone({ ...info.defaults, ...info.fresh, ...entry.config }), cost: 0, ...(look !== kind && { look }) };
    get().design((d) => {
      const next = regroup({ ...d, nodes: [...d.nodes, part] });
      return from && !whyNot(next, from.id, id) ? { ...next, edges: [...next.edges, wire(next, from.id, id)] } : next;
    });
    set({ selection: [id] });
  },
  addBox(kind, x, y) {
    const d = get().saved.design;
    const id = freeId([...d.nodes, ...d.groups].map((n) => n.id), kind);
    const title = boxLook(kind).title;
    const same = d.groups.filter((g) => g.kind === kind).length;
    const picked = [...d.nodes.map((n) => ({ ...n, w: 190, h: 116 })), ...d.groups].filter((n) => get().selection.includes(n.id));
    let frame = { x: x ?? 0, y: y ?? 0, w: 560, h: 320 };
    if (x == null) {
      const all = picked.length ? picked : d.nodes.map((n) => ({ ...n, w: 190, h: 116 }));
      const [l, t] = [Math.min(...all.map((n) => n.x)), Math.min(...all.map((n) => n.y))];
      const [r, b] = [Math.max(...all.map((n) => n.x + n.w)), Math.max(...all.map((n) => n.y + n.h))];
      if (picked.length) frame = { x: l - 40, y: t - 70, w: r - l + 80, h: b - t + 110 };
      else if (all.length) frame = { ...frame, x: l, y: b + 90 };
    }
    const box: Box = { id, kind, name: same ? `${title} ${same + 1}` : title, x: Math.round(frame.x), y: Math.round(frame.y), w: Math.round(frame.w), h: Math.round(frame.h), config: { ...CLUSTER }, cost: 0 };
    get().design((d) => regroup({ ...d, groups: [...d.groups, box] }));
    set({ selection: [id] });
  },
  updateBox(id, change, tag) {
    get().design((d) => ({ ...d, groups: d.groups.map((g) => (g.id === id ? { ...g, ...change } : g)) }), tag);
  },
  place(at) {
    get().design((d) => {
      let moved = false;
      const put = <T extends { id: string; x: number; y: number }>(o: T): T => {
        const p = at.get(o.id);
        if (!p) return o;
        const next = Object.fromEntries(Object.entries(p).filter(([, v]) => v != null).map(([k, v]) => [k, Math.round(v!)]));
        if (Object.entries(next).every(([k, v]) => (o as unknown as Record<string, number>)[k] === v)) return o;
        moved = true;
        return { ...o, ...next };
      };
      const next = { ...d, nodes: d.nodes.map(put), groups: d.groups.map(put) };
      return moved ? regroup(next) : d;
    });
  },
  connect(from, to) {
    const why = whyNot(get().saved.design, from, to);
    if (why) return get().say(why);
    get().design((d) => ({ ...d, edges: [...d.edges, wire(d, from, to)] }));
  },
  remove(ids) {
    if (!ids.length) return;
    const gone = new Set(ids);
    get().design((d) => {
      const nodes = d.nodes.filter((n) => !gone.has(n.id));
      const edges = d.edges.filter((e) => !gone.has(e.id) && !gone.has(e.from) && !gone.has(e.to));
      const groups = d.groups.filter((g) => !gone.has(g.id));
      const left = new Set([...nodes, ...edges, ...groups].map((x) => x.id));
      return regroup({ nodes, edges, groups, faults: d.faults.filter((x) => left.has(x.node)) });
    });
    set({ selection: [] });
  },
  updatePart(id, change, tag) {
    get().design((d) => ({ ...d, nodes: d.nodes.map((n) => (n.id === id ? { ...n, ...change } : n)) }), tag);
  },
  updateWire(id, change, tag) {
    get().design((d) => ({ ...d, edges: d.edges.map((e) => (e.id === id ? { ...e, ...change } : e)) }), tag);
  },
  async run() {
    const { saved, result } = get();
    set({ running: true, issues: [], playing: false });
    runner.stop();
    const answer = await runner.ask(saved, true);
    if (!answer) return;
    if ("issues" in answer) return set({ running: false, issues: answer.issues });
    const print = fingerprint(saved);
    const calm = typeof matchMedia !== "undefined" && matchMedia("(prefers-reduced-motion: reduce)").matches;
    set({
      running: false,
      result: { study: answer.study, saved, print },
      before: result && result.print !== print ? result : get().before,
      at: calm ? worst(answer.study) : 0,
      playing: !calm,
    });
  },
  cancel() {
    runner.stop();
    set({ running: false });
  },
  async test(name) {
    const { saved } = get();
    helpers.stop();
    let issues: Issue[] = [];
    const ask: Ask = async (s) => {
      const a = await helpers.ask(s);
      if (a && "issues" in a) { issues = a.issues; return null; }
      return a && a.study;
    };
    const mine = { name, done: 0, total: 1 };
    set({ testing: mine, issues: [] });
    let current: State["testing"] = mine;
    const tell = (done: number, total: number) => { if (get().testing === current) set({ testing: (current = { name, done, total }) }); };
    const value = name === "limit" ? await findLimit(saved, ask, tell, helpers.size)
      : name === "drill" ? await runDrill(saved, ask, tell) : name === "path" ? await findPath(saved, ask, tell) : await findFixes(saved, ask, tell);
    if (get().testing !== current) return;
    if (issues.length) helpers.stop();
    set((s) => ({ testing: null, issues, tests: value ? { ...s.tests, [name]: { value, saved, print: testPrint(saved) } } : s.tests }));
  },
  stopTest() {
    set({ testing: null });
    helpers.stop();
  },
  keep() {
    const { result, versions } = get();
    if (!result) return;
    const { study, saved } = result;
    const v = verdict(saved, study);
    const version: Version = {
      id: freeId(versions.map((x) => x.id), "version"),
      name: `Version ${versions.length + 1}`,
      saved,
      study: { success_rate: study.success_rate, goodput_rps: study.goodput_rps, p50_ms: study.p50_ms, p99_ms: study.p99_ms, ...(study.sources && { sources: study.sources }) },
      verdict: { state: v.state, title: v.title },
      month: costOf(saved, study.first)?.month ?? null,
    };
    set({ versions: [...versions, version].slice(-20) });
  },
  setVersions(change) {
    set({ versions: change(get().versions) });
  },
  seek(at) {
    set({ at, playing: false });
  },
  play(on) {
    const n = get().result?.study.first.series.offered_rps.length ?? 0;
    set({ playing: on, at: on && get().at >= n - 1 ? 0 : get().at });
  },
  say(notice) {
    set({ notice });
  },
}));

function wire(d: Design, from: string, to: string): Wire {
  return { id: freeId(d.edges.map((e) => e.id), `${from}-${to}`), from, to, latency_ms: 1, probability: 1, optional: false, limit: 0 };
}

/** The window with the most failures, or else the slowest answers. */
export function worst(study: Study): number {
  const { failed_rps, p99_ms } = (focus(study.first) ?? study.first).series;
  const top = (v: (number | null)[]) => v.reduce<number>((best, x, i) => ((x ?? 0) > (v[best] ?? 0) ? i : best), 0);
  return failed_rps.some((x) => x > 0) ? top(failed_rps) : top(p99_ms);
}

// While developing: a new copy of this file would start with an empty store
// and stop saving, so load the page again instead. That restores the design.
if (import.meta.hot) import.meta.hot.accept(() => location.reload());
