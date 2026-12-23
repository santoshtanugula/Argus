import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
const exe = process.argv[2], id = "com.contoso.argus773", wait = (ms) => new Promise((r) => setTimeout(r, ms));
for (const root of [process.env.APPDATA, process.env.LOCALAPPDATA]) {
  mkdirSync(join(root, id), { recursive: true });
  writeFileSync(join(root, id, "settings.json"), JSON.stringify({ aiAccess: true }));
}
const app = spawn(exe, ["--identifier", id], { stdio: "ignore" });
app.on("exit", (c) => console.log("argus exited", c));
const start = Date.now();
await wait(15000);
// Its memory grows by 40 MiB every 5 seconds, then it ends.
const grow = spawn(process.execPath, ["-e", "const k=[];let n=0;setInterval(()=>{k.push(Buffer.alloc(40<<20,1));if(++n==12)setTimeout(()=>process.exit(),4000)},5000)"], { stdio: "ignore" });
console.log("growing pid", grow.pid);
await new Promise((r) => grow.on("exit", r));
console.log("growing process ended"); await wait(20000);
const mcp = spawn(exe, ["--mcp", "--identifier", id], { stdio: ["pipe", "pipe", "inherit"] });
const pending = new Map(); let next = 0;
createInterface({ input: mcp.stdout }).on("line", (l) => { const m = JSON.parse(l); pending.get(m.id)?.(m); });
const call = (method, params) => new Promise((ok, no) => { const n = ++next; pending.set(n, ok); setTimeout(() => no(new Error("timeout " + method)), 20000); mcp.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: n, method, params }) + "\n"); });
const tool = async (name, args) => { const t = Date.now(); const r = await call("tools/call", { name, arguments: args }); console.log("\n##", name, JSON.stringify(args), (Date.now() - t) + "ms", "\n" + r.result?.content?.[0]?.text); return r.result; };
let bad = 0; const check = (ok, what) => { console.log(ok ? "PASS" : "FAIL", what); if (!ok) bad = 1; };
await call("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "test", version: "1" } });
const tools = (await call("tools/list", {})).result.tools.map((t) => t.name);
check(tools.includes("get_process_history"), "tool listed");
const from = new Date(start).toISOString();
const r = await tool("get_process_history", { pid: grow.pid, from, points: 24, metrics: ["memory", "cpu", "disk", "network", "gpu"] });
const a = JSON.parse(r.content[0].text), m = a.processes[0].series.memoryMiB.filter((v) => v !== null);
check(m.length >= 6 && m.at(-1) > m[0] + 200, "memory growth is visible");
check(m.every((v, i) => !i || v >= m[i - 1] - 5), "memory never falls");
check(a.processes[0].series.memoryMiB.at(-1) === null, "null after it ended");
await tool("get_process_history", { pid: app.pid, from, points: 6 });
check((await tool("get_process_history", { pid: 999999, from })).isError === true, "unknown pid is refused");
check((await tool("get_process_history", { pid: app.pid, metrics: ["heat"] })).isError === true, "unknown metric is refused");
await tool("get_history_processes", { from, sortBy: "memory", limit: 3 });
mcp.kill(); app.kill(); process.exit(bad);
