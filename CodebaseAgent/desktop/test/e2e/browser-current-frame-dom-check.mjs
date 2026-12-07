// Run the actual isolated-world program source over real DOM in headless Chromium.
// This deliberately does not claim native Guest presentation or pixel transport.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";

const { outputFiles } = await build({
  entryPoints: ["src/main/browser-control-dom.ts"],
  bundle: true,
  write: false,
  platform: "node",
  format: "cjs",
});
const module = { exports: {} };
new Function("module", "exports", outputFiles[0].text)(module, module.exports);
const { runBrowserProgram } = module.exports;
const browser = await chromium.launch({
  headless: true,
  executablePath: process.env.CBA_QA_CHROMIUM_HEADLESS_SHELL,
});
const origin = "http://127.0.0.1:50887";
try {
  const page = await browser.newPage();
  let body;
  // Pure synthetic document: every request is satisfied locally by the harness.
  await page.route("**/*", (route) =>
    route.fulfill({ contentType: "text/html", body: "<!doctype html>" + body }),
  );
  const contents = {
    executeJavaScriptInIsolatedWorld: (_world, [{ code }]) =>
      page.evaluate((source) => (0, eval)(source), code),
  };
  const args = {
    token: "test",
    origin,
    zone: "local",
    referenceStart: 1,
    action: { action: "screenshot" },
    visible: false,
  };
  const program = (kind, zone) =>
    runBrowserProgram(contents, { ...args, kind, zone });
  const open = async (markup, pathname = "/preview") => {
    body = markup;
    await page.goto(origin + pathname);
  };
  for (const zone of ["local", "public"]) {
    await open(`<main><button>Change frame</button><canvas width="48" height="48"></canvas>
      <input type=range aria-label="Animation frame" value=11 min=0 max=120>
      <select aria-label="Camera"><option>Top</option><option>Side</option></select></main>`);
    assert.deepEqual(await program("check", zone), { status: "ready" }, zone);
    // Painting a new canvas frame should not be treated as page navigation.
    await page.evaluate(() => {
      const ctx = document.querySelector("canvas").getContext("2d");
      ctx.fillStyle = "rgb(240,0,0)";
      ctx.fillRect(14, 12, 11, 13);
    });
    assert.deepEqual(await program("perform", zone), { status: "ready" }, zone);
    assert.equal((await program("check", zone)).status, "ready");
    await page.evaluate(() =>
      document.body.append(document.createTextNode("changed")),
    );
    assert.equal((await program("perform", zone)).status, "page_changed");
  }

  for (const [markup, reason] of [
    [
      '<select autocomplete="CC-EXP-YEAR"><option>2030</option></select>',
      "editable_or_sensitive_surface",
    ],
    ['<input type="password">', "editable_or_sensitive_surface"],
    ['<input type="text" value="synthetic">', "editable_or_sensitive_surface"],
    [
      '<select name="password"><option>Test</option></select>',
      "editable_or_sensitive_surface",
    ],
    [
      '<input type="range" aria-label="API key">',
      "editable_or_sensitive_surface",
    ],
    ['<form><input type="range"></form>', "editable_or_sensitive_surface"],
    ["<textarea></textarea>", "editable_or_sensitive_surface"],
    ["<div contenteditable></div>", "editable_or_sensitive_surface"],
    [
      '<iframe srcdoc="<p>Independent document</p>"></iframe>',
      "embedded_or_media_surface",
    ],
    ["<video></video>", "embedded_or_media_surface"],
  ]) {
    await open("<canvas></canvas>" + markup);
    assert.deepEqual(await program("check", "local"), {
      status: "restricted_page",
      reason,
    });
  }

  await open("<canvas></canvas>", "/billing");
  assert.equal((await program("check", "local")).status, "restricted_page");
  console.log(
    "PASS screenshot DOM screening: ordinary canvas/range/select, navigation/mutation and sensitive/embedded surfaces",
  );
} finally {
  await browser.close();
}
