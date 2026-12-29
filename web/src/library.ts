/** Everything in the tray. Several are the same kind of part with settings
 *  that suit one job. `guess` marks starting numbers nobody publishes. */
import type { BoxKind, Config, KindName } from "./model";

export interface Look {
  id: string;
  kind: KindName;
  title: string;
  section: Section;
  icon: string;
  /** One line, for the tray and the settings. */
  what: string;
  /** For someone who meets it for the first time. */
  why: string;
  watch: string;
  /** Other words people search for. */
  also?: string;
  config?: Config;
  guess?: string;
}
export type Section = "Getting requests in" | "Running your code" | "Keeping data" | "Messages and events" | "Someone else's";
export const SECTIONS: Section[] = ["Getting requests in", "Running your code", "Keeping data", "Messages and events", "Someone else's"];

export const LOOKS: Look[] = [
  { id: "client", kind: "client", section: "Getting requests in", title: "Traffic", icon: "M8 11a3 3 0 1 0 0-.1M2.5 20c.5-4 2.5-6 5.5-6s5 2 5.5 6M16 11a2.5 2.5 0 1 0 0-.1M15 14c3-.5 5.5 1.5 6 5", also: "users people clients mobile browser",
    what: "People or systems sending requests", why: "Every design starts here. It decides how much work arrives and how patient the callers are.", watch: "Callers that retry quickly can keep a struggling system down." },
  { id: "job", kind: "client", section: "Getting requests in", title: "Scheduled job", icon: "M12 3a9 9 0 1 0 .1 0M12 7v5l3.5 2", also: "cron batch timer nightly",
    what: "A burst of requests at regular times", why: "Reports, imports and clean-ups start on the clock and often hit the same database as your users.", watch: "It is quiet on average, so averages hide the damage it does.",
    config: { traffic: { mode: "open", rate: 5, shape: { type: "pulse", multiplier: 40, every_s: 30, for_s: 3 } }, write_ratio: 0.5, timeout_ms: 10_000 } },
  { id: "dns", kind: "dns", section: "Getting requests in", title: "DNS", icon: "M12 3v18M5 6h11l3 2.5-3 2.5H5zM19 13H8l-3 2.5L8 18h11z", also: "route 53 domain name geo failover region",
    what: "Tells callers which address to use", why: "It can send people to another region when one fails, without them noticing the address changed.", watch: "Callers remember the old answer until its time runs out, so a switch is never instant.", guess: "The lookup time and the number of resolvers are guesses." },
  { id: "cdn", kind: "cache", section: "Getting requests in", title: "CDN", icon: "M12 3a9 9 0 1 0 .1 0M3 12h18M12 3c-5 5-5 13 0 18M12 3c5 5 5 13 0 18", also: "cloudfront cloudflare akamai edge static content",
    what: "Copies of your pages, kept close to people", why: "Images and pages are answered nearby, so most requests never reach your servers.", watch: "If it empties, everything lands on your servers at once.",
    config: { hit_ratio: 0.9, latency_ms: 10, concurrency: 100_000, queue_limit: 100_000, items: 50_000 }, guess: "The hit rate and answer time are guesses." },
  { id: "gateway", kind: "load_balancer", section: "Getting requests in", title: "API gateway", icon: "M4 21V8l8-5 8 5v13M9 21v-7h6v7", also: "kong apigee nginx ingress router rate limit",
    what: "One front door, with a limit on how fast people may knock", why: "It sends each kind of request to the right service and turns away floods before they do harm.", watch: "Set each connection's share to say how much traffic goes where.",
    config: { policy: "weighted", rate_limit: 10_000, burst: 5000 } },
  { id: "load_balancer", kind: "load_balancer", section: "Getting requests in", title: "Load balancer", icon: "M3 12h6M9 12l8-7h4M9 12h12M9 12l8 7h4", also: "elb alb nginx haproxy envoy canary blue green",
    what: "Shares requests between the parts it connects to", why: "Several copies can do more work than one, and one can fail without taking you down.", watch: "It needs a few failed checks before it stops using a dead copy." },

  { id: "service", kind: "service", section: "Running your code", title: "Service", icon: "M8 7l-5 5 5 5M16 7l5 5-5 5M14 4l-4 16", also: "server app backend microservice api container vm",
    what: "Your code. Holds a slot while it waits for the parts it calls", why: "This is where your own logic runs. Each instance handles a limited number of requests at once.", watch: "While it waits for a slow database its slots stay taken, so it can fill up without doing any work." },
  { id: "deployment", kind: "service", section: "Running your code", title: "Kubernetes pods", icon: "M12 2.5l8.5 4.8v9.4L12 21.5l-8.5-4.8V7.3zM12 12l8.5-4.7M12 12v9.5M12 12L3.5 7.3", also: "k8s deployment pod container eks gke aks autoscaler hpa",
    what: "Your code in pods. Put them in a Kubernetes cluster box", why: "Kubernetes keeps the number of pods you ask for, replaces lost ones and can add more under load.", watch: "Pods only start where a machine has room. Without room they wait.",
    config: { instances: 3, max_instances: 12, cpu: 0.5, start_s: 15 }, guess: "The start time is a guess." },
  { id: "function", kind: "function", section: "Running your code", title: "Function", icon: "M6 4h3l8 16h2M10.5 10L5 20", also: "lambda serverless cloud functions azure faas",
    what: "Code that runs on demand, one request per copy", why: "There are no servers to run, and it grows by itself.", watch: "The first request to a new copy waits for it to start. Thousands of copies can also overwhelm a database.", guess: "The cold start time and how long idle copies are kept are guesses." },
  { id: "pooler", kind: "service", section: "Running your code", title: "Connection pooler", icon: "M9 3v5M15 3v5M6 8h12v4a6 6 0 0 1-12 0zM12 18v3", also: "pgbouncer rds proxy proxysql",
    what: "Shares a few database connections between many callers", why: "Databases cope badly with thousands of connections. This lets callers take turns.", watch: "Its slots are the connections: too few and callers wait here instead.",
    config: { instances: 1, concurrency: 20, service_ms: 0.2, queue_limit: 5000, timeout_ms: 0 } },

  { id: "database", kind: "database", section: "Keeping data", title: "SQL database", icon: "M4 6c0-4 16-4 16 0s-16 4-16 0v12c0 4 16 4 16 0V6", also: "postgres postgresql mysql aurora rds oracle sql server",
    what: "Writes go to the primary, reads to replicas if there are any", why: "The safe place for data that must be right.", watch: "All writes go to one machine, so replicas help reads but not writes." },
  { id: "cache", kind: "cache", section: "Keeping data", title: "Cache", icon: "M13 2L5 14h6l-1 8 9-12h-6z", also: "redis memcached valkey elasticache in-memory",
    what: "Answers hits itself, passes misses and writes on", why: "Reading from memory is quick and spares the database.", watch: "Once you depend on it, losing it can be worse than never having had it." },
  { id: "nosql", kind: "store", section: "Keeping data", title: "NoSQL store", icon: "M3 4h18v16H3zM9 4v16M15 4v16M3 12h18", also: "dynamodb cassandra mongodb key-value sharded partition shard bigtable",
    what: "Data split over partitions, each with its own limit", why: "It grows by adding partitions, for writes too.", watch: "One very popular item lives in one partition and can overload it while the rest are idle.",
    guess: "The limits are DynamoDB's. The times and the number of partitions are guesses." },
  { id: "objects", kind: "store", section: "Keeping data", title: "Object storage", icon: "M4 6c0-3 16-3 16 0s-16 3-16 0l2 13c.5 3 11.5 3 12 0L20 6", also: "s3 blob gcs files images bucket",
    what: "Files of any size, for a huge number of readers", why: "Cheap and very hard to lose, ideal for images, videos and backups.", watch: "Each answer is slower than a database's, and each prefix has a limit.",
    config: { partitions: 1, read_ms: 40, write_ms: 80, read_limit: 5500, write_limit: 3500 }, guess: "The limits are Amazon S3's, for each prefix. The times are guesses." },
  { id: "search", kind: "store", section: "Keeping data", title: "Search index", icon: "M10 4a6.5 6.5 0 1 0 .1 0M15 15l6 6", also: "elasticsearch opensearch solr full text",
    what: "Finds text quickly, split over shards", why: "Databases are poor at searching text. A search index is built for it.", watch: "Here each search uses one shard. Real ones often ask all of them.",
    config: { partitions: 3, concurrency: 8, queue_limit: 200, read_ms: 30, write_ms: 15, read_limit: 0, write_limit: 0 }, guess: "All numbers are guesses." },

  { id: "queue", kind: "queue", section: "Messages and events", title: "Queue", icon: "M3 7h18v10H3zM8 7v10M13 7v10M18 7v10", also: "sqs rabbitmq worker background job celery sidekiq",
    what: "Accepts at once; its workers do the work later", why: "A rush waits in line instead of knocking the next part over.", watch: "The sender hears yes before the work is done. A growing line means late work." },
  { id: "stream", kind: "stream", section: "Messages and events", title: "Event stream", icon: "M3 7c3-3 6 3 9 0s6 3 9 0M3 12c3-3 6 3 9 0s6 3 9 0M3 17c3-3 6 3 9 0s6 3 9 0", also: "kafka kinesis pulsar event hub log partition consumer",
    what: "Keeps events in order, in partitions read by one consumer each", why: "Events about the same thing are handled in order, by many consumers side by side.", watch: "More consumers than partitions do nothing, and one busy key falls behind alone." },
  { id: "topic", kind: "queue", section: "Messages and events", title: "Topic", icon: "M3 10v4h4l9 5V5L7 10zM19 9c2 2 2 4 0 6", also: "sns pubsub publish subscribe event bus eventbridge fan out",
    what: "Sends a copy of each message to everyone it connects to", why: "The sender does not need to know who is listening.", watch: "Connect it to queues or streams, so a slow listener does not hold the others up.",
    config: { workers: 1000, work_ms: 1, max_depth: 1_000_000 }, guess: "The times are guesses." },

  { id: "external", kind: "external", section: "Someone else's", title: "External API", icon: "M7 19C1 19 1 11 7 11c0-7 11-7 11 0 5 0 5 8 0 8z", also: "third party vendor partner",
    what: "Someone else's service, which can be slow or fail", why: "You depend on it but cannot fix it.", watch: "Always give it a timeout. Without one, its bad day becomes yours." },
  { id: "payment", kind: "external", section: "Someone else's", title: "Payment provider", icon: "M3 5h18v14H3zM3 10h18M6 15h5", also: "stripe paypal adyen card checkout",
    what: "Takes the money, slowly and most of the time", why: "Paying is the step you cannot afford to lose.", watch: "A retry can charge twice unless the provider recognises repeats.",
    config: { latency_ms: 600, cv: 0.6, error_rate: 0.01 }, guess: "All numbers are guesses." },
  { id: "ai", kind: "external", section: "Someone else's", title: "AI model API", icon: "M12 3l2 7 7 2-7 2-2 7-2-7-7-2 7-2z", also: "llm claude gpt gemini inference model",
    what: "A language model behind an API: slow, and with strict limits", why: "Answers take seconds, so requests pile up where your code waits.", watch: "The rate limit is usually reached long before anything else.",
    config: { latency_ms: 4000, cv: 0.7, error_rate: 0.01, rate_limit: 10, burst: 20 }, guess: "All numbers are guesses. Look up the limits of your account." },
];
const BY_ID = new Map(LOOKS.map((l) => [l.id, l]));
const BY_KIND = new Map<KindName, Look>();
for (const l of LOOKS) if (!BY_KIND.has(l.kind)) BY_KIND.set(l.kind, l);
/** What a part is presented as. Older files only know its kind. */
export function lookOf(p: { kind: KindName; look?: string }): Look {
  const l = p.look ? BY_ID.get(p.look) : undefined;
  if (l && l.kind === p.kind) return l;
  return BY_ID.get(p.kind) ?? BY_KIND.get(p.kind)!;
}

