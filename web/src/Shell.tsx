/** The window of the desktop app: menus of the system, a toolbar, panels that
 *  can be resized or closed, and a status bar. The browser version is in App.tsx. */
import { useReactFlow, useViewport } from "@xyflow/react";
import { useEffect, useRef, useState, type CSSProperties, type PointerEvent, type ReactNode } from "react";
import { create } from "zustand";
import { copyReport, openFile, openReport, saveFile, saveReport, useFiles } from "./actions";
import { Board, Tray } from "./Board";
import { onMenu, setExamples, setMenu, showContext } from "./desktop";
import { Inspector } from "./Inspector";
import { Messages } from "./Messages";
import { Results } from "./ResultsPanel";
import { BLANK, documentOf, EXAMPLES, fingerprint, useStore } from "./store";
import { Caption } from "./Story";

const KEEP = "arch-simulator.window";
type Panels = { parts: boolean; settings: boolean; results: boolean; left: number; right: number; bottom: number };
const LIMITS = { left: [150, 380], right: [230, 480], bottom: [150, 640] } as const;
function kept(): Panels {
  const p: Panels = { parts: true, settings: true, results: true, left: 196, right: 280, bottom: 300 };
  try {
    const old = JSON.parse(localStorage.getItem(KEEP) ?? "{}") as Record<string, unknown>;
    for (const k of ["parts", "settings", "results"] as const) if (typeof old[k] === "boolean") p[k] = old[k];
    for (const k of ["left", "right", "bottom"] as const) if (typeof old[k] === "number") p[k] = Math.min(LIMITS[k][1], Math.max(LIMITS[k][0], old[k]));
  } catch { /* The usual sizes will do. */ }
  return p;
}
const usePanels = create<Panels>(kept);
usePanels.subscribe((p) => { try { localStorage.setItem(KEEP, JSON.stringify(p)); } catch { /* They last until the window closes. */ } });
const toggle = (k: "parts" | "settings" | "results") => usePanels.setState((p) => ({ [k]: !p[k] }));

const FIT = { padding: "44px", maxZoom: 1.1, duration: 150 } as const;
const inText = (e: Element | null) => !!e?.matches("input:not([type=checkbox]), textarea, select");

/** Every command of the menu bar. The shortcuts lead here as well. */
function useCommands() {
  const flow = useReactFlow();
  const last = useRef({ id: "", from: "", at: 0 });
  return (id: string, from: "menu" | "key" | "button") => {
    // One key press can arrive both from the menu bar and from the page.
    const at = performance.now();
    const again = last.current.id === id && last.current.from !== from && at - last.current.at < 150;
    last.current = { id, from, at };
    if (again) return;
    const s = useStore.getState();
    const text = from !== "button" && inText(document.activeElement);
    switch (id) {
      case "new": return s.open(BLANK);
      case "open": return void openFile();
      case "save": return void saveFile();
      case "save-as": return void saveFile(true);
      case "report-open": return openReport();
      case "report-save": return saveReport();
      case "report-copy": return void copyReport();
      case "undo": return text ? void document.execCommand("undo") : s.undo();
      case "redo": return text ? void document.execCommand("redo") : s.redo();
      case "delete": return s.remove(s.selection);
      case "select-all": return text ? void document.execCommand("selectAll") : s.select([...s.saved.design.nodes, ...s.saved.design.groups].map((n) => n.id));
      case "run": return void s.run();
      case "stop": return s.cancel();
      case "fit": return void flow.fitView(FIT);
      case "zoom-in": return void flow.zoomIn({ duration: 120 });
      case "zoom-out": return void flow.zoomOut({ duration: 120 });
      case "parts": case "settings": case "results": return toggle(id);
      case "find":
        usePanels.setState({ parts: true });
        return void setTimeout(() => document.querySelector<HTMLInputElement>(".tray-find")?.select(), 0);
    }
    const x = id.startsWith("example-") && EXAMPLES[Number(id.slice(8))];
    if (x) s.open(x);
  };
}
type Do = ReturnType<typeof useCommands>;

function keyed(e: KeyboardEvent): string | null {
  if (e.key === "F5") return "nothing"; // Never load the page again.
  if (!(e.ctrlKey || e.metaKey) || e.altKey) return null;
  const typing = inText(e.target as Element);
  switch (e.key.toLowerCase()) {
    case "n": return "new";
    case "o": return "open";
    case "s": return e.shiftKey ? "save-as" : "save";
    case "enter": return "run";
    case "f": return "find";
    case "z": return typing ? null : e.shiftKey ? "redo" : "undo";
    case "y": return typing ? null : "redo";
    case "a": return typing ? null : "select-all";
    case "0": return "fit";
    case "=": case "+": return "zoom-in";
    case "-": return "zoom-out";
    case "r": case "p": case "g": case "j": case "u": return "nothing";
  }
  return null;
}

