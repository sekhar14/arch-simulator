/** Hand-drawn outlines. The same part always gets the same wobble. */
import type { KindName, Part } from "./model";

export const W = 190;
export const H = 116;

function random(seed: string) {
  let a = 2166136261;
  for (const c of seed) a = Math.imul(a ^ c.charCodeAt(0), 16777619);
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export interface Sketch {
  /** Pen strokes. */
  ink: string;
  /** Strokes of whatever stands behind, when there is more than one. */
  behind: string;
  /** The closed outline, painted white under the ink. */
  body: string;
  /** The area that fills up as the part gets busy. */
  fill: string;
}

export function sketch(kind: KindName, seed: string, copies: number): Sketch {
  const r = random(seed);
  const j = (n: number) => ((r() - 0.5) * 2 * n).toFixed(1);
  const p = (x: number, y: number, n = 1.6) => `${(x + +j(n)).toFixed(1)} ${(y + +j(n)).toFixed(1)}`;
  const seg = (x1: number, y1: number, x2: number, y2: number) =>
    `M${p(x1, y1)}C${p(x1 + (x2 - x1) / 3, y1 + (y2 - y1) / 3, 2.4)} ${p(x1 + ((x2 - x1) * 2) / 3, y1 + ((y2 - y1) * 2) / 3, 2.4)} ${p(x2, y2)}`;
  const box = (x: number, y: number, w: number, h: number) =>
    seg(x - 3, y, x + w + 4, y) + seg(x + w, y - 3, x + w, y + h + 4) + seg(x + w + 3, y + h, x - 4, y + h) + seg(x, y + h + 3, x, y - 4);
  const cylinder = (x: number, y: number, w: number, h: number) => {
    const e = 13;
    return (
      `M${x} ${y + e}C${p(x + 4, y - 5)} ${p(x + w - 4, y - 5)} ${x + w} ${y + e}C${p(x + w - 4, y + 2 * e + 5)} ${p(x + 4, y + 2 * e + 5)} ${x} ${y + e}` +
      seg(x, y + e, x, y + h - e) + `M${x} ${y + h - e}C${p(x + 4, y + h + 5)} ${p(x + w - 4, y + h + 5)} ${x + w} ${y + h - e}` + seg(x + w, y + h - e, x + w, y + e)
    );
  };
  const back = copies > 1;
  switch (kind) {
    case "database":
      return { ink: cylinder(4, 8, W - 14, H - 12), behind: back ? `M16 6C60 -6 ${W - 40} -6 ${W - 1} 10L${W - 1} ${H - 22}` : "", body: `M4 21C10 3 ${W - 16} 3 ${W - 10} 21V${H - 17}C${W - 16} ${H + 1} 10 ${H + 1} 4 ${H - 17}Z`, fill: `M4 32H${W - 10}V${H - 12}Q${W / 2} ${H + 4} 4 ${H - 12}Z` };
    case "load_balancer":
      return { ink: seg(4, 26, W - 6, 6) + seg(W - 6, 4, W - 6, H - 4) + seg(W - 5, H - 6, 4, H - 26) + seg(4, H - 24, 4, 24), behind: "", body: `M4 26L${W - 6} 6V${H - 6}L4 ${H - 26}Z`, fill: "" };
    case "queue":
      return { ink: box(4, 8, W - 12, H - 16) + [1, 2, 3].map((n) => seg(W - 8 - n * 15, 10, W - 8 - n * 15, H - 10)).join(""), behind: "", body: `M4 8H${W - 8}V${H - 8}H4Z`, fill: `M4 8H${W - 8}V${H - 8}H4Z` };
    case "cache":
      return { ink: box(4, 8, W - 12, H - 16) + seg(15, 10, 15, H - 10), behind: "", body: `M4 8H${W - 8}V${H - 8}H4Z`, fill: `M4 8H${W - 8}V${H - 8}H4Z` };
    case "store":
      return { ink: cylinder(4, 8, W - 14, H - 12) + [1, 2, 3].map((n) => seg(4 + ((W - 14) * n) / 4, 34, 4 + ((W - 14) * n) / 4, H - 5)).join(""), behind: "", body: `M4 21C10 3 ${W - 16} 3 ${W - 10} 21V${H - 17}C${W - 16} ${H + 1} 10 ${H + 1} 4 ${H - 17}Z`, fill: `M4 32H${W - 10}V${H - 12}Q${W / 2} ${H + 4} 4 ${H - 12}Z` };
    case "stream":
      return { ink: box(4, 8, W - 12, H - 16) + [1, 2, 3].map((n) => seg(W - 52, 8 + ((H - 16) * n) / 4, W - 9, 8 + ((H - 16) * n) / 4)).join("") + seg(W - 53, 10, W - 53, H - 10), behind: "", body: `M4 8H${W - 8}V${H - 8}H4Z`, fill: `M4 8H${W - 8}V${H - 8}H4Z` };
    case "dns": {
      const [r, m] = [W - 34, H / 2];
      return { ink: seg(1, 12, r + 3, 12) + seg(r, 11, W - 5, m) + seg(W - 5, m, r, H - 11) + seg(r + 3, H - 12, 1, H - 12) + seg(4, H - 9, 4, 9), behind: "", body: `M4 12H${r}L${W - 5} ${m}L${r} ${H - 12}H4Z`, fill: "" };
    }
    case "function":
      return { ink: seg(20, 10, W - 24, 10) + seg(W - 25, 9, W - 6, H / 2) + seg(W - 6, H / 2, W - 25, H - 9) + seg(W - 24, H - 10, 20, H - 10) + seg(21, H - 9, 3, H / 2) + seg(3, H / 2, 21, 9), behind: "", body: `M20 10H${W - 25}L${W - 6} ${H / 2}L${W - 25} ${H - 10}H20L3 ${H / 2}Z`, fill: `M20 10H${W - 25}L${W - 6} ${H / 2}L${W - 25} ${H - 10}H20L3 ${H / 2}Z` };
    case "external": {
      const cloud = `M36 ${H - 8}C-4 ${H - 6} -8 50 28 50C24 20 66 6 86 24C104 -4 156 6 152 40C194 40 196 ${H - 8} 154 ${H - 8}C116 ${H - 5} 76 ${H - 6} 36 ${H - 8}Z`;
      return { ink: cloud, behind: "", body: cloud, fill: "" };
    }
    case "client":
      return { ink: box(4, 26, W - 12, H - 34) + [38, 74, 110].map((x) => `M${p(x - 11, 26, 0.6)}C${x - 10} 11 ${x + 10} 11 ${p(x + 11, 26, 0.6)}M${x} 1a6 6 0 1 0 .1 0`).join(""), behind: "", body: `M4 26H${W - 8}V${H - 8}H4Z`, fill: "" };
    default:
      return { ink: box(4, 12, W - 18, H - 20), behind: back ? seg(14, 3, W - 2, 3) + seg(W - 3, 2, W - 3, H - 18) : "", body: `M4 12H${W - 14}V${H - 8}H4Z`, fill: `M4 12H${W - 14}V${H - 8}H4Z` };
  }
}

export function copiesOf(p: Part): number {
  const c = p.config as Record<string, number>;
  return p.kind === "service" ? c.instances : p.kind === "database" ? 1 + c.replicas : 1;
}
