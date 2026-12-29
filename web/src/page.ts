/** The report as a page of its own: readable without the app, and safe to
 *  open, since every word from the design is escaped and scripts are off. */
import { getBezierPath, Position } from "@xyflow/react";
import { advice, TERMS } from "./advice";
import { costOf, money } from "./costs";
import { faultText } from "./faults";
import { boxLook, lookOf } from "./library";
import { nameOf, scales, sizeOf, type Part, type Saved } from "./model";
import { settings } from "./changes";
import { busyAt, count, focus, meets, ms, percent, serves, verdict, type RunResult, type Study } from "./results";
import { copiesOf, H, sketch, W } from "./sketch";
import { hundred } from "./Story";
import { clock, story } from "./moments";

export const esc = (s: unknown) => String(s).replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

/** The worst state a part was in during the run. */
function worst(r: RunResult, p: Part): { state: string; text: string } {
  const n = r.nodes.find((x) => x.id === p.id);
  if (!n || p.kind === "client") return { state: "", text: sizeOf(p) };
  const refused = n.pools.reduce((s, q) => s + q.rejected, 0) + (n.limited ?? 0);
  const waits = Math.max(0, ...n.pools.map((q) => q.max_waiting));
  const busy = Math.max(-1, ...n.pools.flatMap((q) => q.utilisation_series.map((_, w) => busyAt(q, w))));
  const queue = p.kind === "queue" || p.kind === "stream";
  if (n.down_series.some(Boolean)) return { state: "hot", text: "was down" };
  if (refused) return { state: "hot", text: `turned away ${count(refused)}` };
  if (queue) return { state: "", text: waits ? `up to ${count(waits)} waiting` : "kept up" };
  if (busy < 0 || p.kind === "load_balancer") return { state: "", text: sizeOf(p) };
  return { state: busy >= 0.98 && waits > 1 ? "hot" : busy >= 0.7 ? "busy" : "", text: `${percent(Math.min(1, busy))} busy at most` };
}

function drawing(saved: Saved, r: RunResult): string {
  const d = saved.design;
  const all = [...d.nodes.map((n) => ({ x: n.x, y: n.y, w: W, h: H })), ...d.groups];
  const [l, t] = [Math.min(...all.map((n) => n.x)) - 30, Math.min(...all.map((n) => n.y)) - 40];
  const [w, h] = [Math.max(...all.map((n) => n.x + n.w)) - l + 30, Math.max(...all.map((n) => n.y + n.h)) - t + 30];
  const boxes = [...d.groups].sort((a, b) => b.w * b.h - a.w * a.h).map((g) => `<rect x="${g.x}" y="${g.y}" width="${g.w}" height="${g.h}" rx="10" class="box box-${g.kind}"/><text x="${g.x + 14}" y="${g.y + 25}" class="box-name">${esc(g.name)}</text>`);
  const wires = d.edges.map((e) => {
    const [a, b] = [d.nodes.find((n) => n.id === e.from)!, d.nodes.find((n) => n.id === e.to)!];
    const [x, y] = [b.x, b.y + H / 2];
    const [path] = getBezierPath({ sourceX: a.x + W, sourceY: a.y + H / 2, sourcePosition: Position.Right, targetX: x - 7, targetY: y, targetPosition: Position.Left });
    return `<path d="${path}M${x - 18} ${y - 8}L${x - 6} ${y}L${x - 18} ${y + 8}" class="wire"${e.optional ? ' stroke-dasharray="8 7"' : ""}/>`;
  });
  const parts = d.nodes.map((p) => {
    const art = sketch(p.kind, p.id, scales(p) ? 2 : copiesOf(p));
    const now = worst(r, p);
    const words = p.name.split(/\s+/);
    const lines = p.name.length <= 16 || words.length < 2 ? [p.name] : words.reduce<string[]>((o, w) => { const last = o[o.length - 1]; if (o.length && `${last} ${w}`.length <= 16) o[o.length - 1] = `${last} ${w}`; else o.push(w); return o; }, []).slice(0, 2);
    const size = Math.min(18, 250 / Math.max(...lines.map((x) => x.length)));
    const mid = H / 2 + (p.kind === "client" || p.kind === "external" ? 12 : 4) - (lines.length - 1) * 9;
    return `<g transform="translate(${p.x} ${p.y})" class="part ${now.state}"><path d="${art.body}" class="paper"/>${art.behind ? `<path d="${art.behind}" class="ink"/>` : ""}<path d="${art.ink}" class="ink"/>`
      + lines.map((x, i) => `<text x="${W / 2 - 3}" y="${mid + i * 19}" class="name" style="font-size:${size.toFixed(1)}px">${esc(x)}</text>`).join("")
      + `<text x="${W / 2 - 3}" y="${mid + lines.length * 19 - 2}" class="state">${esc(now.text)}</text></g>`;
  });
  return `<svg viewBox="${l} ${t} ${w} ${h}" class="drawing" role="img" aria-label="The design">${boxes.join("")}${wires.join("")}${parts.join("")}</svg>`;
}

