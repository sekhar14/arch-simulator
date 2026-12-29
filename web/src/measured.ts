/** Turns real measurements into settings. */

/** log of the gamma function: Lanczos approximation, g = 7, 9 terms. */
export function lnGamma(x: number): number {
  const c = [0.99999999999980993, 676.5203681218851, -1259.1392167224028, 771.32342877765313, -176.61502916214059, 12.507343278686905, -0.13857109526572012, 9.9843695780195716e-6, 1.5056327351493116e-7];
  if (x < 0.5) return Math.log(Math.PI / Math.sin(Math.PI * x)) - lnGamma(1 - x);
  x -= 1;
  let a = c[0];
  for (let i = 1; i < 9; i++) a += c[i] / (x + i);
  const t = x + 7.5;
  return 0.5 * Math.log(2 * Math.PI) + (x + 0.5) * Math.log(t) - t + Math.log(a);
}

/** Share of a gamma distribution with shape k and scale 1 that lies below x. */
export function gammaBelow(k: number, x: number): number {
  if (x <= 0) return 0;
  const front = Math.exp(k * Math.log(x) - x - lnGamma(k));
  if (x < k + 1) {
    let term = 1 / k;
    let sum = term;
    for (let n = 1; n < 10_000 && term > sum * 1e-15; n++) { term *= x / (k + n); sum += term; }
    return front * sum;
  }
  // Continued fraction for the part above x, by Lentz's method.
  let b = x + 1 - k;
  let c = 1e300;
  let d = 1 / b;
  let h = d;
  for (let i = 1; i < 10_000; i++) {
    const an = -i * (i - k);
    b += 2;
    d = 1 / (an * d + b || 1e-300);
    c = b + an / c || 1e-300;
    h *= d * c;
    if (Math.abs(d * c - 1) < 1e-15) break;
  }
  return 1 - front * h;
}
export function gammaAt(k: number, share: number): number {
  let [lo, hi] = [0, Math.max(1, k)];
  while (gammaBelow(k, hi) < share) hi *= 2;
  for (let i = 0; i < 200 && hi - lo > hi * 1e-13; i++) { const m = (lo + hi) / 2; if (gammaBelow(k, m) < share) lo = m; else hi = m; }
  return (lo + hi) / 2;
}

export interface Fit { mean: number; cv: number }

/** The gamma distribution (the engine's) with this median and 99th percentile. */
export function fitPercentiles(p50: number, p99: number): Fit | string {
  if (!(p50 > 0) || !(p99 >= p50)) return "The 99% value must be at least the median, and both above 0";
  if (p99 / p50 < 1.005) return { mean: p50, cv: 0 };
  const ratio = (cv: number) => { const k = 1 / (cv * cv); return gammaAt(k, 0.99) / gammaAt(k, 0.5); };
  let [lo, hi] = [0.001, 4];
  if (ratio(hi) < p99 / p50) return "The slowest answers are too far from the median for one part. Split it into a fast and a slow path";
  for (let i = 0; i < 60; i++) { const m = (lo + hi) / 2; if (ratio(m) < p99 / p50) lo = m; else hi = m; }
  const k = 1 / (lo * lo);
  return { mean: (p50 / gammaAt(k, 0.5)) * k, cv: +lo.toFixed(3) };
}

/** Plain list of durations in ms. */
export function fitSamples(text: string): Fit | string {
  const v = text.split(/[\s,;]+/).filter(Boolean).map(Number);
  if (v.length < 20) return "Paste at least 20 times, in ms";
  if (v.some((x) => !Number.isFinite(x) || x < 0)) return "Only numbers, in ms, please";
  const mean = v.reduce((a, b) => a + b, 0) / v.length;
  if (mean === 0) return "All of these are 0";
  const sd = Math.sqrt(v.reduce((a, b) => a + (b - mean) ** 2, 0) / (v.length - 1));
  return { mean, cv: +Math.min(10, sd / mean).toFixed(3) };
}

/** "time, requests per second" on each line. Times are seconds or dates. */
export function readTraffic(text: string): [number, number][] | string {
  const rows: [number, number][] = [];
  const lines = text.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
  for (const [i, line] of lines.entries()) {
    const cells = line.split(/[,;\t]/).map((c) => c.trim().replace(/^"|"$/g, ""));
    const at = cells[0] !== "" && Number.isFinite(Number(cells[0])) ? Number(cells[0]) : /\d{4}-\d\d-\d\d|\d:\d\d/.test(cells[0]) ? Date.parse(cells[0]) / 1000 : NaN;
    const rate = cells[1] ? Number(cells[1]) : NaN;
    if (Number.isFinite(at) && Number.isFinite(rate) && rate >= 0) rows.push([at, rate]);
    else if (i > 0) return `Line ${i + 1} is not "time, requests per second"`;
  }
  if (rows.length < 2) return 'Paste at least two lines like "0, 120"';
  if (rows.length > 2000) return "Use at most 2,000 lines. One a minute is plenty";
  rows.sort((a, b) => a[0] - b[0]);
  // Milliseconds since 1970 are common in exports.
  const unit = rows[0][0] > 1e11 ? 1000 : 1;
  const out = rows.map(([t, r]): [number, number] => [+((t - rows[0][0]) / unit).toFixed(3), r]);
  if (out.some((p, i) => i > 0 && p[0] <= out[i - 1][0])) return "Two lines have the same time";
  if (out[out.length - 1][0] > 86_400) return "Use at most one day of traffic";
  return out;
}
