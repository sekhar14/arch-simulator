/** Shared by the tests: the real engine, called directly. */
import { readFileSync } from "node:fs";
import type { Saved } from "./model";
import type { Answer, Study } from "./results";
import { EXAMPLES, useStore } from "./store";
import type { Ask } from "./tests";

export const wasm = new WebAssembly.Module(readFileSync("public/engine.wasm"));
export function run(saved: Saved): Answer {
  const x = new WebAssembly.Instance(wasm).exports as any;
  const input = new TextEncoder().encode(JSON.stringify({ design: saved.design, run: saved.run, runs: saved.runs }));
  const at = x.engine_alloc(input.length);
  new Uint8Array(x.memory.buffer, at, input.length).set(input);
  const p = BigInt.asUintN(64, x.engine_run(at, input.length));
  return JSON.parse(new TextDecoder().decode(new Uint8Array(x.memory.buffer, Number(p >> 32n), Number(p & 0xffffffffn))));
}
export const study = (s: Saved): Study => { const a = run(s); if ("issues" in a) throw new Error(JSON.stringify(a.issues)); return a.study; };
export const example = (n: string) => EXAMPLES.find((x) => x.name === n)!;
export const s = () => useStore.getState();

export const ask: Ask = async (x) => study(x);
export const quiet = () => {};
/** Any part, changed. */
export const tuned = (x: Saved, id: string, config: Record<string, unknown>): Saved => ({ ...x, design: { ...x.design, nodes: x.design.nodes.map((n) => (n.id === id ? { ...n, config: { ...n.config, ...config } as typeof n.config } : n)) } });
