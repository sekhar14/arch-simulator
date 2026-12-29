/** Planned failures, in words. */
import type { Fault } from "./model";

const pct = (v: number) => `${+(v * 100).toFixed(1)}%`;
export function faultText(f: Fault): string {
  switch (f.effect) {
    case "crash": return "goes down";
    case "slow": return `gets ${f.factor} times slower`;
    case "errors": return `answers ${pct(f.rate)} of requests with an error`;
    case "lose": return `loses ${pct(f.share)} of its instances`;
    case "primary": return "loses its primary";
    case "machines": return f.count === 1 ? "loses a machine" : `loses ${f.count} machines`;
    case "release": return f.errors > 0 ? `gets a bad release that fails ${pct(f.errors)} of requests` : "gets a new release";
    case "cut": return "is cut";
    case "delay": return `takes ${f.ms} ms longer each way`;
  }
}
/** And when it is over. */
export function faultOver(f: Fault): string | null {
  switch (f.effect) {
    case "crash": return "is back";
    case "slow": case "delay": return "is as fast as before";
    case "errors": return "stops failing";
    case "lose": return "has its instances back";
    case "primary": return "has its old primary back";
    case "machines": return "has its machines back";
    case "cut": return "works again";
    case "release": return null;
  }
}
