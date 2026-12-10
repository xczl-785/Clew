// Actual BrowserPreviews and BrowserControl in a hidden, isolated Electron main.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { mkdtemp, rm } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const slot = await mkdtemp(
  path.join(process.env.CLEW_QA_TMPDIR, "native-open-budget-"),
);
const entry = path.join(slot, "open-budget.cjs");
try {
  await build({
    stdin: {
      loader: "ts",
      resolveDir: desktop,
      contents: `
import { app, BrowserWindow, webContents } from "electron";
import { createServer } from "node:http";
import assert from "node:assert/strict";
import { BrowserPreviews } from "./src/main/browser-preview.ts";
import { DesktopTaskSource } from "./src/main/desktop-task-source.ts";
import { agentReadingAddress } from "./src/main/browser-preview-url.ts";

const hits: [string, string][] = [];
const server = createServer((req, res) => {
  if (req.url?.startsWith("/page-")) hits.push([req.method!, req.url]);
  res.setHeader("Content-Type","text/html; charset=utf-8");
  res.end("<title>Budget fixture</title><main id='body'>Local fixture " + req.url + "</main>");
});
const p = new BrowserPreviews();
let owner: BrowserWindow | undefined;
(async () => {
  await app.whenReady();
  assert.equal(app.getPath("userData"), process.env.CLEW_QA_NATIVE_USER_DATA);
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const origin = "http://127.0.0.1:" + (server.address() as {port:number}).port;
  owner = new BrowserWindow({ show:false, webPreferences:{ sandbox:true } });
  const document = 1, project = "fixture", scope = "source", connection = "desktop", input = "manual";
  const turn = { thread: "thread", session: "writer", turn: 1 };
  const status: Array<{stopToken:string} | null> = [];
  p.control.setStatusListener((state) => status.push(state));
  assert(p.control.beginTurn(new DesktopTaskSource(connection,project,scope,input,turn.thread), []));
  const open = async (n: number, hash = "") => {
    const address = agentReadingAddress(origin + "/page-" + n + hash)!;
    const grant = p.control.reserveOpen(connection,input,turn,address.url);
    if ("problem" in grant) return grant;
    return p.openForTask(owner!, document, address, grant, () => true);
  };
  const waitReady = async (id: string, n: number) => {
    for (let i = 0; i < 120; i++) {
      const state = p.workspaceState(document, project, scope, id);
      if (!state?.loading && state?.url === origin + "/page-" + n && status.at(-1) === null)
        return;
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
    throw Error("No real native GET became ready: " + n);
  };
  const opened: string[] = [];
  for (let n = 1; n <= 4; n++) {
    const fresh = await open(n);
    assert(fresh && "id" in fresh, JSON.stringify(fresh));
    assert.equal(fresh.reused, false, JSON.stringify(fresh));
    opened.push(fresh.id);
    await waitReady(fresh.id, n);
    if (n === 1) {
      for (let again = 0; again < 6; again++) {
        const exact = await open(1);
        assert(exact && "id" in exact, JSON.stringify(exact));
        assert.equal(exact.reused, true);
        assert.equal(exact.id, fresh.id);
      }
      assert.deepEqual(hits, [["GET", "/page-1"]]);
    }
  }
  const nativeBefore = webContents.getAllWebContents().length;
  assert.deepEqual(await open(5), {problem:"browser_open_limit"});
  const anchor = await open(1, "#body");
  assert(anchor && "id" in anchor);
  assert.equal(anchor.id, opened[0]);
  assert.equal(anchor.reused, true);
  assert.equal(anchor.state.url, origin + "/page-1#body");
  for (let again = 0; again < 8; again++) {
    const n = 1 + again % 4;
    const exact = await open(n);
    assert(exact && "id" in exact, JSON.stringify(exact));
    assert.equal(exact.id, opened[n - 1]);
    assert.equal(exact.reused, true);
  }
  assert.equal(webContents.getAllWebContents().length, nativeBefore);
  assert.deepEqual(hits, [1, 2, 3, 4].map((n)=>["GET", "/page-" + n]));
  const active = status.findLast(Boolean);
  assert(active);
  p.control.stop(active.stopToken);
  assert.deepEqual(await open(1), {problem:"browser_stopped"});
  assert.equal(owner.isVisible(), false);
  console.log("PASS native workspace browser budget: four real GET/Guests, no final GET/Guest, exact URL and anchor reuse at cap, Stop kept");
})().catch(e=>{ console.error(e); process.exitCode=1; }).finally(async()=>{
  p.drain(); owner?.destroy(); server.closeAllConnections();
  await new Promise<void>(r=>server.close(()=>r()));
  app.exit(process.exitCode??0);
});
`,
    },
    bundle: true,
    platform: "node",
    format: "cjs",
    external: ["electron"],
    outfile: entry,
  });
  const electron = createRequire(import.meta.url)("electron");
  const userData = path.join(slot, "app-state");
  const child = spawn(electron, [entry, "--user-data-dir=" + userData], {
    env: {
      PATH: process.env.PATH,
      ...(process.env.SystemRoot ? { SystemRoot: process.env.SystemRoot } : {}),
      HOME: slot,
      USERPROFILE: slot,
      TMPDIR: slot,
      CLEW_QA_NATIVE_USER_DATA: userData,
    },
    stdio: "inherit",
  });
  const timer = setTimeout(() => child.kill(), 15000);
  try {
    const status = await new Promise((resolve, reject) => {
      child.once("error", reject);
      child.once("exit", resolve);
    });
    assert.equal(status, 0);
  } finally {
    clearTimeout(timer);
  }
} finally {
  await rm(slot, { recursive: true, force: true });
}