interface Line { name: string; color: string; values: (number | null)[] }
function chart(title: string, r: RunResult, lines: Line[], format: (v: number) => string, target?: number | null): string {
  const [w, h, l, b] = [760, 170, 70, 24];
  const n = lines[0].values.length;
  const total = n * r.window_s;
  const max = Math.max(1e-9, target ?? 0, ...lines.flatMap((x) => x.values.map((v) => v ?? 0)));
  const p = 10 ** Math.floor(Math.log10(max));
  const top = [1, 2, 2.5, 5, 10].map((m) => m * p).find((x) => x >= max)!;
  const x = (i: number) => l + ((i + 0.5) / n) * (w - l - 8);
  const y = (v: number) => 8 + (1 - v / top) * (h - b - 8);
  const path = (v: (number | null)[]) => { let pen = false; return v.map((q, i) => { if (q == null) { pen = false; return ""; } const s = `${pen ? "L" : "M"}${x(i).toFixed(1)} ${y(q).toFixed(1)}`; pen = true; return s; }).join(""); };
  return `<figure><figcaption><strong>${title}</strong>${lines.map((q) => `<span><i style="border-color:${q.color}"></i>${q.name}, at most ${format(Math.max(0, ...q.values.map((v) => v ?? 0)))}</span>`).join("")}</figcaption>
<svg viewBox="0 0 ${w} ${h}" role="img" aria-label="${title} over time">${[0, 0.5, 1].map((k) => `<line x1="${l}" x2="${w - 8}" y1="${y(top * k)}" y2="${y(top * k)}" class="grid"/><text x="${l - 8}" y="${y(top * k) + 4}" text-anchor="end">${k ? format(top * k) : 0}</text>`).join("")}${[0, 0.25, 0.5, 0.75, 1].map((k) => `<text x="${l + k * (w - l - 8)}" y="${h - 4}" text-anchor="${k === 0 ? "start" : k === 1 ? "end" : "middle"}">${clock(total * k)}</text>`).join("")}${target ? `<line x1="${l}" x2="${w - 8}" y1="${y(target)}" y2="${y(target)}" class="target"/><text x="${w - 8}" y="${y(target) - 5}" text-anchor="end">target ${format(target)}</text>` : ""}${lines.map((q) => `<path d="${path(q.values)}" fill="none" stroke="${q.color}" stroke-width="2" stroke-linejoin="round"/>`).join("")}</svg></figure>`;
}

