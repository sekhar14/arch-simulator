import * as native from "./desktop";
import type { Saved } from "./model";
import type { Answer } from "./results";

interface Task { request: string; done(a: Answer | null): void }

/** A list of simulations and a few hands to work through it. */
class Crew {
  private waiting: Task[] = [];
  private busy = new Map<Task, () => void>();
  private idle: Worker[] = [];
  constructor(readonly size: number) {}

  /** Resolves to null when stopped. */
  ask(saved: Saved, traces = false): Promise<Answer | null> {
    return new Promise((done) => {
      this.waiting.push({ request: JSON.stringify({ design: saved.design, run: saved.run, runs: saved.runs, traces }), done });
      this.next();
    });
  }
  stop() {
    const busy = [...this.busy];
    const waiting = this.waiting;
    this.busy.clear();
    this.waiting = [];
    for (const [t, stop] of busy) { stop(); t.done(null); }
    for (const t of waiting) t.done(null);
  }
  private next() {
    while (this.waiting.length && this.busy.size < this.size) {
      const task = this.waiting.shift()!;
      const end = (a: Answer | null) => {
        if (!this.busy.delete(task)) return;
        task.done(a);
        this.next();
      };
      if (native.desktop) {
        const { answer, stop } = native.simulate(task.request);
        this.busy.set(task, stop);
        void answer.then(end);
      } else this.busy.set(task, this.inWorker(task.request, end));
    }
  }
  /** Returns how to stop it: in a browser the engine cannot be interrupted, so its worker is given up. */
  private inWorker(request: string, end: (a: Answer) => void): () => void {
    const w = this.idle.pop() ?? new Worker(new URL("./engine.worker.ts", import.meta.url), { type: "module" });
    w.onmessage = (e: MessageEvent<Answer>) => { this.idle.push(w); end(e.data); };
    w.onerror = () => { w.terminate(); end({ issues: [{ at: null, message: "The simulation engine could not start in this browser." }] }); };
    w.postMessage({ url: new URL("engine.wasm", document.baseURI).href, request });
    return () => w.terminate();
  }
}

const cores = typeof navigator === "undefined" ? 2 : (navigator.hardwareConcurrency ?? 2);
export const runner = new Crew(1);
/** Leaves a core for the page itself. The native engine spreads the repeats of one design over cores by itself. */
export const helpers = new Crew(Math.max(1, native.desktop ? Math.min(6, Math.floor(cores / 3)) : Math.min(4, cores - 1)));
