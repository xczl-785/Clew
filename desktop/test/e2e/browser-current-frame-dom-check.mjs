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
  executablePath: process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL,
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
  await open(`<label>Timeline <input type="range" value="10" min="0" max="40" step=".5"></label>
    <label>Camera <select><option value="same">Top</option><option value="same">Side</option>
       <option disabled>Oblique</option></select></label>
    <label>Private selection <select name="access_token"><option>Hidden</option></select></label>
    <button>Ordinary button</button><output></output>
    <script>document.querySelector("input").addEventListener("input", e=>{
      document.querySelector("output").textContent='Frame '+e.target.value;
    });
    document.querySelector("select").addEventListener("change", e=>{
      document.querySelector("output").textContent='View '+e.target.selectedOptions[0].label;
    });</script>`);
  const action = (kind, action, zone = "local") =>
    runBrowserProgram(contents, { ...args, kind, zone, action });
  const scan = async () =>
    (await action("perform", { action: "observe" })).controls;
  const slider = (await scan()).find((item) => item.role === "slider");
  assert(slider, "ordinary range slider was not observed");
  assert.deepEqual(slider.range, { value: 10, min: 0, max: 40, step: 0.5 });
  const invalid = {
    action: "set_range",
    reference: slider.reference,
    value: 13.3,
  };
  assert.equal((await action("check", invalid)).status, "invalid_range_value");
  assert.equal(await page.locator("input").inputValue(), "10");
  const valid = { ...invalid, value: 13.5 };
  assert.equal((await action("check", valid)).status, "ready");
  assert.equal((await action("perform", valid)).status, "action_issued");
  assert.equal(await page.locator("output").textContent(), "Frame 13.5");
  const next = (await scan()).find((item) => item.role === "slider");
  assert.equal(next.range.value, 13.5);
  const choice = (await scan()).find((item) => item.role === "combobox");
  assert.deepEqual(choice.options, [
    { index: 0, label: "Top", selected: true },
    { index: 1, label: "Side", selected: false },
  ]);
  assert.equal(
    (await scan()).filter((item) => item.role === "combobox").length,
    1,
  );
  assert.equal(
    (
      await action("check", {
        action: "select_option",
        reference: choice.reference,
        index: 2,
      })
    ).status,
    "unknown_option",
  );
  const select = {
    action: "select_option",
    reference: choice.reference,
    index: 1,
  };
  assert.equal((await action("check", select)).status, "ready");
  assert.equal((await action("perform", select)).status, "action_issued");
  assert.equal(await page.locator("output").textContent(), "View Side");
  const changed = (await scan()).find((item) => item.role === "combobox");
  assert.equal(changed.options[1].selected, true);
  await page
    .locator("option")
    .first()
    .evaluate((e) => (e.label = "Changed title"));
  assert.equal(
    (
      await action("check", {
        ...select,
        reference: changed.reference,
        index: 0,
      })
    ).status,
    "stale_reference",
  );
  const publicScan = await action("perform", { action: "observe" }, "public");
  assert(
    !publicScan.controls.some((item) =>
      ["slider", "combobox"].includes(item.role),
    ),
  );
  assert.equal(
    (await action("check", valid, "public")).status,
    "public_read_only",
  );
  console.log(
    "PASS native range/select DOM semantics: numeric bounds, equal raw options, exact action, readback, stale identity and public read-only",
  );
  await open(`<canvas aria-label="Orbit view" style="display:block;width:240px;height:160px"></canvas>
    <button>Other control</button><output>Initial camera</output><script>
    document.querySelector("canvas").addEventListener("wheel",e=>{
      document.querySelector("output").textContent = "Zoom "+e.deltaY+" @ "+e.clientX+","+e.clientY;
    });
    </script>`);
  const canvas = (await scan()).find((item) => item.role === "canvas");
  assert(canvas, "interactive Canvas was not observed");
  const zoom = {
    action: "canvas_wheel",
    reference: canvas.reference,
    x: 0.25,
    y: 0.25,
    delta_y: -60,
  };
  assert.equal((await action("check", zoom)).status, "ready");
  assert.equal(await page.locator("output").textContent(), "Initial camera");
  assert.equal((await action("perform", zoom)).status, "action_issued");
  assert.equal(await page.locator("output").textContent(), "Zoom -60 @ 68,48");
  const occluded = (await scan()).find((item) => item.role === "canvas");
  await page.evaluate(() => {
    const overlay = document.createElement("div");
    overlay.style.cssText =
      "position:absolute;left:38px;top:16px;width:62px;height:68px;z-index:2";
    document.body.append(overlay);
  });
  assert.equal(
    (await action("perform", { ...zoom, reference: occluded.reference }))
      .status,
    "target_obscured",
  );
  assert.equal(
    (await action("perform", zoom, "public")).status,
    "public_read_only",
  );
  assert.equal(await page.locator("output").textContent(), "Zoom -60 @ 68,48");
  console.log(
    "PASS bounded Canvas wheel dispatch, exact point hit-testing, scoped readback and public read-only",
  );
} finally {
  await browser.close();
}
