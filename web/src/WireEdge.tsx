import { BaseEdge, getBezierPath, type Edge, type EdgeProps } from "@xyflow/react";
import { memo, useEffect, useRef } from "react";
import type { Wire } from "./model";
import { useStore } from "./store";

export type WireEdgeType = Edge<{ wire: Wire }, "wire">;
const DOTS = 14;

export const WireEdge = memo((p: EdgeProps<WireEdgeType>) => {
  const [path, x, y] = getBezierPath({ ...p, targetX: p.targetX - 7 });
  const dots = useRef<SVGGElement>(null);
  const playing = useStore((s) => s.playing);
  const wire = p.data!.wire;
  const open = useStore((s) => (s.result?.study.first.edges.find((e) => e.id === wire.id)?.blocked_series?.[Math.floor(s.at)] ?? 0) > 0);
  const cut = useStore((s) => {
    if (!s.result) return false;
    const t = (Math.floor(s.at) + 0.5) * s.result.study.first.window_s;
    return s.result.saved.design.faults.some((f) => f.node === wire.id && f.effect === "cut" && f.start_s <= t && t < f.end_s);
  });
  const faults = useStore((s) => s.saved.design.faults.some((f) => f.node === wire.id));
  const notes = [open ? "breaker open" : "", wire.probability < 1 ? `${+(wire.probability * 100).toFixed(1)}%` : "", wire.limit ? `max ${wire.limit}` : "", cut ? "cut" : "", p.selected ? `${wire.latency_ms} ms` : ""].filter(Boolean).join(", ");

  // Dots show how busy the connection is, on a log scale; red ones failed.
  useEffect(() => {
    const g = dots.current;
    if (!g || !playing) return;
    const line = g.previousElementSibling?.querySelector?.("path") ?? g.parentElement!.querySelector("path");
    if (!(line instanceof SVGPathElement)) return;
    const length = line.getTotalLength();
    let frame = 0;
    const draw = (t: number) => {
      const s = useStore.getState();
      const e = s.result?.study.first.edges.find((e) => e.id === wire.id);
      const w = Math.floor(s.at);
      const rate = e?.calls_series[w] ?? 0;
      const failed = e && rate > 0 ? Math.min(1, e.failed_series[w] / rate) : 0;
      const n = rate > 0 ? Math.min(DOTS, Math.max(2, Math.floor(length / 13)), 1 + Math.round(Math.log10(1 + rate) * 3.4)) : 0;
      for (let i = 0; i < DOTS; i++) {
        const c = g.children[i] as SVGCircleElement;
        if (i >= n) { c.setAttribute("opacity", "0"); continue; }
        const at = line.getPointAtLength((((t / 1100 + i / n) % 1) * length));
        c.setAttribute("cx", String(at.x));
        c.setAttribute("cy", String(at.y + Math.sin(i * 2.4) * 4));
        c.setAttribute("opacity", "1");
        c.setAttribute("class", (i * 0.618) % 1 < failed ? "dot bad" : "dot");
      }
      frame = requestAnimationFrame(draw);
    };
    frame = requestAnimationFrame(draw);
    return () => {
      cancelAnimationFrame(frame);
      for (const c of g.children) c.setAttribute("opacity", "0");
    };
  }, [playing, path, wire.id]);

  return (
    <g className={`wire${p.selected ? " is-selected" : ""}${wire.optional ? " is-optional" : ""}${open || cut ? " is-open" : ""}`}>
      <BaseEdge path={path} interactionWidth={24} />
      <g ref={dots}>{Array.from({ length: DOTS }, (_, i) => <circle key={i} r="4.5" opacity="0" className="dot" />)}</g>
      <path className="arrow" d={`M${p.targetX - 18} ${p.targetY - 8}L${p.targetX - 6} ${p.targetY}L${p.targetX - 18} ${p.targetY + 8}`} />
      {faults && <text x={x} y={y + 24} className="wire-note bad">fault</text>}
      {notes && <text x={x} y={y - 12} className="wire-note">{notes}</text>}
    </g>
  );
});
