/** A write-up for a design review, in Markdown. */
import { settings } from "./changes";
import { costOf, money } from "./costs";
import { faultText } from "./faults";
import { boxLook, lookOf } from "./library";
import { nameOf, sizeOf, type Saved } from "./model";
import { count, goalOf, ms, passes, percent, serves, verdict, type Estimate, type Study } from "./results";
import { peakOf, type Drill, type Limit } from "./tests";

const cell = (s: string) => s.replaceAll("|", "\\|").replaceAll("\n", " ");

/** GitHub, GitLab and Notion draw this. */
export function mermaid(saved: Saved): string {
  const ids = new Map(saved.design.nodes.map((n, i) => [n.id, `n${i}`]));
  const shape: Record<string, [string, string]> = { client: ["([", "])"], load_balancer: ["{{", "}}"], service: ["[", "]"], cache: ["[/", "/]"], database: ["[(", ")]"], queue: ["[[", "]]"], stream: ["[[", "]]"], store: ["[(", ")]"], dns: [">", "]"], function: ["{{", "}}"], external: ["(", ")"] };
  const safe = (s: string) => s.replace(/["`<>&#;]/g, " ");
  const part = (n: Saved["design"]["nodes"][number]) => `${ids.get(n.id)}${shape[n.kind][0]}"${safe(n.name)}<br/>${safe(sizeOf(n))}"${shape[n.kind][1]}`;
  const known = new Set(saved.design.groups.map((g) => g.id));
  const within = (group: string | undefined, pad: string): string[] => [
    ...saved.design.nodes.filter((n) => (known.has(n.group ?? "") ? n.group : undefined) === group).map((n) => pad + part(n)),
    ...saved.design.groups.flatMap((g, i) => ((known.has(g.group ?? "") ? g.group : undefined) === group ? [`${pad}subgraph b${i}["${safe(g.name)}"]`, ...within(g.id, `${pad}  `), `${pad}end`] : [])),
  ];
  return [
    "flowchart LR",
    ...within(undefined, "  "),
    ...saved.design.edges.map((e) => `  ${ids.get(e.from)} ${e.optional ? "-.->" : "-->"}${e.probability < 1 ? `|${+(e.probability * 100).toFixed(1)}%|` : ""} ${ids.get(e.to)}`),
  ].join("\n");
}

const DRILL = { down: "goes down", slow: "is 10 times slower", lose: "loses one instance", primary: "loses its primary", machine: "loses a machine" };

export function report(saved: Saved, study: Study, limit: Limit | null, drill: Drill[] | null, link: string | null): string {
  const v = verdict(saved, study);
  const name = (id: string) => nameOf(saved.design, id);
  const range = (e: Estimate | null, f: (v: number) => string) => (!e ? "none" : e.low === e.high ? f(e.mean) : `${f(e.mean)} (${f(e.low)} to ${f(e.high)})`);
  const cost = costOf(saved, study.first);
  const out = [
    `# ${saved.name}`, "", saved.about, "",
    `**${v.title}.** ${v.detail.join(" ")}`, "",
    `Goal: ${goalOf(saved)}. ${passes(saved, study) ? "Met." : "**Not met.**"}`, "",
    "```mermaid", mermaid(saved), "```", "",
    "| Result | |", "| --- | --- |",
    `| Requests that succeeded | ${range(study.success_rate, percent)} |`,
    `| Answered per second | ${range(study.goodput_rps, count)} |`,
    `| Half answered within | ${range(study.p50_ms, ms)} |`,
    `| 99% answered within | ${range(study.p99_ms, ms)} |`,
    ...(cost ? [`| Cost per month | ${money(cost.month, saved.currency)} |`] : []),
  ];
  if (study.sources?.length) out.push("", "| Each group of users | Succeeded | Half answered within | 99% answered within |", "| --- | --- | --- | --- |",
    ...study.sources.map((x) => { const ok = serves(saved, x); return `| ${cell(name(x.id))} | ${range(x.success_rate, percent)}${ok.success === false ? " (misses the goal)" : ""} | ${range(x.p50_ms, ms)} | ${range(x.p99_ms, ms)}${ok.p99 === false ? " (misses the goal)" : ""} |`; }));
  if (limit) {
    const peak = peakOf(saved);
    const at = (t: number) => `${+t.toFixed(2)} times this traffic${peak ? `, a peak of ${count(peak * t)}/s` : ""}`;
    out.push("", "## How much it can take", "", limit.holds == null ? "It misses the goal even with a hundredth of this traffic." : `It meets the goal up to ${at(limit.holds)}.${limit.breaks ? ` It misses it at ${+limit.breaks.toFixed(2)} times.${limit.why ? ` ${limit.why}` : ""}` : ""}`);
  }
  if (drill) {
    out.push("", "## When a part fails", "", `| What happens | Requests that succeed meanwhile${study.sources?.length ? ", worst group of users" : ""} | Back to normal |`, "| --- | --- | --- |",
      ...drill.map((d) => `| ${cell(name(d.part))} ${DRILL[d.what]} | ${percent(d.during)} | ${d.recovers == null ? "not within the run" : d.recovers < 1 ? "at once" : `after ${Math.round(d.recovers)} s`} |`));
  }
  out.push("", "## Assumptions", "", "| Part | Kind | Settings |", "| --- | --- | --- |",
    ...saved.design.nodes.map((n) => `| ${cell(n.name)} | ${lookOf(n).title}${n.group ? `, in ${cell(name(n.group))}` : ""} | ${cell(settings(n))} |`),
    ...saved.design.groups.map((g) => `| ${cell(g.name)} | ${boxLook(g.kind).title}${g.group ? `, in ${cell(name(g.group))}` : ""} | ${g.kind === "cluster" ? `machines ${g.config.machines}${g.config.max_machines > g.config.machines ? ` to ${g.config.max_machines}, one takes ${g.config.machine_start_s} s` : ""}, ${g.config.cpu} cores each, a dead one is noticed after ${g.config.notice_s} s and its pods replaced after another ${g.config.replace_s} s` : ""} |`), "",
    ...saved.design.edges.map((e) => `- ${name(e.from)} calls ${name(e.to)}: ${e.latency_ms} ms each way${e.probability < 1 ? `, ${+(e.probability * 100).toFixed(1)}% of requests` : ""}${e.optional ? ", carries on without it" : ""}${e.limit ? `, at most ${e.limit} at once` : ""}`), "",
    ...(saved.design.faults.length ? [...saved.design.faults.map((f) => `- Planned fault: ${name(f.node)} ${faultText(f)}, ${f.start_s} to ${f.end_s} s`), ""] : []),
    `Simulated ${saved.run.duration_s} s, ${study.runs} times, from seed ${study.first.seed}. Ranges are 95% confidence intervals of the average. Response times cover successful requests only.`, "",
    "These figures come from a simulation of the settings above. They are only as accurate as those settings.", "",
    ...(link ? [`[Open this design](${link})`, ""] : []));
  return out.join("\n").replace(/\n{3,}/g, "\n\n");
}
