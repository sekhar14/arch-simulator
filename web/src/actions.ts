/** What the menus do, in the browser and in the desktop app. */
import { create } from "zustand";
import { copyText, desktop, openDesign, saveText, showReport } from "./desktop";
import { designText, download, fileName, parseSaved, toLink } from "./files";
import type { Saved } from "./model";
import { page } from "./page";
import { report } from "./report";
import { documentOf, fingerprint, testPrint, useStore } from "./store";

const tell = (text: string) => useStore.getState().say(text);
const failed = (e: unknown) => tell(String(e));

/** Reads a design someone chose. Undo brings back the one before. */
export function take(text: string) {
  const { open, say } = useStore.getState();
  try { open(parseSaved(JSON.parse(text))); }
  catch (err) { say(err instanceof SyntaxError ? "This file is not an Arch Simulator design." : (err as Error).message); }
}
/** The files that designs came from or were saved to, by design. */
type DesignFile = { id: number; name: string; as: Saved };
export const useFiles = create<{ all: Record<number, DesignFile> }>(() => ({ all: {} }));
const fileOf = (s: Saved): DesignFile | undefined => useFiles.getState().all[documentOf(s)];
const keep = (s: Saved, file: DesignFile) => useFiles.setState(({ all }) => ({ all: { ...all, [documentOf(s)]: file } }));

export async function openFile() {
  try {
    const file = await openDesign();
    if (!file) return;
    const before = useStore.getState().saved;
    take(file.text);
    const { saved } = useStore.getState();
    if (saved !== before) keep(saved, { id: file.id, name: file.name, as: saved });
  } catch (e) { failed(e); }
}
/** Saves to the file it has, or asks where. */
export async function saveFile(elsewhere = false) {
  const { saved } = useStore.getState();
  if (!desktop) return download(saved);
  const old = fileOf(saved);
  try {
    const file = await saveText(old?.name ?? `${fileName(saved)}.json`, designText(saved), "design", elsewhere ? null : (old?.id ?? null));
    if (!file) return;
    keep(saved, { ...file, as: saved });
    tell(`Saved as ${file.name}.`);
  } catch (e) { failed(e); }
}

export const share = async () => {
  const link = await toLink(useStore.getState().saved, location.href);
  try { await navigator.clipboard.writeText(link); tell("Link copied. The design is inside the link itself."); }
  catch { prompt("Copy this link:", link); }
};
const readable = () => {
  const s = useStore.getState();
  if (!s.result || s.result.print !== fingerprint(s.saved)) { tell("Run the design first, so the report matches it."); return null; }
  return page(s.saved, s.result.study);
};
const asLink = (html: string) => {
  const url = URL.createObjectURL(new Blob([html], { type: "text/html;charset=utf-8" }));
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
  return url;
};
export const openReport = () => {
  const html = readable();
  if (!html) return;
  if (desktop) showReport(html).catch(failed);
  else if (!window.open(asLink(html), "_blank")) tell("The browser blocked the new tab. Save the report as a page instead.");
};
export const saveReport = () => {
  const html = readable();
  if (!html) return;
  const name = `${useStore.getState().saved.name.replace(/[^\p{L}\p{N}]+/gu, "-").replace(/^-|-$/g, "") || "design"}-report.html`;
  if (desktop) return void saveText(name, html, "report", null).then((f) => { if (f) tell(`Saved as ${f.name}.`); }, failed);
  const a = document.createElement("a");
  a.href = asLink(html);
  a.download = name;
  a.click();
};
export const copyReport = async () => {
  const s = useStore.getState();
  if (!s.result || s.result.print !== fingerprint(s.saved)) return tell("Run the design first, so the report matches it.");
  const print = testPrint(s.saved);
  const fresh = <T extends { print: string }>(t?: T) => (t?.print === print ? t : null);
  const text = report(s.saved, s.result.study, fresh(s.tests.limit)?.value ?? null, fresh(s.tests.drill)?.value.rows ?? null, desktop ? null : await toLink(s.saved, location.href));
  try { await copyText(text); tell("Report copied. Paste it into a pull request, a wiki or a document."); }
  catch { tell(desktop ? "Copying did not work." : "The browser did not allow copying."); }
};
