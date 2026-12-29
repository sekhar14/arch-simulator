// Proves the browser build and the native build agree byte for byte.
// Usage: node scripts/check-wasm.mjs <folder with <example>.native.json files>
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

const dir = process.argv[2];
const { instance } = await WebAssembly.instantiate(readFileSync("web/public/engine.wasm"));
const { memory, engine_alloc: alloc, engine_free: free, engine_run: run } = instance.exports;
let bad = 0;
for (const f of readdirSync("examples").filter((f) => f.endsWith(".json"))) {
  const saved = JSON.parse(readFileSync(join("examples", f), "utf8"));
  const input = new TextEncoder().encode(JSON.stringify({ design: saved.design, run: saved.run, runs: 3 }));
  const at = alloc(input.length);
  new Uint8Array(memory.buffer, at, input.length).set(input);
  const t = performance.now();
  const packed = BigInt.asUintN(64, run(at, input.length));
  const took = performance.now() - t;
  const [ptr, len] = [Number(packed >> 32n), Number(packed & 0xffffffffn)];
  const out = new TextDecoder().decode(new Uint8Array(memory.buffer, ptr, len));
  free(ptr, len);
  free(at, input.length);
  const native = readFileSync(join(dir, f.replace(".json", ".native.json")), "utf8").trim();
  const same = out === `{"study":${native}}`;
  const events = JSON.parse(out).study.first.events;
  bad += !same;
  console.log(`${same ? "identical" : "DIFFERENT"}  ${f.padEnd(26)} ${events} events a run, 3 runs in ${took.toFixed(0)} ms`);
}
process.exit(bad ? 1 : 0);
