import { Component, type ReactNode } from "react";
import { download } from "./files";
import { BLANK, useStore } from "./store";

/** If drawing the app fails, the work is still there and can be saved. */
export class Safety extends Component<{ children: ReactNode }, { failed: Error | null }> {
  state = { failed: null as Error | null };
  static getDerivedStateFromError(failed: Error) { return { failed }; }
  render() {
    if (!this.state.failed) return this.props.children;
    const s = useStore.getState();
    const go = (f: () => void) => () => { f(); useStore.setState({ selection: [], result: null }); this.setState({ failed: null }); };
    return (
      <div className="crash" role="alert">
        <h1>Something in the app broke</h1>
        <p>Your design is safe. Save it first, then go back a step or start with an empty board.</p>
        <p className="hint">{this.state.failed.message}</p>
        <div className="pair wrap">
          <button type="button" className="plain" onClick={() => download(s.saved)}>Save the design as a file</button>
          <button type="button" className="plain" disabled={!s.past.length} onClick={go(s.undo)}>Go back a step</button>
          <button type="button" className="plain" onClick={go(() => s.open(BLANK))}>Start with an empty board</button>
        </div>
      </div>
    );
  }
}
