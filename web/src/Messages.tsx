import { useEffect } from "react";
import { useStore } from "./store";

export function Messages() {
  const issues = useStore((s) => s.issues);
  const notice = useStore((s) => s.notice);
  const { select, say } = useStore.getState();
  useEffect(() => {
    if (!notice) return;
    const t = setTimeout(() => say(null), 6000);
    return () => clearTimeout(t);
  }, [notice, say]);
  return (
    <div className="messages" role="status">
      {issues.length > 0 && (
        <div className="issues">
          <strong>This cannot run yet</strong>
          <ul>{issues.slice(0, 5).map((i, n) => <li key={n}>{i.message}{i.at && <> <button type="button" className="link" onClick={() => select([i.at!])}>Show</button></>}</li>)}</ul>
        </div>
      )}
      {notice && <div className="notice">{notice}<button type="button" className="link" onClick={() => say(null)}>Close</button></div>}
    </div>
  );
}
