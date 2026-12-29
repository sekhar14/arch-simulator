import { ReactFlowProvider } from "@xyflow/react";
import { useEffect, useRef, useState } from "react";
import { Board, Tray } from "./Board";
import { copyReport, openReport, saveFile, saveReport, share, take } from "./actions";
import { Messages } from "./Messages";
import { Shell } from "./Shell";
import { Caption } from "./Story";
import { desktop } from "./desktop";
import { fromLink, parseSaved } from "./files";
import { Safety } from "./Safety";
import { Inspector } from "./Inspector";
import { Results } from "./ResultsPanel";
import { BLANK, EXAMPLES, useStore, type Version } from "./store";

const KEEP = "arch-simulator.design";
const VERSIONS = "arch-simulator.versions";

function readVersions(): Version[] {
  const all = JSON.parse(localStorage.getItem(VERSIONS) ?? "[]") as Version[];
  return all.map((v) => ({ ...v, saved: parseSaved(v.saved) }));
}

/** Restores the last design, or the one in the link, and keeps saving it. */
function useStorage() {
  useEffect(() => {
    const s = useStore.getState();
    try {
      const kept = localStorage.getItem(KEEP);
      if (kept) useStore.setState({ saved: parseSaved(JSON.parse(kept)) });
    } catch { /* A damaged or blocked copy is not worth stopping for. */ }
    try { useStore.setState({ versions: readVersions() }); } catch { /* Same here. */ }
    const openLink = () => {
      if (!location.hash.startsWith("#d=")) return;
      fromLink(location.hash)
        .then((d) => { if (d) { s.open(d); s.say(`Opened "${d.name}" from the link. Undo brings back your own design.`); } })
        .catch(() => s.say("This link is damaged, so the design could not be opened."))
        .finally(() => history.replaceState(null, "", location.pathname + location.search));
    };
    openLink();
    addEventListener("hashchange", openLink);
    let timer = 0;
    const off = useStore.subscribe((now, was) => {
      if (now.versions !== was.versions) try { localStorage.setItem(VERSIONS, JSON.stringify(now.versions)); } catch { s.say("This browser has no room left for more versions."); }
      if (now.saved === was.saved) return;
      clearTimeout(timer);
      timer = window.setTimeout(() => { try { localStorage.setItem(KEEP, JSON.stringify(useStore.getState().saved)); } catch { /* Private mode or full. */ } }, 300);
    });
    return () => { off(); clearTimeout(timer); removeEventListener("hashchange", openLink); };
  }, []);
}

function useKeys() {
  useEffect(() => {
    if (desktop) return; // The window has its own, in Shell.tsx.
    const down = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey)) return;
      const s = useStore.getState();
      const typing = e.target instanceof HTMLElement && e.target.matches("input, textarea, select");
      const key = e.key.toLowerCase();
      if (key === "enter") void s.run();
      else if (key === "s") void saveFile();
      else if (key === "z" && !typing) (e.shiftKey ? s.redo : s.undo)();
      else if (key === "y" && !typing) s.redo();
      else return;
      e.preventDefault();
    };
    addEventListener("keydown", down);
    return () => removeEventListener("keydown", down);
  }, []);
}

function FileMenu() {
  const menu = useRef<HTMLDetailsElement>(null);
  const file = useRef<HTMLInputElement>(null);
  const { open, say } = useStore.getState();
  useEffect(() => {
    const away = (e: Event) => { if (menu.current?.open && (e instanceof KeyboardEvent ? e.key === "Escape" : !menu.current.contains(e.target as Element))) menu.current.open = false; };
    addEventListener("pointerdown", away);
    addEventListener("keydown", away);
    return () => { removeEventListener("pointerdown", away); removeEventListener("keydown", away); };
  }, []);
  const act = (f: () => void) => () => { menu.current!.open = false; f(); };
  return (
    <details className="menu" ref={menu}>
      <summary>Designs</summary>
      <div>
        <button type="button" onClick={act(() => open(BLANK))}>New design</button>
        <button type="button" onClick={act(() => file.current!.click())}>Open a file</button>
        <button type="button" onClick={act(() => void saveFile())}>Save as a file</button>
        <button type="button" onClick={act(() => void share())}>Copy a link to it</button>
        <h3>Report</h3>
        <button type="button" onClick={act(openReport)}>Open the report<small>Drawing, story and figures on one page, to read or print</small></button>
        <button type="button" onClick={act(saveReport)}>Save the report as a page<small>One file that anyone can open</small></button>
        <button type="button" onClick={act(() => void copyReport())}>Copy the report as text<small>Markdown, for a pull request or a wiki</small></button>
        <h3>Examples</h3>
        {EXAMPLES.map((x) => <button key={x.name} type="button" onClick={act(() => open(x))}><strong>{x.name}</strong><small>{x.about}</small></button>)}
      </div>
      <input ref={file} type="file" accept=".json,application/json" hidden onChange={async (e) => {
        const f = e.target.files?.[0];
        e.target.value = "";
        if (!f) return;
        if (f.size > 5_000_000) say("This file is too large to be a design.");
        else take(await f.text());
      }} />
    </details>
  );
}

function TopBar() {
  const name = useStore((s) => s.saved.name);
  const running = useStore((s) => s.running);
  const canUndo = useStore((s) => s.past.length > 0);
  const canRedo = useStore((s) => s.future.length > 0);
  const { edit, run, cancel, undo, redo } = useStore.getState();
  return (
    <header className="top">
      <h1>Arch Simulator</h1>
      <FileMenu />
      <input className="title" aria-label="Design name" maxLength={80} value={name} onChange={(e) => edit((s) => ({ ...s, name: e.target.value }), "name")} />
      <span className="gap" />
      <button type="button" className="quiet" disabled={!canUndo} onClick={undo}>Undo</button>
      <button type="button" className="quiet" disabled={!canRedo} onClick={redo}>Redo</button>
      <button type="button" className={`run${running ? " is-running" : ""}`} title="Ctrl+Enter" onClick={() => (running ? cancel() : void run())}>{running ? "Stop" : "Run"}</button>
    </header>
  );
}

export function App() {
  return <Safety><Desk /></Safety>;
}

function Desk() {
  useStorage();
  useKeys();
  const [, ready] = useState(false);
  useEffect(() => { void document.fonts.ready.then(() => ready(true)); }, []);
  if (desktop) return <ReactFlowProvider><Shell /></ReactFlowProvider>;
  return (
    <ReactFlowProvider>
      <div className="app">
        <TopBar />
        <main>
          <Tray />
          <div className="stage"><div className="canvas"><Board /><Messages /></div><Caption /></div>
          <Inspector />
        </main>
        <Results />
      </div>
    </ReactFlowProvider>
  );
}
