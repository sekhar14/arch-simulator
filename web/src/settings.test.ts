import { expect, it } from "vitest";
import type { Saved } from "./model";
import { example, study, tuned } from "./testkit";

const once = (x: Saved) => study({ ...x, runs: 1 });
it("sends every new setting to the engine under the name it knows", () => {
  // A misspelt name would be ignored without a word.
  const differs = (x: Saved, id: string, key: string, v: unknown) => expect(once(tuned(x, id, { [key]: v })).first, `${id}.${key}`).not.toEqual(once(x).first);
  const region = example("Region failover");
  for (const [k, v] of [["ttl_s", 10], ["lookup_ms", 200], ["resolvers", 5], ["policy", "round_robin"], ["check_every_s", 40], ["fail_after", 1], ["pass_after", 9]] as const) differs(region, "dns", k, v);
  const viral = example("Viral post");
  for (const [k, v] of [["max_copies", 20], ["cold_ms", 900], ["keep_s", 1], ["ready", 50], ["service_ms", 30]] as const) differs(viral, "feed", k, v);
  for (const [k, v] of [["partitions", 2], ["hot", 0.1], ["read_ms", 9], ["write_ms", 30], ["read_limit", 1000], ["write_limit", 5], ["concurrency", 3]] as const) differs(viral, "posts", k, v);
  const shop = { ...example("Online shop"), run: { ...example("Online shop").run, duration_s: 40, warmup_s: 2 } };
  for (const [k, v] of [["partitions", 2], ["consumers", 1], ["work_ms", 20], ["hot", 0.9]] as const) differs(shop, "log", k, v);
}, 60_000);