const CSS = `
:root{color:#17191c;font:16px/1.5 "Atkinson Hyperlegible",system-ui,sans-serif}*{box-sizing:border-box}
body{max-width:1000px;margin:0 auto;padding:34px 24px 60px;background:#fff}
h1{font:400 clamp(34px,6vw,56px)/1 "League Gothic","Arial Narrow",Impact,sans-serif;margin:4px 0 12px}h2{font-size:21px;margin:38px 0 10px}p{max-width:70ch;margin:0 0 8px}
.breaks{color:#c92222}.holds{color:#117a43}.soft,dt,small{color:#565f64}small{display:block;font-size:13px}
.drawing{width:100%;height:auto;max-height:620px;background:#f3f6f6;border:1px solid #cbd3d6;display:block}
.box{fill:#fff;fill-opacity:.5;stroke:#7d888d;stroke-width:2.5;stroke-dasharray:9 7}.box-cluster{fill:#fdf4d7;stroke-dasharray:none}.box-name{font:700 18px "Shantell Sans","Comic Sans MS",sans-serif}
.wire,.ink{fill:none;stroke:#17191c;stroke-width:2.6;stroke-linecap:round;stroke-linejoin:round}.paper{fill:#fff}.busy .paper{fill:#fdf0c8}.hot .paper{fill:#fbe3e3}.hot .ink{stroke:#c92222}
.name{font:700 18px "Shantell Sans","Comic Sans MS",sans-serif;text-anchor:middle}.state{font-size:13px;text-anchor:middle}.hot .state{fill:#c92222;font-weight:700}
.key{display:flex;flex-wrap:wrap;gap:4px 18px;font-size:14px;margin:8px 0 0}.key i{display:inline-block;width:14px;height:14px;border:2px solid #17191c;margin-right:6px;vertical-align:-2px}
.figures{display:grid;grid-template-columns:repeat(auto-fit,minmax(150px,1fr));gap:16px;margin:0}dd{margin:0;font:400 38px/1.1 "League Gothic","Arial Narrow",Impact,sans-serif}
.pair{display:grid;grid-template-columns:200px 1fr;gap:34px}.hundred{width:100%}.hundred circle{fill:#117a43}.hundred path{stroke:#c92222;stroke-width:3.4;stroke-linecap:round}
ol.story{list-style:none;margin:0;padding:0}ol.story li{display:grid;grid-template-columns:84px 1fr;gap:12px;padding:5px 0 5px 12px;border-left:5px solid #a9b3b7}ol.story .bad{border-color:#c92222}ol.story .good{border-color:#117a43}ol.story .plan{border-color:#1f5fd0}time{color:#565f64;font-variant-numeric:tabular-nums}
figure{margin:0 0 18px}figcaption{display:flex;flex-wrap:wrap;gap:2px 18px;font-size:14px}figcaption i{display:inline-block;width:18px;border-top:3px solid;margin-right:6px;vertical-align:middle}figure svg{width:100%;height:auto}figure text{font-size:12px;fill:#565f64}.grid{stroke:#e1e6e8}.target{stroke:#565f64;stroke-dasharray:6 4}
.scroll{overflow-x:auto}table{border-collapse:collapse;width:100%;font-size:14.5px}th,td{text-align:left;vertical-align:top;padding:6px 14px 6px 0;border-bottom:1px solid #cbd3d6}
@media(max-width:640px){.pair{grid-template-columns:1fr}.hundred{max-width:200px}}@media print{body{padding:0;max-width:none}h2{break-after:avoid}figure,.drawing,li,tr{break-inside:avoid}*{print-color-adjust:exact;-webkit-print-color-adjust:exact}}`;

