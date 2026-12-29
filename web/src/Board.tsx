import { Background, BackgroundVariant, Controls, NodeChangeset, ReactFlow, useReactFlow, type EdgeChange, type NodeChange } from "@xyflow/react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { BoxNode, type BoxNodeType } from "./BoxNode";
import { BOXES, boxLook, lookOf, LOOKS, SECTIONS, type Look } from "./library";
import { inside, whyNot } from "./model";
import { PartNode, type PartNodeType } from "./PartNode";
import { sketch, W, H } from "./sketch";
import { EXAMPLES, useStore } from "./store";
import { WireEdge, type WireEdgeType } from "./WireEdge";

type BoardNode = PartNodeType | BoxNodeType;
const nodeTypes = { part: PartNode, box: BoxNode };
const edgeTypes = { wire: WireEdge };
const MIME = "application/x-arch-part";

function Entry({ id, kind, title, what, icon, onAdd }: { id: string; kind?: Look["kind"]; title: string; what: string; icon: string; onAdd(): void }) {
  const art = kind && sketch(kind, id, 1);
  return (
    <button type="button" draggable title={`${what}. Click to add, or drag onto the board.`} onClick={onAdd}
      onDragStart={(e) => { e.dataTransfer.setData(MIME, id); e.dataTransfer.effectAllowed = "copy"; }}>
      <svg viewBox={`-6 -8 ${W + 10} ${H + 14}`} aria-hidden="true">
        {art ? <><path d={art.body} className="paper" /><path d={art.ink} className="ink" /></> : <rect x="4" y="8" width={W - 14} height={H - 16} rx="6" className="tray-frame" />}
        <path d={icon} className="icon" transform={`translate(${kind === "client" ? 66 : 62} ${kind === "client" ? 36 : 30}) scale(2.4)`} />
      </svg>
      <span>{title}</span>
    </button>
  );
}

export function Tray() {
  const { add, addBox } = useStore.getState();
  const [text, setText] = useState("");
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  const hit = (l: { title: string; what: string; also?: string }) => words.every((w) => `${l.title} ${l.what} ${l.also ?? ""}`.toLowerCase().includes(w));
  const found = LOOKS.filter(hit);
  const boxes = BOXES.filter(hit);
  return (
    <nav className="tray" aria-label="Parts">
      <input type="search" className="tray-find" placeholder="Find a part" aria-label="Find a part" value={text} onChange={(e) => setText(e.target.value)} />
      {SECTIONS.map((s) => {
        const here = found.filter((l) => l.section === s);
        return here.length > 0 && <section key={s}><h2>{s}</h2><div>{here.map((l) => <Entry key={l.id} {...l} onAdd={() => add(l.id)} />)}</div></section>;
      })}
      {boxes.length > 0 && <section><h2>Boxes around parts</h2><div>{boxes.map((b) => <Entry key={b.kind} id={b.kind} title={b.title} what={`${b.what}. Select parts first to draw it around them`} icon={b.icon} onAdd={() => addBox(b.kind)} />)}</div></section>}
      {found.length + boxes.length === 0 && <p>Nothing by that name. A plain Service or External API can stand in for most things.</p>}
    </nav>
  );
}

