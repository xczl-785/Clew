// Real Electron + stock Rust, isolated broker and controlled loopback model.
// Only the initial synthetic project selection is stubbed. An external picker
// call itself fails the test, and the normal Desktop Send/approval route is used.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import {
  mkdir,
  readFile,
  readdir,
  writeFile,
  link,
  symlink,
} from "node:fs/promises";
import path from "node:path";
import { crc32, deflateSync } from "node:zlib";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const consult = (action, extra = {}) => ({
  name: "workspace_control",
  args: { action, ...extra },
});
const file = (path, line, presentation = "show") => ({
  name: "open_in_clew",
  args: { kind: "file", path, line, presentation },
});
const artifacts = (r) => r.tabs.filter((tab) => tab.kind === "external_file");
const cases = new Map();
let failure, app, page, fixtureRoot, sourceTab, htmlPath;
const privateText = "Private fixture only: inert HTML markup";
const htmlText =
  "<script>globalThis.qaExternalRan=true</script>\r\n" +
  "<!-- " +
  privateText +
  " -->\r" +
  '<img src="http://127.0.0.1:1/not-loaded">\n';
const imageWidth = 320;
const imageHeight = 200;
function sampleScreenshot() {
  const data = Buffer.alloc((1 + imageWidth * 3) * imageHeight);
  for (let y = 0; y < imageHeight; y++) {
    for (let x = 0; x < imageWidth; x++) {
      const color =
        y < 44
          ? [20, 48, 102]
          : x < 103
            ? [11, 130, 139]
            : x < 212
              ? [95, 75, 181]
              : [229, 155, 58];
      data.set(color, y * (1 + imageWidth * 3) + 1 + x * 3);
    }
  }
  const chunk = (name, data) => {
    const bytes = Buffer.concat([Buffer.from(name), data]);
    const output = Buffer.alloc(bytes.length + 8);
    output.writeUInt32BE(data.length);
    bytes.copy(output, 4);
    output.writeUInt32BE(crc32(bytes), output.length - 4);
    return output;
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(imageWidth);
  header.writeUInt32BE(imageHeight, 4);
  header[8] = 8;
  header[9] = 2;
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(data)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}
const png = sampleScreenshot();
const by = (name) => page.getByTestId(name);
const pane = () => by("right-workspace");
const visibleSource = () =>
  pane().getByTestId("workspace-external-file-view").filter({ visible: true });
const add = (name, steps) => {
  cases.set(name, { steps, cursor: 0 });
  return name;
};
const f = await newFixture({
  async scriptTurn({ body, msgs, user, toolReply, emit }) {
    const task = cases.get(user);
    if (!task) return false;
    try {
      assert(body.tools?.some((item) => item.function?.name === "open_in_clew"));
      let receipt;
      if (toolReply) {
        const output = msgs.at(-1).content;
        assert(!output.includes(privateText));
        assert(!output.includes("iVBORw0KGgo"));
        assert(!output.includes(fixtureRoot));
        receipt = JSON.parse(output);
      }
      const step = task.steps[task.cursor++];
      const call = typeof step === "function" ? await step(receipt) : step;
      if (call)
        emit(
          {
            tool_calls: [
              {
                index: 0,
                id: "qa-external-" + task.cursor,
                type: "function",
                function: {
                  name: call.name,
                  arguments: JSON.stringify(call.args),
                },
              },
            ],
          },
          "tool_calls",
        );
      else emit({ content: "Done: " + user }, "stop");
    } catch (e) {
      failure = e;
      emit({ content: "Done: " + user }, "stop");
    }
    return true;
  },
});
try {
  fixtureRoot = f.root;
  const dir = path.join(f.root, "输出 文档");
  await mkdir(dir);
  htmlPath = path.join(dir, "验收 页面.html");
  const denied = path.join(dir, "不允许.html");
  const screenshot = path.join(dir, "预览 截图.png");
  const generated = path.join(dir, "本轮 产物.log");
  const linkPath = path.join(dir, "链接.html");
  const hardlinkSource = path.join(dir, "hardlink-source.html");
  const hardlinkPath = path.join(dir, "hardlink-alias.html");
  await Promise.all([
    writeFile(htmlPath, htmlText),
    writeFile(denied, htmlText),
    writeFile(screenshot, png),
    writeFile(hardlinkSource, htmlText),
  ]);
  await link(hardlinkSource, hardlinkPath);
  if (process.platform !== "win32") await symlink(htmlPath, linkPath);
  const configPath = path.join(f.home, ".clew", "config.json");
  const config = JSON.parse(await readFile(configPath, "utf8"));
  config.permissions.readwrite = [dir];
  config.permissions.denied = [denied];
  await writeFile(configPath, JSON.stringify(config));
  const evidence = process.env.CLEW_QA_EVIDENCE_DIR;
  if (evidence) await mkdir(evidence, { recursive: true });

  const source = add("QA authorized external HTML", [
    file(htmlPath, 2),
    async (r) => {
      assert.equal(r.status, "opened", JSON.stringify(r));
      const tab = artifacts(r).find((t) => t.tab_id === r.tab_id);
      assert.equal(tab?.label, "验收 页面.html");
      assert.equal(tab.content_state, "ready");
      assert.equal(r.panel_visible, true, JSON.stringify(r));
      assert.equal(r.selected_tab_id, r.tab_id);
      sourceTab = r.tab_id;
      await visibleSource().waitFor();
      const actual = await visibleSource()
        .getByTestId("workspace-file-source")
        .textContent();
      // Chromium preserves source line partitioning even where DOM newlines normalize.
      assert.equal(
        actual.replace(/\r\n|\r/g, "\n"),
        htmlText.replace(/\r\n|\r/g, "\n"),
      );
      assert.equal(
        await visibleSource().locator('[data-source-line="2"]').textContent(),
        "<!-- " + privateText + " -->",
      );
      assert.equal(
        await visibleSource().locator("script,img,a,iframe").count(),
        0,
      );
      assert.equal(
        await page.evaluate(() => globalThis.qaExternalRan),
        undefined,
      );
      if (evidence)
        await page.screenshot({
          path: path.join(evidence, "authorized-html.png"),
        });
      await writeFile(htmlPath, htmlText + "Changed report snapshot.\n");
      return file(htmlPath, 3, "background");
    },
    async (r) => {
      assert.equal(r.status, "opened");
      assert.equal(r.reused, true);
      assert.equal(r.tab_id, sourceTab);
      assert.equal(r.snapshot_preserved, true);
      assert.equal(
        await visibleSource().getByText("Changed report snapshot.").count(),
        0,
      );
      return file(htmlPath); // Explicit show without line refreshes the same tab.
    },
    async (r) => {
      assert.equal(r.status, "opened");
      assert.equal(r.reused, true);
      assert.equal(r.tab_id, sourceTab);
      assert.equal(r.snapshot_preserved, undefined);
      assert.match(
        await visibleSource()
          .getByTestId("workspace-file-source")
          .textContent(),
        /Changed report snapshot/,
      );
      return file(denied, 2);
    },
    (r) => {
      assert.equal(r.code, "target_unavailable");
      return file(hardlinkPath);
    },
    (r) => {
      assert.equal(r.code, "external_exact_local_path_required");
      return process.platform === "win32" ? consult("query") : file(linkPath);
    },
    (r) => {
      if (process.platform === "win32") assert.equal(artifacts(r).length, 1);
      else assert.equal(r.code, "external_exact_local_path_required");
      return file(htmlPath, 99);
    },
    (r) => {
      assert.equal(r.code, "line_unavailable");
      return file(screenshot);
    },
    async (r) => {
      assert.equal(r.status, "opened", JSON.stringify(r));
      assert.equal(r.selected_tab_id, r.tab_id);
      assert(artifacts(r).some((t) => t.label === "预览 截图.png"));
      await page.waitForFunction(
        ([width, height]) => {
          const image = document.querySelector('[alt="预览 截图.png"]');
          return (
            image?.naturalWidth === width &&
            image.naturalHeight === height &&
            image.getBoundingClientRect().width > 140
          );
        },
        [imageWidth, imageHeight],
      );
      if (evidence)
        await page.screenshot({
          path: path.join(evidence, "authorized-image.png"),
        });
      return consult("query");
    },
    (r) => assert.equal(artifacts(r).length, 2),
  ]);
  const produce = add("QA show my generated report", [
    {
      name: "run_command",
      args: {
        command:
          "printf 'Generated by this task.\\nSecond line.\\n' > '" +
          generated.replaceAll("'", "'\\''") +
          "'",
        timeout: 10,
      },
    },
    async () => {
      assert.match(await readFile(generated, "utf8"), /Generated by this task/);
      return file(generated, 2);
    },
    async (r) => {
      assert.equal(r.status, "opened", JSON.stringify(r));
      assert.equal(r.selected_tab_id, r.tab_id);
      assert.equal(
        await visibleSource().locator('[data-source-line="2"]').textContent(),
        "Second line.",
      );
      if (evidence)
        await page.screenshot({
          path: path.join(evidence, "generated-log.png"),
        });
    },
  ]);
  const isolate = add("QA different conversation cannot see the first tabs", [
    consult("query"),
    (r) => {
      assert.equal(artifacts(r).length, 0);
      return consult("activate", { tab_id: sourceTab });
    },
    (r) => {
      assert.equal(r.status, "unknown_tab");
      assert(!r.tab_id);
    },
  ]);

  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      desktop,
      "--user-data-dir=" + f.userData,
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
      "--disable-backgrounding-occluded-windows",
    ],
    env: f.env,
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(15000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, { userData, repo }) => {
      if (app.getPath("userData") !== userData) throw Error("Not isolated");
      const win = BrowserWindow.getAllWindows()[0];
      win.setContentSize(1360, 850);
      win.show();
      win.focus();
      globalThis.externalPickerCalled = false;
      dialog.showOpenDialog = async (_owner, options) => {
        if (options.properties.includes("openDirectory"))
          return { filePaths: [repo], canceled: false };
        globalThis.externalPickerCalled = true;
        throw Error("External picker must not be called");
      };
    },
    { userData: f.userData, repo: f.repo },
  );
  await by("project-open").click();
  await page.locator(".nav-project-row[aria-current=true]").waitFor();
  await page.evaluate((marker) => {
    globalThis.externalGeneralEvents = [];
    window.clew.onFrame((value) => {
      const json = JSON.stringify(value);
      if (
        json.includes(marker) ||
        json.includes("snapshot_id") ||
        json.includes("iVBORw0KGgo")
      )
        globalThis.externalGeneralEvents.push(json.length);
    });
  }, privateText);
  const run = async (prompt) => {
    await by("composer-input").fill(prompt);
    await by("send").click();
    await page.getByText("Done: " + prompt, { exact: true }).waitFor();
    if (failure) throw failure;
    console.log("PASS", prompt);
  };
  await run(source);
  const sourceName = "验收 页面.html";
  const imageName = "预览 截图.png";
  const externalTab = (name) => pane().getByRole("tab", { name, exact: true });
  assert.equal(
    await page.evaluate(() => "pickExternalWorkspaceFile" in window.clew),
    false,
    "the Agent result must not expose the retired picker bridge",
  );
  await externalTab(sourceName).click();
  await visibleSource().getByText("Changed report snapshot.").waitFor();
  await externalTab(imageName).click();
  await pane().getByRole("img", { name: imageName, exact: true }).waitFor();
  await pane()
    .getByRole("button", { name: "关闭此标签页: " + imageName, exact: true })
    .click();
  await externalTab(imageName).waitFor({ state: "detached" });
  await externalTab(sourceName).click();
  await visibleSource().getByText("Changed report snapshot.").waitFor();
  console.log("PASS user switches and closes an Agent-opened external result");
  // Actual task writes on the explicitly writable fixture path via the
  // preexisting Mac sandbox. Never simulate a picker or a permission answer.
  if (process.platform === "darwin") await run(produce);
  await by("new-thread").first().click();
  await pane().waitFor({ state: "hidden" });
  await run(isolate);
  assert.equal(
    await app.evaluate(() => globalThis.externalPickerCalled),
    false,
  );
  assert.deepEqual(
    await page.evaluate(() => globalThis.externalGeneralEvents),
    [],
  );
  for (const folder of ["threads", "logs"]) {
    const root = path.join(f.home, ".clew", folder);
    for (const child of await readdir(root, {
      recursive: true,
      withFileTypes: true,
    }).catch(() => [])) {
      if (!child.isFile()) continue;
      const stored = await readFile(
        path.join(child.parentPath, child.name),
        "utf8",
      );
      assert(!stored.includes(privateText) && !stored.includes("iVBORw0KGgo"));
    }
  }
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
  console.log(
    "PASS no private preview payload in ordinary renderer events, model replies, history or local diagnostics",
  );
} finally {
  if (app) await app.close();
  await f.clean();
}
