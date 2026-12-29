/** What the desktop app does through its Rust side (crates/app). In a browser
 *  `desktop` is false and none of this is used. */
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Answer } from "./results";

export const desktop = isTauri();

// Numbers stay unique when the page is loaded again while something runs.
let next = Math.floor(Math.random() * 2 ** 31);

/** Runs the engine natively. Null when it was stopped. */
export function simulate(request: string): { answer: Promise<Answer | null>; stop(): void } {
  const id = next++;
  const answer = invoke<ArrayBuffer>("simulate", { id, request })
    .then((bytes) => (bytes.byteLength ? (JSON.parse(new TextDecoder().decode(bytes)) as Answer) : null))
    .catch((e): Answer => ({ issues: [{ at: null, message: `The simulation did not finish: ${e}` }] }));
  return { answer, stop: () => void invoke("stop", { ids: [id] }) };
}

/** These open a window of the system. Null means it was closed. A file keeps the
 *  number it got, and saving with that number writes to it without asking. */
export const openDesign = () => invoke<{ id: number; name: string; text: string } | null>("open_design");
export const saveText = (name: string, text: string, format: "design" | "report", id: number | null) => invoke<{ id: number; name: string } | null>("save", { name, text, format, id });
export const showReport = (html: string) => invoke<void>("show_report", { html });
export const copyText = (text: string) => (desktop ? invoke<void>("copy", { text }) : navigator.clipboard.writeText(text));

/** The menu bar and right-click menus belong to the system too. */
export type MenuState = { title: string; undo: boolean; redo: boolean; selected: boolean; running: boolean; report: boolean; parts: boolean; settings: boolean; results: boolean };
export const setMenu = (state: MenuState) => invoke<void>("menu_state", { state });
export const setExamples = (names: string[]) => invoke<void>("menu_examples", { names });
export const showContext = (part: boolean) => invoke<void>("context_menu", { part });
export const onMenu = (act: (id: string) => void) => listen<string>("menu", (e) => act(e.payload));