export function Board() {
  const design = useStore((s) => s.saved.design);
  const selection = useStore((s) => s.selection);
  const opened = useStore((s) => [...s.saved.design.nodes, ...s.saved.design.groups].map((n) => n.id).join());
  // The results take half the height when they first appear.
  const shown = useStore((s) => !!s.result);
  const { screenToFlowPosition, fitView, getNodes } = useReactFlow<BoardNode, WireEdgeType>();
  const [nodes, setNodes] = useState<BoardNode[]>([]);

  // The store owns the design; the canvas keeps its own copy for smooth drags.
  useEffect(() => {
    setNodes((old) => {
      const known = new Map(old.map((n) => [n.id, n]));
      const frames = [...design.groups].sort((a, b) => b.w * b.h - a.w * a.h).map((box, i) => ({
        ...known.get(box.id), id: box.id, type: "box" as const, position: { x: box.x, y: box.y }, data: { box }, selected: selection.includes(box.id),
        width: box.w, height: box.h, zIndex: -1000 + i, dragHandle: ".frame-title", connectable: false, style: { pointerEvents: "none" as const },
        ariaLabel: `${boxLook(box.kind).title}: ${box.name}`,
      })) as BoxNodeType[];
      return [...frames, ...design.nodes.map((part) => ({
        ...known.get(part.id), id: part.id, type: "part" as const, position: { x: part.x, y: part.y },
        data: { part }, selected: selection.includes(part.id), width: W, height: H, ariaLabel: `${lookOf(part).title}: ${part.name}`,
      })) as PartNodeType[]];
    });
  }, [design.nodes, design.groups, selection]);
  const edges = useMemo<WireEdgeType[]>(
    () => design.edges.map((wire) => ({ id: wire.id, type: "wire", source: wire.from, target: wire.to, data: { wire }, selected: selection.includes(wire.id) })),
    [design.edges, selection],
  );

  // Keep the whole design in view when parts come and go or the board resizes.
  const board = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let timer = 0;
    const fit = () => {
      clearTimeout(timer);
      timer = window.setTimeout(() => void fitView({ padding: "44px", maxZoom: 1.1, duration: 200 }), 60);
    };
    const watch = new ResizeObserver(fit);
    watch.observe(board.current!);
    return () => { clearTimeout(timer); watch.disconnect(); };
  }, [opened, shown, fitView]);

  const pick = useCallback((changes: Iterable<NodeChange<BoardNode> | EdgeChange<WireEdgeType>>) => {
    const next = new Set(useStore.getState().selection);
    let touched = false;
    for (const c of [...changes]) {
      if (c.type !== "select") continue;
      touched = true;
      if (c.selected) next.add(c.id); else next.delete(c.id);
    }
    if (touched) useStore.getState().select([...next]);
  }, []);
  /** The canvas has the last word on where things are after a drag. */
  const settle = useCallback(() => {
    useStore.getState().place(new Map(getNodes().map((n) => [n.id, { ...n.position, ...(n.type === "box" && { w: n.width, h: n.height }) }])));
  }, [getNodes]);

  return (
    <div className="board" ref={board} onDragOver={(e) => { if (e.dataTransfer.types.includes(MIME)) { e.preventDefault(); e.dataTransfer.dropEffect = "copy"; } }}
      onDrop={(e) => {
        const id = e.dataTransfer.getData(MIME);
        const box = BOXES.find((b) => b.kind === id);
        if (!box && !LOOKS.some((l) => l.id === id)) return;
        e.preventDefault();
        const p = screenToFlowPosition({ x: e.clientX, y: e.clientY });
        if (box) useStore.getState().addBox(box.kind, p.x - 40, p.y - 20);
        else useStore.getState().add(id, p.x - W / 2, p.y - H / 2);
      }}>
      <ReactFlow
        nodes={nodes} edges={edges} nodeTypes={nodeTypes} edgeTypes={edgeTypes}
        onNodesChange={(c) => {
          pick(c);
          // Selection and deletion belong to the store; the rest is canvas detail.
          const local = new NodeChangeset<BoardNode>(c.toArray().filter((x) => x.type !== "select" && x.type !== "remove"));
          if (local.isEmpty()) return;
          const resized = local.toArray().some((x) => x.type === "dimensions" && x.resizing === false);
          const resizing = local.toArray().some((x) => x.type === "dimensions");
          setNodes((old) => {
            const next = local.applyTo(old);
            if (resizing) return next;
            // What is inside a box moves with it.
            const shift = new Map<string, { x: number; y: number }>();
            const itself = new Set(local.toArray().flatMap((x) => (x.type === "position" ? [x.id] : [])));
            for (const n of next) {
              const was = n.type === "box" && itself.has(n.id) && old.find((o) => o.id === n.id);
              if (!was || (was.position.x === n.position.x && was.position.y === n.position.y)) continue;
              for (const id of inside(design, n.id)) if (!itself.has(id)) shift.set(id, { x: n.position.x - was.position.x, y: n.position.y - was.position.y });
            }
            return shift.size ? next.map((n) => { const d = shift.get(n.id); return d ? { ...n, position: { x: n.position.x + d.x, y: n.position.y + d.y } } as BoardNode : n; }) : next;
          });
          if (resized) setTimeout(settle, 0);
        }}
        onEdgesChange={pick}
        onNodeDragStop={() => setTimeout(settle, 0)} onSelectionDragStop={() => setTimeout(settle, 0)}
        onDelete={({ nodes, edges }) => useStore.getState().remove([...nodes, ...edges].map((x) => x.id))}
        onConnect={(c) => useStore.getState().connect(c.source, c.target)}
        onConnectEnd={(_, s) => { if (s.fromNode && s.toNode && !s.isValid) { const [a, b] = s.fromHandle?.type === "target" ? [s.toNode.id, s.fromNode.id] : [s.fromNode.id, s.toNode.id]; useStore.getState().say(whyNot(design, a, b)); } }}
        isValidConnection={(c) => whyNot(design, c.source, c.target) === null}
        connectionRadius={46} deleteKeyCode={["Delete", "Backspace"]} minZoom={0.2} maxZoom={2} proOptions={{ hideAttribution: false }}
      >
        <Background variant={BackgroundVariant.Dots} gap={28} size={1.4} color="#cbd3d6" />
        <Controls showInteractive={false} fitViewOptions={{ padding: "44px", maxZoom: 1.1 }} />
      </ReactFlow>
      {design.nodes.length === 0 && (
        <div className="empty">
          <h2>Start with traffic, then add what it calls</h2>
          <p>Click a part on the left, or open an example and change it.</p>
          <div>{EXAMPLES.map((x) => <button key={x.name} type="button" className="plain" onClick={() => useStore.getState().open(x)}>{x.name}</button>)}</div>
        </div>
      )}
    </div>
  );
}
