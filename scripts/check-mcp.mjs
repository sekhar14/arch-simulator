// Asks a built program to simulate an example, the way a coding agent does.
//   node scripts/check-mcp.mjs <program>
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

const server = spawn(process.argv[2], ["mcp"], { stdio: ["pipe", "pipe", "inherit"] });
server.on("error", (e) => { console.error(e.message); process.exit(1); });
const late = setTimeout(() => { console.error("No answer after 60 seconds."); server.kill(); process.exit(1); }, 60_000);
const lines = createInterface({ input: server.stdout })[Symbol.asyncIterator]();
const send = (m) => server.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...m })}\n`);
async function ask(id, method, params) {
  send({ id, method, params });
  const { value, done } = await lines.next();
  if (done) throw new Error("The program ended without an answer.");
  const m = JSON.parse(value);
  if (m.id !== id || m.error) throw new Error(`Unexpected answer: ${value.slice(0, 300)}`);
  return m.result;
}
await ask(1, "initialize", { protocolVersion: "2025-11-25", capabilities: {}, clientInfo: { name: "check", version: "1" } });
send({ method: "notifications/initialized" });
const design = (await ask(2, "tools/call", { name: "examples", arguments: { name: "Ticket site" } })).structuredContent;
const r = (await ask(3, "tools/call", { name: "simulate", arguments: { design } })).structuredContent;
console.log(`${r.name}: ${(r.success.mean * 100).toFixed(1)}% succeeded, bottleneck: ${r.bottleneck.name}`);
if (r.meets_goal || r.bottleneck.part !== "db") throw new Error("That is not what this example does.");
clearTimeout(late);
server.stdin.end();
