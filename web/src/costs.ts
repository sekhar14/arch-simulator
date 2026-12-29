/** Costs from the prices the user typed in. Nothing here is a real price list. */
import type { Part, Saved } from "./model";
import type { RunResult } from "./results";

/** 8,760 hours a year / 12. */
const MONTH_S = 730 * 3600;

export interface Cost { month: number; perMillion: number | null; lines: { part: string; name: string; units: number; each: number; month: number }[] }

export function unitsOf(p: Part, run: RunResult | null): number {
  const c = p.config as Record<string, number>;
  const r = run?.nodes.find((x) => x.id === p.id);
  if (p.kind === "client") return 0;
  if (p.kind === "service") return r?.mean_instances ?? c.instances;
  if (p.kind === "database") return 1 + c.replicas;
  // Priced per 1,000 calls, as if this run's traffic lasted all month.
  if (p.kind === "external" || p.kind === "function") return r && run!.measured_s > 0 ? (r.arrivals / run!.measured_s) * MONTH_S / 1000 : 0;
  return 1;
}

/** Null when no prices were given. */
export function costOf(saved: Saved, run: RunResult | null): Cost | null {
  const lines = saved.design.nodes.filter((p) => p.cost > 0 && p.kind !== "client").map((p) => {
    const units = unitsOf(p, run);
    return { part: p.id, name: p.name, units, each: p.cost, month: units * p.cost };
  });
  for (const g of saved.design.groups) {
    if (g.kind !== "cluster" || !g.cost) continue;
    const s = run?.groups?.find((x) => x.id === g.id)?.machines_series;
    const units = s?.length ? s.reduce((a, b) => a + b, 0) / s.length : g.config.machines;
    lines.push({ part: g.id, name: g.name, units, each: g.cost, month: units * g.cost });
  }
  if (!lines.length) return null;
  const month = lines.reduce((s, l) => s + l.month, 0);
  const answered = (run?.summary.goodput_rps ?? 0) * MONTH_S;
  return { month, perMillion: answered > 0 ? (month / answered) * 1e6 : null, lines };
}

export function money(v: number, currency: string): string {
  const text = v >= 100 ? Math.round(v).toLocaleString("en-US") : v.toFixed(2);
  return `${currency}${text}`;
}
