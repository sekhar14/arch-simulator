import { changes, sameCrowd } from "./changes";
import { costOf, money } from "./costs";
import { ms, percent, shown, verdict } from "./results";
import { fingerprint, useStore, type Version } from "./store";

export function Versions() {
  const versions = useStore((s) => s.versions);
  const result = useStore((s) => s.result)!;
  const { keep, open, setVersions, say } = useStore.getState();
  const v = verdict(result.saved, result.study);
  const kept = versions.some((x) => fingerprint(x.saved) === result.print);
  const priced = versions.some((x) => x.month != null) || costOf(result.saved, null);
  const now: Version = { id: "", name: "Last run", saved: result.saved, study: result.study, verdict: v, month: costOf(result.saved, result.study.first)?.month ?? null };
  const rows = [...versions, ...(kept ? [] : [now])];
  const first = rows[0];
  return (
    <div className="table">
      <table>
        <thead><tr><th>Version</th><th className="left">Result</th><th>Succeeded</th><th>99% within</th>{priced && <th>Cost per month</th>}<th className="left">Changed from the one above</th><th /></tr></thead>
        <tbody>
          {rows.map((r, i) => {
            const diff = i ? changes(rows[i - 1].saved, r.saved) : [];
            return (
              <tr key={r.id}>
                <th scope="row">{r.id ? <input className="version-name" aria-label="Version name" maxLength={40} value={r.name} onChange={(e) => setVersions((all) => all.map((x) => (x.id === r.id ? { ...x, name: e.target.value } : x)))} /> : r.name}</th>
                <td className={`left ${r.verdict.state === "breaks" ? "bad" : r.verdict.state === "holds" ? "good" : ""}`}>{r.verdict.title}{i > 0 && !sameCrowd(first.saved, r.saved) && <small className="hint"> Different traffic or faults, so do not compare directly.</small>}</td>
                <td>{percent(shown(r.study).success?.mean ?? 0)}</td>
                <td>{ms(shown(r.study).p99?.mean)}</td>
                {priced && <td>{r.month == null ? "no prices" : money(r.month, r.saved.currency)}</td>}
                <td className="left" title={diff.join("\n")}>{diff.slice(0, 3).join(". ")}{diff.length > 3 ? `, and ${diff.length - 3} more` : ""}</td>
                <td>{r.id
                  ? <><button type="button" className="link" onClick={() => { open(r.saved); say(`Opened "${r.name}". Undo brings back what you had.`); }}>Open</button> <button type="button" className="link" onClick={() => setVersions((all) => all.filter((x) => x.id !== r.id))}>Remove</button></>
                  : <button type="button" className="plain" onClick={keep}>Keep this version</button>}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <p className="hint">{kept ? "The last run is already kept. " : ""}Versions stay in this browser. Save a file to share one.{rows.some((r) => r.study.sources?.length) && " With several groups of users, the figures are for the one that fares worst."}</p>
    </div>
  );
}
