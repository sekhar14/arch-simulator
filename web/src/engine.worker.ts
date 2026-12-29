/** Runs the Rust engine off the page's thread, so the board never freezes. */
interface Engine {
  memory: WebAssembly.Memory;
  engine_alloc(len: number): number;
  engine_free(ptr: number, len: number): void;
  engine_run(ptr: number, len: number): bigint;
}
let ready: Promise<Engine> | null = null;
async function load(url: string): Promise<Engine> {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`The engine could not be loaded (${res.status}).`);
  const { instance } = await WebAssembly.instantiate(await res.arrayBuffer());
  return instance.exports as unknown as Engine;
}

self.onmessage = async (e: MessageEvent<{ url: string; request: string }>) => {
  try {
    const x = await (ready ??= load(e.data.url));
    const input = new TextEncoder().encode(e.data.request);
    const at = x.engine_alloc(input.length);
    new Uint8Array(x.memory.buffer, at, input.length).set(input);
    const packed = BigInt.asUintN(64, x.engine_run(at, input.length));
    const ptr = Number(packed >> 32n);
    const len = Number(packed & 0xffffffffn);
    const answer = JSON.parse(new TextDecoder().decode(new Uint8Array(x.memory.buffer, ptr, len)));
    x.engine_free(ptr, len);
    x.engine_free(at, input.length);
    self.postMessage(answer);
  } catch (err) {
    ready = null;
    self.postMessage({ issues: [{ at: null, message: `The simulation stopped unexpectedly: ${err instanceof Error ? err.message : err}` }] });
  }
};
