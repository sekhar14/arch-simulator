import { NodeResizer, type Node, type NodeProps } from "@xyflow/react";
import { memo } from "react";
import { boxLook } from "./library";
import type { Box } from "./model";
import { useStore } from "./store";

export type BoxNodeType = Node<{ box: Box }, "box">;

/** A frame around parts. Only its title and edges react, so the board can
 *  still be dragged and parts picked inside it. */
export const BoxNode = memo(({ id, data, selected }: NodeProps<BoxNodeType>) => {
  const { box } = data;
  const look = boxLook(box.kind);
  const faults = useStore((s) => s.saved.design.faults.filter((f) => f.node === id).length);
  const problem = useStore((s) => s.issues.some((i) => i.at === id));
  const now = useStore((s) => {
    if (!s.result) return "";
    const run = s.result.study.first;
    const w = Math.min(Math.floor(s.at), run.series.offered_rps.length - 1);
    const t = (w + 0.5) * run.window_s;
    if (s.result.saved.design.faults.some((f) => f.node === id && f.effect === "crash" && f.start_s <= t && t < f.end_s)) return "down";
    const g = run.groups?.find((g) => g.id === id);
    if (!g) return "";
    const wait = Math.round(g.waiting_series[w]);
    return `${Math.round(g.machines_series[w])} machines, ${Math.round(g.used_series[w] * 100)}% given out${wait ? `, ${wait} pods without room` : ""}`;
  });
  const size = box.kind === "cluster" ? `${box.config.machines}${box.config.max_machines > box.config.machines ? ` to ${box.config.max_machines}` : ""} machines, ${box.config.cpu} cores each` : "";
  return (
    <div className={`frame frame-${box.kind}${selected ? " is-selected" : ""}${now === "down" ? " is-down" : ""}${now.includes("without room") ? " is-short" : ""}${problem ? " is-problem" : ""}`} style={{ width: box.w, height: box.h }}>
      <NodeResizer isVisible={selected} minWidth={200} minHeight={140} />
      <div className="frame-title">
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d={look.icon} className="icon" /></svg>
        <strong>{box.name}</strong>
        <span>{now || size}</span>
        {faults > 0 && <em>{faults > 1 ? `${faults} faults` : "fault"}</em>}
      </div>
    </div>
  );
});
