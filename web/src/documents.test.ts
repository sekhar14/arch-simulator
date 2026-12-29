import { describe, expect, it } from "vitest";
import { documentOf, EXAMPLES, useStore } from "./store";

/** Saving writes to the file of the design on the screen, never of another. */
describe("which design is on the screen", () => {
  const here = () => documentOf(useStore.getState().saved);
  const rename = (name: string) => useStore.getState().edit((s) => ({ ...s, name }));
  it("stays the same while editing and changes on opening", () => {
    const s = useStore.getState();
    s.open(EXAMPLES[0]);
    const first = here();
    rename("changed");
    expect(here()).toBe(first);
    s.open(EXAMPLES[1]);
    const second = here();
    expect(second).not.toBe(first);
    rename("also changed");
    s.undo();
    expect(here()).toBe(second);
    s.undo();
    expect([here(), useStore.getState().saved.name]).toEqual([first, "changed"]);
    s.redo();
    expect(here()).toBe(second);
  });
  it("counts the same example opened twice as two designs", () => {
    const s = useStore.getState();
    s.open(EXAMPLES[0]);
    const first = here();
    s.open(EXAMPLES[0]);
    expect(here()).not.toBe(first);
    s.undo();
    expect(here()).toBe(first);
  });
});
