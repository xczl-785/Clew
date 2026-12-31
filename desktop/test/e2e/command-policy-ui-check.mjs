// Actual React controls and production styles; isolated fake host handlers.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { createServer } from "node:http";
import { mkdir, readFile, rm } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { rendererStyles } from "../../scripts/renderer-styles.mjs";
const desktop = fileURLToPath(new URL("../../", import.meta.url));
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR || ""));
assert(process.env.CLEW_QA_BROWSER_EXECUTABLE);
const work = path.join(process.env.CLEW_QA_TMPDIR, "command-policy-ui-build");
await mkdir(work, { recursive: true });
await build({
  absWorkingDir: desktop,
  stdin: {
    contents: `
import React from 'react'; import {createRoot} from 'react-dom/client';
import {Ask} from './src/renderer/parts'; import {CommandPolicySettings} from './src/renderer/CommandPolicySettings';
import {applyLanguage} from './src/renderer/i18n'; import './src/renderer/styles/index.css';
window.changeLanguage=locale=>applyLanguage({preference:locale,locale,source:'user',version:'fixture',writable:true});
createRoot(document.getElementById('root')).render(<main className="p-4 grid gap-4 text-primary bg-canvas">
<Ask a={{request_id:1,tool:'run_command',reason:'fixture',arguments:{command:'git status --short'},scope:{},extra:false,policy:null,persistent_prefix:['git','status']}} answer={d=>window.decisions.push(d)} disabled={false}/>
<Ask a={{request_id:2,tool:'run_command',reason:'fixture',arguments:{command:'bash -c anything'},scope:{},extra:false,policy:null,forced_ask:true}} answer={d=>window.decisions.push(d)} disabled={false}/><CommandPolicySettings/></main>);
`,
    resolveDir: desktop,
    loader: "tsx",
  },
  bundle: true,
  format: "iife",
  platform: "browser",
  jsx: "automatic",
  outfile: path.join(work, "app.js"),
  plugins: [rendererStyles()],
});
const server = createServer(async (req, res) => {
  try {
    if (req.url === "/") {
      res.setHeader("Content-Type", "text/html");
      res.end(
        '<!doctype html><html data-theme="light"><meta charset="utf-8"><link rel="stylesheet" href="/app.css"><body><div id="root"></div><script src="/app.js"></script></body></html>',
      );
    } else {
      res.setHeader(
        "Content-Type",
        req.url.endsWith(".css") ? "text/css" : "text/javascript",
      );
      res.end(await readFile(path.join(work, req.url.slice(1))));
    }
  } catch {
    res.statusCode = 404;
    res.end();
  }
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const browser = await chromium.launch({
  headless: true,
  executablePath: process.env.CLEW_QA_BROWSER_EXECUTABLE,
});
try {
  const page = await browser.newPage({
    viewport: { width: 1000, height: 850 },
  });
  page.setDefaultTimeout(5000);
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.addInitScript(() => {
    window.decisions = [];
    window.actions = [];
    window.failSave = false;
    const state = {
      revision: "one",
      files: ["default.rules", "bad.rules"],
      diagnostics: ["bad.rules: invalid rule ignored"],
      rules: [
        {
          id: "git-status",
          source: "~/.clew/rules/default.rules",
          pattern: [["git"], ["status"]],
          decision: "allow",
          justification: "User-approved prefix",
          enabled: true,
        },
      ],
    };
    const source = { name: "manual.rules", revision: "0", content: "" };
    window.externalEdit = () => { source.revision = "external"; source.content = 'prefix_rule(pattern=["rm"], decision="prompt")'; };
    window.clew = {
      readPolicyFile: async (name) => ({file: {...source, name}}),
      savePolicyFile: async (name, revision, content) => {
        window.actions.push(["save", name, revision, content]);
        if (content === "prefix_rule(!") return {problem: "invalid syntax"};
        if (revision !== source.revision) return {problem: "rule file changed elsewhere; reload before saving"};
        source.content = content;
        source.revision += "1";
        const decision = content.includes("forbidden") ? "forbidden" : "allow";
        state.files = [...new Set([...state.files, name])];
        state.rules = [{id: "manual-rm", source: name, pattern: [["rm"]], decision, enabled: true}];
        return {snapshot: structuredClone(state)};
      },
      policySnapshot: async () => structuredClone(state),
      setPolicyRule: async (id, enabled) => {
        window.actions.push(["set", id, enabled]);
        if (window.failSave) throw Error("fixture_write_failed");
        state.rules[0].enabled = enabled;
        return structuredClone(state);
      },
      removePolicyRule: async (id) => {
        window.actions.push(["remove", id]);
        state.rules = [];
        return structuredClone(state);
      },
    };
  });
  await page.goto(`http://127.0.0.1:${server.address().port}`);
  await page.getByTestId("command-policy-rule").waitFor();
  assert.equal(await page.getByTestId("approve-persistent").count(), 1);
  assert.equal(await page.getByTestId("approve-session").count(), 1);
  assert.match(
    await page.getByTestId("persistent-prefix").innerText(),
    /git.*status/,
  );
  await page.getByTestId("approve-persistent").click();
  await page.getByTestId("approve-session").click();
  assert.deepEqual(await page.evaluate(() => window.decisions), [
    "persistent",
    "session",
  ]);
  const toggle = page.getByRole("switch");
  await toggle.click();
  assert.equal(await toggle.getAttribute("aria-checked"), "false");
  await page.evaluate(() => (window.failSave = true));
  await toggle.click();
  await page
    .getByRole("alert")
    .filter({ hasText: "fixture_write_failed" })
    .waitFor();
  assert.equal(await toggle.getAttribute("aria-checked"), "false");
  await page.evaluate(() => (window.failSave = false));
  await toggle.click();
  assert.equal(await toggle.getAttribute("aria-checked"), "true");
  await page.getByRole("button", { name: "撤销", exact: true }).click();
  assert.equal(
    (await page.evaluate(() => window.actions)).filter((a) => a[0] === "remove")
      .length,
    0,
  );
  await page.getByRole("button", { name: "取消", exact: true }).click();
  assert.equal(await page.getByTestId("command-policy-rule").count(), 1);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.evaluate(() => (document.documentElement.dataset.theme = "dark"));
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  assert.equal(await page.getByTestId("approve-persistent").count(), 1);
  // Theme colors transition; capture the settled frame, not the cross-fade.
  await page.waitForTimeout(300);
  await page.screenshot({
    path: path.join(process.env.CLEW_QA_TMPDIR, "policy-narrow.png"),
    fullPage: true,
  });
  assert(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= window.innerWidth,
    ),
  );
  for (const locale of ["en", "zh-Hant"]) {
    await page.evaluate((l) => window.changeLanguage(l), locale);
    await page.getByTestId("approve-persistent").waitFor();
  }
  await page.getByRole("button", { name: "撤銷", exact: true }).click();
  await page.getByRole("button", { name: "確認撤銷", exact: true }).click();
  await page.getByTestId("command-policy-rule").waitFor({ state: "hidden" });
  await page.evaluate(() => window.changeLanguage("en"));
  await page.getByRole("button", {name:"Open / create"}).click();
  const source = page.getByRole("textbox", {name:"Rule source", exact:true});
  const allow = 'prefix_rule(pattern=["rm"], decision="allow")';
  const forbid = 'prefix_rule(pattern=["rm"], decision="forbidden")';
  await source.fill(allow);
  assert.equal((await page.evaluate(() => window.actions)).filter(a => a[0] === "save").length, 0);
  await page.getByRole("button", {name:"Save rule file"}).click();
  await page.getByTestId("command-policy-rule").filter({hasText:"allow"}).waitFor();
  await page.getByRole("button", {name:"manual.rules", exact:true}).click();
  assert.equal(await source.inputValue(), allow);
  await source.fill("prefix_rule(!");
  await page.getByRole("button", {name:"Save rule file"}).click();
  await page.getByRole("alert").filter({hasText:"invalid syntax"}).waitFor();
  assert.equal(await source.inputValue(), "prefix_rule(!");
  await source.fill(forbid);
  await page.evaluate(() => window.externalEdit());
  await page.getByRole("button", {name:"Save rule file"}).click();
  await page.getByRole("alert").filter({hasText:"changed elsewhere"}).waitFor();
  assert.equal(await source.inputValue(), forbid);
  await page.getByRole("button", {name:"Reload source"}).click();
  const latest = page.getByRole("textbox", {name:"Latest saved source"});
  assert.match(await latest.inputValue(), /prompt/);
  assert.equal(await source.inputValue(), forbid);
  await page.getByRole("button", {name:"Keep draft, use latest revision"}).click();
  assert.equal(await source.inputValue(), forbid);
  await page.waitForTimeout(300);
  await page.screenshot({path: path.join(process.env.CLEW_QA_TMPDIR, "policy-editor-narrow.png"), fullPage:true});
  assert(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth));
  await page.getByRole("button", {name:"Save rule file"}).click();
  await page.getByTestId("command-policy-rule").filter({hasText:"forbidden"}).waitFor();
  assert.deepEqual(errors, []);
  console.log(
    JSON.stringify({
      passed: [
        "validated-prefix-visibility",
        "forced-ask-no-session",
        "persistent-and-session-actions",
        "toggle-save-and-failure-retention",
        "revoke-explicit-confirmation",
        "narrow-dark-no-horizontal-overflow",
        "three-locales",
        "source-create-edit-explicit-save",
        "syntax-failure-retains-draft",
        "stale-revision-review-keeps-draft",
        "source-narrow-dark-no-overflow",
      ],
      pageErrors: errors,
    }),
  );
} finally {
  await browser.close();
  await new Promise((resolve) => server.close(resolve));
  await rm(work, { recursive: true, force: true });
}
