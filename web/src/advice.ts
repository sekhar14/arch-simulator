/** Ideas for what to change, with the reason they work. They are general
 *  knowledge, not results: the stress tests measure whether they help here. */
import type { Saved } from "./model";
import { focus, type Study, type Verdict } from "./results";

export interface Advice { title: string; why: string }

const A = {
  replicas: { title: "Add read replicas", why: "Copies of the database share the reading. Writing still goes to one machine." },
  cheaper: { title: "Make each request cheaper", why: "The processor is the limit, so more slots or connections do not help. A missing index is the usual reason for a slow query." },
  cores: { title: "Use a machine with more cores", why: "Twice the cores can do about twice the work, until something else becomes the limit." },
  cache: { title: "Put a cache in front of it", why: "Answers that were just looked up can be used again, so the database sees far fewer reads." },
  queue: { title: "Let work wait in a queue", why: "If the sender does not need the result at once, a queue takes in the rush and the work is done at a steady pace." },
  more: { title: "Run more instances, or let it scale by itself", why: "Each instance brings its own slots. Scaling takes time, so leave some room for a sudden rush." },
  timeout: { title: "Give up sooner", why: "A slot that waits for a slow part cannot serve anyone else. A short timeout frees it." },
  breaker: { title: "Add a circuit breaker", why: "When a part keeps failing, calling it only wastes slots and keeps it from recovering." },
  optional: { title: "Carry on without it", why: "A page without recommendations is better than no page. Mark the connection as one it can answer without." },
  limit: { title: "Limit the calls at once", why: "Then one slow part can take a few slots, but never all of them." },
  spread: { title: "Run copies in two zones or regions", why: "If one goes down, the other still answers. It needs room for all of the traffic." },
  checks: { title: "Notice failures sooner", why: "Shorter gaps between health checks, and fewer failed ones needed, mean fewer requests sent to something dead." },
  ttl: { title: "Keep DNS answers for less time", why: "Callers go on using an old address until their answer runs out." },
  failover: { title: "Let a replica take over quickly", why: "Nobody can write until there is a new primary." },
  hot: { title: "Split the popular key", why: "More partitions do not help when everyone wants the same item. Copies under several keys, or a cache in front, do." },
  canary: { title: "Give a new release a small share first", why: "Send 5% of requests to it with a weighted load balancer. A mistake then hurts few people, and you can turn back early." },
  room: { title: "Keep a spare machine", why: "Pods can only move when another machine has room for them." },
  replace: { title: "Move pods off a dead machine sooner", why: "Kubernetes waits five minutes by default. Services that keep no data can move much faster." },
  retries: { title: "Retry less, and wait longer in between", why: "Each retry is more work for a part that already has too much." },
  warm: { title: "Keep some copies ready", why: "They answer at once, without a cold start." },
} satisfies Record<string, Advice>;

export function advice(saved: Saved, study: Study, v: Verdict): Advice[] {
  if (v.state === "holds" || !v.node) return [];
  const d = saved.design;
  const part = d.nodes.find((n) => n.id === v.node);
  const sum = focus(study.first)?.summary ?? study.first.summary;
  const top = sum.failures[0];
  const at = d.nodes.find((n) => n.id === top?.node) ?? part;
  const has = (e: string) => d.faults.some((f) => f.effect === e);
  const callers = part ? d.edges.filter((e) => e.to === part.id).map((e) => d.nodes.find((n) => n.id === e.from)!) : [];
  const out: Advice[] = [];
  if (has("release") && top?.reason === "error") out.push(A.canary);
  else if (top?.reason === "crashed" || top?.reason === "blocked") {
    if (has("machines")) out.push(A.checks, A.replace, A.room);
    else if (has("primary")) out.push(A.failover, A.queue);
    else {
      if (d.nodes.some((n) => n.kind === "dns")) out.push(A.ttl);
      if (d.nodes.some((n) => (n.kind === "load_balancer" || n.kind === "dns") && study.first.nodes.find((x) => x.id === n.id)?.misrouted)) out.push(A.checks);
      if (!d.groups.some((g) => g.kind === "zone" || g.kind === "region")) out.push(A.spread);
      const could = ["service", "queue", "function", "stream"];
      if (at && at.kind !== "database" && d.edges.some((e) => e.to === at.id && !e.optional && could.includes(d.nodes.find((n) => n.id === e.from)!.kind))) out.push(A.optional);
    }
  } else if (top?.reason === "limited" && at?.kind === "store" && (at.config.hot as number) > 0) out.push(A.hot, A.cache);
  else if (part) {
    const processor = study.first.bottleneck?.node === part.id && study.first.bottleneck.processor;
    if (processor) out.push(A.cheaper);
    if (part.kind === "database") out.push(...((part.config.replicas as number) > 0 ? [] : [A.replicas]), ...(callers.some((c) => c.kind === "cache") ? [] : [A.cache]), processor ? A.cores : A.queue);
    if (part.kind === "service") {
      const waits = study.first.bottleneck?.node === part.id && study.first.bottleneck.calling_share > 0.5;
      out.push(...(waits ? [A.timeout, A.limit, A.breaker, A.optional] : [A.more, A.queue]));
    }
    if (part.kind === "external") out.push(A.timeout, A.queue, A.breaker);
    if (part.kind === "stream" && (part.config.hot as number) > 0) out.push(A.hot);
    if (part.kind === "function") out.push(A.warm, A.queue);
  }
  if (sum.attempts > sum.offered * 1.3) out.push(A.retries);
  return [...new Set(out)].slice(0, 3);
}

/** The words that newcomers ask about. */
export const TERMS: Record<string, string> = {
  success: "Of all requests that finished, the share that got a proper answer. The others timed out, were turned away or met an error.",
  goodput: "How many requests a second got a proper answer. Work that fails or comes too late does not count.",
  p50: "Half of all answers were this fast or faster. This is what a typical person notices. Also called the median, or p50.",
  p99: "99 of 100 answers were this fast or faster, and one was slower. Someone who loads 100 things meets that slow one, so it matters more than it seems. Also called p99.",
  cost: "From the prices you typed in, as if the traffic of this run lasted all month.",
};