export function page(saved: Saved, study: Study): string {
  const r = study.first;
  const v = verdict(saved, study);
  const worstOff = focus(r);
  const h = hundred(worstOff ?? r);
  const from = worstOff ? ` from ${esc(nameOf(saved.design, worstOff.id))}` : "";
  const several = !!study.sources?.length;
  const lines = (worstOff ?? r).series;
  const t = saved.targets;
  const cost = costOf(saved, r);
  const range = (e: { low: number; high: number } | null, f: (v: number) => string) => (e && e.low !== e.high ? `<small>between ${f(e.low)} and ${f(e.high)}</small>` : "");
  const goal = (target: number | null, ok: boolean | null, f: (v: number) => string) => (ok == null ? "" : `<small class="${ok ? "holds" : "breaks"}">${ok ? "Meets" : "Misses"} the ${f(target!)} target</small>`);
  const figure = (label: string, value: string, term: string, more = "") => `<div><dt>${label}</dt><dd>${value}</dd>${more}<small>${TERMS[term]}</small></div>`;
  const ideas = advice(saved, study, v);
  const moments = story(saved, r, 18);
  const name = (id: string) => esc(nameOf(saved.design, id));
  return `<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'"><title>${esc(saved.name)}</title><style>${CSS}</style></head><body>
<p class="soft">${esc(saved.name)}</p>
<h1 class="${v.state}">${esc(v.title)}</h1>
${v.detail.map((x) => `<p>${esc(x)}</p>`).join("\n")}
${saved.about ? `<p class="soft">${esc(saved.about)}</p>` : ""}
<h2>The design, at its worst moments</h2>
${drawing(saved, r)}
<p class="key"><span><i style="background:#fff"></i>Had room</span><span><i style="background:#fdf0c8"></i>Over 70% busy</span><span><i style="background:#fbe3e3;border-color:#c92222"></i>Overloaded, or down</span></p>
<h2>What happened</h2>
<div class="pair"><div><svg viewBox="0 0 200 200" class="hundred" role="img" aria-label="Out of 100 requests${from}, ${h.ok} got an answer">${Array.from({ length: 100 }, (_, i) => { const [x, y] = [(i % 10) * 20 + 10, Math.floor(i / 10) * 20 + 10]; return i < h.ok ? `<circle cx="${x}" cy="${y}" r="7"/>` : `<path d="M${x - 6} ${y - 6}L${x + 6} ${y + 6}M${x + 6} ${y - 6}L${x - 6} ${y + 6}"/>`; }).join("")}</svg><p>Out of 100 requests${from}, ${h.few ? "over 99" : h.ok} got an answer${h.ok === 100 ? "" : h.few ? " and fewer than 1 failed" : ` and ${100 - h.ok} failed`}.</p></div>
<ol class="story">${moments.map((m) => `<li class="${m.tone}"><time>${clock(m.at)}</time><span>${esc(m.text)}</span></li>`).join("") || "<li><time></time><span>Nothing out of the ordinary.</span></li>"}</ol></div>
<h2>The figures</h2>
${several ? `<div class="scroll"><table><thead><tr><th>Each group of users</th><th>Succeeded</th><th>Half within</th><th>99% within</th></tr></thead><tbody>${study.sources!.map((x) => { const ok = serves(saved, x); const miss = `<small class="breaks">misses the goal</small>`; return `<tr><td>${name(x.id)}</td><td>${x.success_rate ? percent(x.success_rate.mean) : "none finished"}${ok.success === false ? miss : ""}</td><td>${ms(x.p50_ms?.mean)}</td><td>${ms(x.p99_ms?.mean)}${ok.p99 === false ? miss : ""}</td></tr>`; }).join("")}</tbody></table></div><p class="soft" style="margin-top:14px">All of them together:</p>` : ""}
<dl class="figures">
${figure("Succeeded", study.success_rate ? percent(study.success_rate.mean) : "none", "success", range(study.success_rate, percent) + goal(several ? null : t.success, meets(several ? null : t.success, study.success_rate, "higher"), percent))}
${figure("Answered per second", study.goodput_rps ? count(study.goodput_rps.mean) : "none", "goodput", range(study.goodput_rps, count))}
${figure("Half answered within", ms(study.p50_ms?.mean), "p50", range(study.p50_ms, ms))}
${figure("99% answered within", ms(study.p99_ms?.mean), "p99", range(study.p99_ms, ms) + goal(several ? null : t.p99_ms, meets(several ? null : t.p99_ms, study.p99_ms, "lower"), ms))}
${cost ? figure("Cost per month", esc(money(cost.month, saved.currency)), "cost") : ""}
</dl>
<h2>Over time${from ? `, requests${from}` : ""}</h2>
${chart("Requests per second", r, [{ name: "sent", color: "#6b7479", values: lines.offered_rps }, { name: "answered", color: "#1f5fd0", values: lines.succeeded_rps }, { name: "failed", color: "#d92b2b", values: lines.failed_rps }], count)}
${chart("Response time", r, [{ name: "half within", color: "#6b7479", values: lines.p50_ms }, { name: "99% within", color: "#db6a00", values: lines.p99_ms }], ms, t.p99_ms)}
${ideas.length ? `<h2>What to try</h2>${ideas.map((a) => `<p><strong>${a.title}.</strong> ${a.why}</p>`).join("")}<p class="soft">These are general ideas. They have not been measured on this design.</p>` : ""}
<h2>What was simulated</h2>
<div class="scroll"><table><thead><tr><th>Part</th><th>What it is</th><th>Settings</th></tr></thead><tbody>
${saved.design.nodes.map((n) => `<tr><td>${esc(n.name)}</td><td>${esc(lookOf(n).title)}${n.group ? `, in ${name(n.group)}` : ""}</td><td>${esc(settings(n))}</td></tr>`).join("\n")}
${saved.design.groups.map((g) => `<tr><td>${esc(g.name)}</td><td>${boxLook(g.kind).title}</td><td>${g.kind === "cluster" ? `${g.config.machines}${g.config.max_machines > g.config.machines ? ` to ${g.config.max_machines}` : ""} machines with ${g.config.cpu} cores each` : ""}</td></tr>`).join("\n")}
</tbody></table></div>
${saved.design.faults.length ? `<p style="margin-top:14px">Planned failures: ${saved.design.faults.map((f) => `${name(f.node)} ${faultText(f)} from ${clock(f.start_s)} to ${clock(f.end_s)}`).join("; ")}.</p>` : ""}
<p class="soft">${study.runs} run${study.runs > 1 ? "s" : ""} of ${clock(saved.run.duration_s)}, seed ${saved.run.seed}. The story, drawing and charts show the first one. The first ${clock(saved.run.warmup_s)} are left out of the figures. This is a simulation: it is only as good as the settings above, so check them against your own measurements.</p>
</body></html>`;
}