/** Joins the menus and keys to the commands, and takes the browser out. */
function useWindow(act: Do) {
  const now = useRef(act);
  now.current = act;
  useEffect(() => {
    const off = onMenu((id) => now.current(id, "menu"));
    void setExamples(EXAMPLES.map((x) => x.name));
    const down = (e: KeyboardEvent) => {
      const id = keyed(e);
      if (!id) return;
      e.preventDefault();
      now.current(id, "key");
    };
    const context = (e: MouseEvent) => {
      const at = e.target as Element;
      if (inText(at)) return; // Cut, copy and paste.
      e.preventDefault();
      const item = at.closest(".react-flow__node, .react-flow__edge")?.getAttribute("data-id");
      const s = useStore.getState();
      if (item && !s.selection.includes(item)) s.select([item]);
      if (item || at.closest(".board")) void showContext(!!item);
    };
    const wheel = (e: WheelEvent) => { if (e.ctrlKey && !(e.target as Element).closest(".board")) e.preventDefault(); };
    addEventListener("keydown", down);
    addEventListener("contextmenu", context);
    addEventListener("wheel", wheel, { passive: false });
    return () => {
      void off.then((f) => f());
      removeEventListener("keydown", down);
      removeEventListener("contextmenu", context);
      removeEventListener("wheel", wheel);
    };
  }, []);
}

/** The title bar and the menu bar follow the design. */
function useMenuState() {
  const saved = useStore((s) => s.saved);
  const undo = useStore((s) => s.past.length > 0);
  const redo = useStore((s) => s.future.length > 0);
  const selected = useStore((s) => s.selection.length > 0);
  const running = useStore((s) => s.running);
  const result = useStore((s) => s.result);
  const { parts, settings, results } = usePanels();
  const report = !!result && result.print === fingerprint(saved);
  const file = useFiles((f) => f.all[documentOf(saved)]);
  const title = `${file && file.as !== saved ? "*" : ""}${file?.name ?? (saved.name || "Untitled")} - Arch Simulator`;
  useEffect(() => { void setMenu({ title, undo, redo, selected, running, report, parts, settings, results }); }, [title, undo, redo, selected, running, report, parts, settings, results]);
}

const ICONS = {
  open: "M3 18V6h6l2 2h8v3M3 18l3-7h16l-3 7z",
  save: "M4 4h13l3 3v13H4zM8 4v5h7V4M7 20v-7h10v7",
  undo: "M9 5 4 10l5 5M4 10h10a5 5 0 0 1 0 10h-3",
  redo: "m15 5 5 5-5 5M20 10H10a5 5 0 0 0 0 10h3",
  minus: "M6 12h12",
  plus: "M6 12h12M12 6v12",
  fit: "M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5",
  parts: "M3 5h18v14H3zM9 5v14",
  settings: "M3 5h18v14H3zM15 5v14",
  results: "M3 5h18v14H3zM3 14h18",
};
function Tool({ icon, label, onClick, disabled, on }: { icon: keyof typeof ICONS; label: string; onClick(): void; disabled?: boolean; on?: boolean }) {
  return (
    <button type="button" className="tool" title={label} aria-label={label} aria-pressed={on} disabled={disabled} onClick={onClick}>
      <svg viewBox="0 0 24 24" aria-hidden="true"><path d={ICONS[icon]} /></svg>
    </button>
  );
}

