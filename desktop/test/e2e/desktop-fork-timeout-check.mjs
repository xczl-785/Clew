import assert from "node:assert/strict";
import { build } from "esbuild";
import { writeFile, mkdir } from "node:fs/promises";
import { pathToFileURL, fileURLToPath } from "node:url";
import path from "node:path";
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const output = path.join(process.env.CLEW_QA_TMPDIR, "fork-transport.mjs");
await mkdir(process.env.CLEW_QA_TMPDIR, { recursive: true });
await build({
  entryPoints: [
    fileURLToPath(new URL("../../src/main/transport.ts", import.meta.url)),
  ],
  bundle: true,
  platform: "node",
  format: "esm",
  outfile: output,
});
const { Peer } = await import(pathToFileURL(output).href);
const source = `
 const readline=require('node:readline');
 readline.createInterface({input:process.stdin}).on('line', line=>{
  const {id,command}=JSON.parse(line);
  const reply=()=>process.stdout.write(JSON.stringify({kind:'response',id,result:{Ok:{method:command.method}}})+'\\n');
  if(command.method==='fork_conversation') setTimeout(reply,180);
  else { reply(); if(command.method==='close') process.exit(0); }
 });`;
const notices = [];
const p = new Peer(process.execPath, ["-e", source], process.cwd(), (f) =>
  notices.push(f),
);
try {
  await assert.rejects(
    p.askFork({ method: "fork_conversation" }, 20),
    /fork_result_unknown/,
  );
  await assert.rejects(
    p.askFork({ method: "fork_points" }, 20),
    /fork_request_in_progress/,
  );
  assert.deepEqual(await p.ask({ method: "interrupt" }), {
    method: "interrupt",
  });
  assert.deepEqual(await p.ask({ method: "hello_identity" }), {
    method: "hello_identity",
  });
  await new Promise((r) => setTimeout(r, 250));
  assert.equal(notices.length, 0, "late receipt must not disconnect source");
  assert.deepEqual(await p.askFork({ method: "fork_points" }), {
    method: "fork_points",
  });
  console.log(
    "fork uncertain timeout is bounded; normal Stop and late response preserved",
  );
} finally {
  await p.close();
}
