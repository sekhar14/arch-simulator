import { readFileSync, writeFileSync } from "node:fs";
import { expect, it } from "vitest";
import { LOOKS } from "./library";

/** Coding agents get the same ready-made parts as people do. After changing
 *  library.ts, run this with UPDATE=1 to write the copy again. */
it("describes the parts to coding agents as the app does", () => {
  const file = "../crates/mcp/src/parts.json";
  const parts = LOOKS.map(({ id, kind, title, also, watch, guess, config }) => ({ look: id, kind, title, also, watch, guess, config }));
  const text = `[\n${parts.map((p) => `  ${JSON.stringify(p)}`).join(",\n")}\n]\n`;
  if (process.env.UPDATE) writeFileSync(file, text);
  expect(readFileSync(file, "utf8")).toBe(text);
});