function Toolbar({ act }: { act: Do }) {
  const name = useStore((s) => s.saved.name);
  const running = useStore((s) => s.running);
  const undo = useStore((s) => s.past.length > 0);
  const redo = useStore((s) => s.future.length > 0);
  const { parts, settings, results } = usePanels();
  const { zoom } = useViewport();
  const click = (id: string) => () => act(id, "button");
  return (
    <header className="toolbar">
      <button type="button" className={`run${running ? " is-running" : ""}`} title="Ctrl+Enter" onClick={click(running ? "stop" : "run")}>{running ? "Stop" : "Run"}</button>
      <span className="split" />
      <Tool icon="open" label="Open (Ctrl+O)" onClick={click("open")} />
      <Tool icon="save" label="Save (Ctrl+S)" onClick={click("save")} />
      <span className="split" />
      <Tool icon="undo" label="Undo (Ctrl+Z)" disabled={!undo} onClick={click("undo")} />
      <Tool icon="redo" label="Redo (Ctrl+Y)" disabled={!redo} onClick={click("redo")} />
      <input className="title" aria-label="Design name" title="Name of this design" maxLength={80} value={name} onChange={(e) => useStore.getState().edit((s) => ({ ...s, name: e.target.value }), "name")} />
      <Tool icon="minus" label="Zoom out (Ctrl+-)" onClick={click("zoom-out")} />
      <span className="zoom">{Math.round(zoom * 100)}%</span>
      <Tool icon="plus" label="Zoom in (Ctrl++)" onClick={click("zoom-in")} />
      <Tool icon="fit" label="Show everything (Ctrl+0)" onClick={click("fit")} />
      <span className="split" />
      <Tool icon="parts" label="Parts panel" on={parts} onClick={click("parts")} />
      <Tool icon="results" label="Results panel" on={results} onClick={click("results")} />
      <Tool icon="settings" label="Settings panel" on={settings} onClick={click("settings")} />
    </header>
  );
}

/** The edge between two panels. Drag it, or use the arrow keys. */
function Edge({ of, label }: { of: "left" | "right" | "bottom"; label: string }) {
  const size = usePanels((p) => p[of]);
  const from = useRef<{ at: number; size: number } | null>(null);
  const [low, high] = LIMITS[of];
  const set = (v: number) => usePanels.setState({ [of]: Math.round(Math.min(high, Math.max(low, v))) });
  const at = (e: PointerEvent) => (of === "bottom" ? -e.clientY : of === "right" ? -e.clientX : e.clientX);
  return (
    <div className={`edge edge-${of}`} role="separator" tabIndex={0} aria-label={label} aria-orientation={of === "bottom" ? "horizontal" : "vertical"} aria-valuenow={size} aria-valuemin={low} aria-valuemax={high}
      onPointerDown={(e) => { e.preventDefault(); e.currentTarget.setPointerCapture(e.pointerId); from.current = { at: at(e), size }; }}
      onPointerMove={(e) => { if (from.current) set(from.current.size + at(e) - from.current.at); }}
      onPointerUp={() => { from.current = null; }} onPointerCancel={() => { from.current = null; }}
      onKeyDown={(e) => {
        const step = { ArrowLeft: of === "left" ? -16 : 16, ArrowRight: of === "left" ? 16 : -16, ArrowUp: 16, ArrowDown: -16 }[e.key];
        if (step && (of === "bottom") === (e.key === "ArrowUp" || e.key === "ArrowDown")) { e.preventDefault(); set(size + step); }
      }} />
  );
}

function StatusBar() {
  const saved = useStore((s) => s.saved);
  const { running, issues, notice, selection, result } = useStore();
  const [took, setTook] = useState<number | null>(null);
  const start = useRef(0);
  useEffect(() => {
    if (running) start.current = performance.now();
    else if (start.current) { setTook(performance.now() - start.current); start.current = 0; }
  }, [running]);
  const say: ReactNode = notice ?? (running ? "Running the simulation"
    : issues.length ? `This cannot run yet: ${issues.length === 1 ? "1 problem" : `${issues.length} problems`}`
    : !result ? "Press Run to send traffic through the design and see where it breaks"
    : result.print !== fingerprint(saved) ? "The design changed since the last run"
    : took != null ? `Finished in ${(took / 1000).toFixed(1)} s` : "Ready");
  const { nodes, edges } = saved.design;
  return (
    <footer className="status">
      <span role="status">{say}</span>
      {selection.length > 0 && <span>{selection.length} selected</span>}
      <span>{nodes.length} {nodes.length === 1 ? "part" : "parts"}, {edges.length} {edges.length === 1 ? "connection" : "connections"}</span>
    </footer>
  );
}

export function Shell() {
  const act = useCommands();
  useWindow(act);
  useMenuState();
  const { parts, settings, results, left, right, bottom } = usePanels();
  const result = useStore((s) => !!s.result);
  return (
    <div className="app" style={{ "--left": `${left}px`, "--right": `${right}px`, "--bottom": `${bottom}px` } as CSSProperties}>
      <Toolbar act={act} />
      <main>
        {parts && <><Tray /><Edge of="left" label="Width of the parts panel" /></>}
        <div className="stage"><div className="canvas"><Board /><Messages /></div><Caption /></div>
        {settings && <><Edge of="right" label="Width of the settings panel" /><Inspector /></>}
      </main>
      <div className="dock" hidden={!result || !results}><Edge of="bottom" label="Height of the results panel" /><Results /></div>
      <StatusBar />
    </div>
  );
}