export interface BoxLook { kind: BoxKind; title: string; icon: string; what: string; why: string; watch: string; also: string }
export const BOXES: BoxLook[] = [
  { kind: "cluster", title: "Kubernetes cluster", icon: "M12 3a9 9 0 1 0 .1 0M12 9a3 3 0 1 0 .1 0M12 3v6M12 15v6M3.5 9.5l5.8 1.7M14.7 12.8l5.8 1.7M20.5 9.5l-5.8 1.7M9.3 12.8l-5.8 1.7", also: "k8s eks gke aks nodes machines",
    what: "Machines that run the services inside it", why: "Pods share machines. Each asks for some processor and is placed where there is room.", watch: "When a machine dies, by default it takes nearly six minutes until its pods run elsewhere." },
  { kind: "zone", title: "Availability zone", icon: "M4 21V5h9v16M13 9h7v12M2 21h20M7 9h3M7 13h3M7 17h3M16 13h1M16 17h1", also: "az data centre datacenter rack",
    what: "One data centre. Everything in it can fail together", why: "Copies in two zones survive the loss of one.", watch: "The surviving copies need room for all the traffic." },
  { kind: "region", title: "Region", icon: "M12 21c-5-6-7-8.5-7-11a7 7 0 0 1 14 0c0 2.5-2 5-7 11zM12 8a2.2 2.2 0 1 0 .1 0", also: "geography continent multi-region disaster recovery",
    what: "A part of the world, with several zones", why: "A second region survives even the loss of a whole area, and is closer to some of your users.", watch: "Calls between regions take far longer. Set that on the connection." },
  { kind: "network", title: "Network", icon: "M12 3l8 3v6c0 5-3.5 7.5-8 9-4.5-1.5-8-4-8-9V6z", also: "vpc subnet private group team",
    what: "Any group of parts, such as a private network or a team's services", why: "It keeps a large design readable.", watch: "It has no effect of its own, except that you can take all of it down." },
];
export const boxLook = (k: BoxKind) => BOXES.find((b) => b.kind === k)!;
