import { Handle, Position, type Node, type NodeProps } from "@xyflow/react";
import { memo, useMemo } from "react";
import { lookOf } from "./library";
import { KINDS, scales, sizeOf, type Part } from "./model";
import { busyAt, count, percent } from "./results";
import { copiesOf, H, sketch, W } from "./sketch";
import { useStore } from "./store";

export type PartNodeType = Node<{ part: Part }, "part">;

/** What the part is doing at the moment being shown, as a compact string so
 *  the board only redraws parts whose reading changed. */
function useReading(id: string) {
  const text = useStore((s) => {
    if (!s.result) return "";
    const n = s.result.study.first.nodes.find((x) => x.id === id);
    if (!n) return "";
    const w = Math.min(Math.floor(s.at), n.completed_series.length - 1);
    let busy = -1;
    let waiting = 0;
    let turnedAway = n.limited_series?.[w] ?? 0;
    for (const p of n.pools) {
      busy = Math.max(busy, busyAt(p, w));
      waiting += p.waiting_series[w];
      turnedAway += p.rejected_series[w];
    }
    return [busy.toFixed(2), Math.round(waiting), Math.round(turnedAway), +n.down_series[w], Math.round(n.completed_series[w]), n.instances_series ? Math.round(n.instances_series[w]) : -1, n.hit_series?.[w] != null ? n.hit_series[w]!.toFixed(2) : -1, n.no_primary_series?.[w] ? 1 : 0].join("|");
  });
  return useMemo(() => {
    if (!text) return null;
    const [busy, waiting, turnedAway, down, done, instances, hits, headless] = text.split("|").map(Number);
    return { busy, waiting, turnedAway, down: down === 1, done, instances, hits, headless: headless === 1 };
  }, [text]);
}

const ICON_AT: Partial<Record<Part["kind"], string>> = {
  client: "translate(9 31) scale(0.75)", load_balancer: "translate(9 30) scale(0.75)", cache: "translate(20 13) scale(0.75)",
  database: "translate(9 34) scale(0.7)", store: "translate(9 34) scale(0.7)", external: "translate(30 52) scale(0.7)", function: "translate(22 14) scale(0.75)",
};

export const PartNode = memo(({ id, data, selected }: NodeProps<PartNodeType>) => {
  const { part } = data;
  const copies = scales(part) ? 2 : copiesOf(part);
  const art = useMemo(() => sketch(part.kind, id, copies), [part.kind, id, copies]);
  const now = useReading(id);
  const problem = useStore((s) => s.issues.some((i) => i.at === id));
  const faults = useStore((s) => s.saved.design.faults.filter((f) => f.node === id).length);
  const busyish = !!now && !now.down && now.busy >= 0.7 && part.kind !== "queue" && part.kind !== "stream";
  const icon = lookOf(part).icon;
  const hot = !!now && (now.turnedAway > 0 || now.headless || now.busy >= 0.98 && part.config.cores as number > 0 || (now.busy >= 0.95 && now.waiting >= 1 && part.kind !== "queue" && part.kind !== "stream"));
  const level = now && !now.down ? Math.max(0, now.busy) : 0;
  const status = !now ? sizeOf(part)
    : now.down ? "down"
    : now.turnedAway > 0 ? `turning away ${count(now.turnedAway)}/s`
    : now.headless ? "no primary, writes fail"
    : part.kind === "client" ? `${count(now.done)}/s`
    : now.waiting >= 1 ? `${count(now.waiting)} waiting`
    : now.busy >= 0 && part.kind !== "load_balancer" ? `${percent(Math.min(1, now.busy))} busy`
    : `${count(now.done)}/s`;
  const label = part.kind === "client" && now ? sizeOf(part) : now && now.hits >= 0 && !now.down ? `${Math.round(now.hits * 100)}% hits, ${status}` : now && now.instances >= 0 && !now.down ? `${now.instances} running, ${status}` : status;

  return (
    <div className={`part part-${part.kind}${selected ? " is-selected" : ""}${hot ? " is-hot" : busyish ? " is-busy" : ""}${now?.down ? " is-down" : ""}${problem ? " is-problem" : ""}`} style={{ width: W, height: H }}>
      <svg width={W} height={H} viewBox={`0 0 ${W} ${H}`} aria-hidden="true">
        <defs>
          <pattern id={`h-${id}`} width="9" height="9" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
            <rect width="4" height="9" className="hatch" />
          </pattern>
          <clipPath id={`c-${id}`}>
            <rect className="level" x="0" y="0" width={W} height={H} style={{ transform: `translateY(${((1 - level) * 100).toFixed(1)}%)` }} />
          </clipPath>
        </defs>
        {art.behind && <path d={art.behind} className="ink thin" />}
        <path d={art.body} className="paper" />
        {art.fill && level > 0 && <path d={art.fill} fill={`url(#h-${id})`} clipPath={`url(#c-${id})`} />}
        <path d={art.ink} className="ink" />
        <path d={icon} className="icon" transform={ICON_AT[part.kind] ?? "translate(10 14) scale(0.8)"} />
        {now?.down && <path d={`M10 14L${W - 18} ${H - 12}M${W - 16} 12L12 ${H - 10}`} className="cross" />}
      </svg>
      <div className="part-text">
        <strong style={{ fontSize: Math.min(18, 190 / Math.max(...part.name.split(/\s/).map((w) => w.length))) }}>{part.name}</strong>
        <span>{label}</span>
      </div>
      {faults > 0 && <em className="fault-mark" title={`${faults} planned fault${faults > 1 ? "s" : ""}`}>{faults > 1 ? `${faults} faults` : "fault"}</em>}
      {part.kind !== "client" && <Handle type="target" position={Position.Left} aria-label={`Connect to ${part.name}`} />}
      {KINDS[part.kind].calls && <Handle type="source" position={Position.Right} aria-label={`Connect from ${part.name}`} />}
    </div>
  );
});
