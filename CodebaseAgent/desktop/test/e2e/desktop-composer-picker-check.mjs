import { settingsSection, settingsSurface } from "./settings-navigation.mjs";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:http";
import { createInterface } from "node:readline";
import { createRequire } from "node:module";
import { mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { pathToFileURL } from "node:url";

const arg = (name) =>
  process.argv.includes(name)
    ? process.argv[process.argv.indexOf(name) + 1]
    : "";
const fixtures = arg("--fixtures"),
  executablePath = arg("--packaged"),
  artifacts = arg("--artifacts");
const stage = process.argv.includes("--candidate") ? "after" : "before";
assert.equal(process.platform, "darwin");
assert(
  [fixtures, executablePath, artifacts, process.env.CBA_QA_TMPDIR].every(
    (v) => v && path.isAbsolute(v),
  ),
);
const { _electron } = createRequire(
  path.resolve(fixtures, "../../package.json"),
)("playwright-core");
const { newFixture, receipt } = await import(
  pathToFileURL(path.join(fixtures, "fixture.mjs"))
);
const f = await newFixture();
const configPath = path.join(f.home, ".cba", "config.json"),
  config = async () => JSON.parse(await readFile(configPath, "utf8"));
const a = "qa",
  b = "qa-alternate";
const oldFeature =
  "QA: this is the preserved local conversation for model-picker comparison.";
const cli = arg("--cli");
const pressure = stage === "after" && process.argv.includes("--pressure");
const unavailableCount = pressure ? 39 : 12;
const expectStableSearch =
  stage === "after" && process.argv.includes("--stable-search");
if (stage === "after")
  assert(path.isAbsolute(cli), "candidate test needs independent CLI fixture");
const { deadline } = await import(
  pathToFileURL(path.join(fixtures, "sidecar-check.mjs"))
);
const betaCalls = [];
let app, page, holding;
const marks = [],
  errors = [];
const betaServer = createServer(async (req, res) => {
  try {
    assert.equal(req.socket.remoteAddress, "127.0.0.1");
    assert.equal(req.headers.authorization, undefined);
    if (req.url === "/v1/models") {
      res.setHeader("Content-Type", "application/json");
      res.end(
        JSON.stringify({
          object: "list",
          data: [{ id: "mock-horizon", object: "model" }],
        }),
      );
      return;
    }
    assert.equal(req.method, "POST");
    assert.equal(req.url, "/v1/chat/completions");
    let raw = "";
    for await (const chunk of req) {
      raw += chunk;
      assert(raw.length < 1024 * 1024);
    }
    const body = JSON.parse(raw);
    assert.equal(body.model, "mock-horizon");
    const user = body.messages.findLast((r) => r.role === "user")?.content;
    betaCalls.push(user);
    res.writeHead(200, { "Content-Type": "text/event-stream" });
    res.write(
      "data: " +
        JSON.stringify({
          id: "qa-beta",
          object: "chat.completion.chunk",
          created: 1,
          model: "mock-horizon",
          choices: [
            {
              index: 0,
              delta: { role: "assistant", content: receipt },
              finish_reason: "stop",
            },
          ],
        }) +
        "\n\n",
    );
    res.end("data: [DONE]\n\n");
  } catch (e) {
    errors.push(e.message);
    if (!res.headersSent) res.writeHead(500);
    res.end();
  }
});
const by = (id) => page.getByTestId(id);
const model = () => by("composer-start-profile");
const mode = () => by("composer-default-permission");
const opener = (id) => by("composer-" + id);
const input = () => by("composer-input");
const nav = () => page.getByRole("navigation", { name: "项目与会话" });
const inbox = () => page.getByLabel("会话记录", { exact: true });
const modelDialog = () =>
  page.getByRole("dialog", { name: "模型配置", exact: true });
const permDialog = () =>
  page.getByRole("dialog", { name: "新会话默认权限", exact: true });
const exactOption = (control, value) =>
  control.locator('[data-value="' + value + '"]');
const emit = (name, data = {}) => {
  marks.push(name);
  console.log("PASS", name, JSON.stringify(data));
};
const shot = async (name, opts = {}) => {
  await mkdir(artifacts, { recursive: true });
  return page.screenshot({
    path: path.join(artifacts, stage + "-" + name + ".png"),
    animations: "disabled",
    ...opts,
  });
};
async function poll(fn, label, ms = 9000) {
  const limit = performance.now() + ms;
  while (performance.now() < limit) {
    if (await fn()) return;
    await new Promise((r) => setTimeout(r, 40));
  }
  throw Error("waited for " + label);
}
async function setWindow(width, height, theme) {
  if (!(await nav().isVisible()))
    await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
  const settings = settingsSurface(page);
  await nav().getByRole("button", { name: "设置", exact: true }).click();
  await settingsSection(page, "桌面外观");
  await settings
    .getByRole("button", {
      name: theme === "light" ? "浅色" : "深色",
      exact: true,
    })
    .click();
  await page.keyboard.press("Escape");
  await settings.waitFor({ state: "hidden" });
  assert.equal(await page.locator("html").getAttribute("data-theme"), theme);
  await app.evaluate(
    ({ BrowserWindow }, [w, h]) =>
      BrowserWindow.getAllWindows()[0].setContentSize(w, h),
    [width, height],
  );
  await page.waitForFunction((w) => innerWidth === w, width);
}
async function closePopup(panel, openerId) {
  if (await panel.isVisible()) await page.keyboard.press("Escape");
  await panel.waitFor({ state: "hidden" });
  if (stage === "after")
    await poll(
      () => opener(openerId).evaluate((el) => el === document.activeElement),
      openerId + " focus returns",
    );
}
async function attemptNativeSelectCapture(control, filename) {
  // Chromium/Electron may render a native list in a different OS surface.
  // Capture the app renderer only (never screencapture or other windows).
  await control.focus();
  let captured = false;
  try {
    await page.keyboard.press("Space");
    await shot(filename, { timeout: 1200 });
    captured = true;
  } catch (e) {
    console.log(
      "NOTE renderer screenshot during native list didn't complete",
      e.message.slice(0, 180),
    );
  } finally {
    await page.keyboard.press("Escape").catch(() => {});
  }
  return captured;
}
async function confirmCount() {
  return app.evaluate(() => globalThis.qaPickerConfirmation?.slice() ?? []);
}
async function chooseModel(key) {
  if (stage === "before") await model().selectOption(key);
  else await exactOption(model(), key).click();
}
async function seedHistory() {
  await opener("model").click();
  await model().waitFor();
  await chooseModel(b);
  if (await modelDialog().isVisible()) await closePopup(modelDialog(), "model");
  await input().click();
  await page.keyboard.type(oldFeature);
  await page.keyboard.press("Enter");
  await inbox().getByText(oldFeature, { exact: true }).waitFor();
  await inbox().getByText(receipt, { exact: true }).waitFor();
  await poll(() => by("release-session").isEnabled(), "actual completed turn");
  assert.equal(f.seen.filter((v) => v.user === oldFeature).length, 0);
  assert.equal(betaCalls.filter((v) => v === oldFeature).length, 1);
  assert.equal((await config()).models.default_profile, a);
  await by("release-session").click();
  await by("release-session").waitFor({ state: "hidden" });
  const root = path.join(f.home, ".cba", "threads");
  for (const part of await readdir(root)) {
    for (const file of await readdir(path.join(root, part))) {
      if (!file.endsWith(".jsonl")) continue;
      const raw = await readFile(path.join(root, part, file), "utf8");
      if (raw.includes(oldFeature))
        return JSON.parse(raw.split("\n")[0]).thread_id;
    }
  }
  throw Error("genuine history not created");
}
async function threadFile(id) {
  const root = path.join(f.home, ".cba", "threads");
  for (const part of await readdir(root)) {
    const file = path.join(root, part, id + ".jsonl");
    const raw = await readFile(file).catch((e) =>
      e.code === "ENOENT" ? null : Promise.reject(e),
    );
    if (raw) return { file, raw };
  }
  throw Error("missing known local durable thread");
}
async function realCliHold(id) {
  const doneFile = path.join(f.root, "hold-picker-test");
  const processHandle = spawn(
    "python3",
    [path.join(fixtures, "cli-lifecycle-pty.py"), cli, f.repo, "", id],
    {
      cwd: f.repo,
      env: { ...f.env, QA_TUI_RELEASE_FILE: doneFile },
      stdio: ["ignore", "pipe", "pipe"],
    },
  );
  const status = once(processHandle, "exit");
  const lines = createInterface({ input: processHandle.stdout });
  let stderr = "";
  processHandle.stderr.on("data", (data) => (stderr += String(data)));
  const [line] = await deadline(
    once(lines, "line"),
    14000,
    "real TUI painted the locked local history",
  );
  const held = JSON.parse(line);
  assert(held.realTui && held.ready && held.threadId === id);
  return {
    alive: () => processHandle.exitCode === null && process.kill(held.pid, 0),
    release: async () => {
      await writeFile(doneFile, "release");
      const [code, signal] = await deadline(
        status,
        10000,
        "ordinary CLI normally exits",
      );
      assert.equal(code, 0, stderr);
      assert.equal(signal, null);
    },
  };
}
async function testCandidateLock(id) {
  const snapshot = await threadFile(id);
  await opener("model").click();
  await model().waitFor();
  assert.equal(await model().getAttribute("aria-label"), "下次续写时");
  await chooseModel(b);
  if (await modelDialog().isVisible()) await closePopup(modelDialog(), "model");
  holding = await realCliHold(id);
  const retry =
    "QA: original picker-selected history writes once after the CLI releases.";
  await input().click();
  await page.keyboard.type(retry);
  await by("send").click();
  await by("writer-conflict").waitFor();
  assert.equal(await input().inputValue(), retry);
  assert(holding.alive());
  assert.deepEqual((await threadFile(id)).raw, snapshot.raw);
  assert.equal(betaCalls.filter((v) => v === retry).length, 0);
  assert.equal(f.seen.filter((v) => v.user === retry).length, 0);
  await holding.release();
  holding = undefined;
  await by("send").click();
  await inbox().getByText(retry, { exact: true }).waitFor();
  await poll(
    () => by("release-session").isEnabled(),
    "one genuine completed retry",
  );
  assert.equal(betaCalls.filter((v) => v === retry).length, 1);
  assert.equal(f.seen.filter((v) => v.user === retry).length, 0);
  assert.equal((await threadFile(id)).file, snapshot.file);
  assert((await threadFile(id)).raw.toString().includes(retry));
  assert.equal((await config()).models.default_profile, a);
  await by("release-session").click();
  await by("release-session").waitFor({ state: "hidden" });
  emit(
    "true independent TUI owns same ID: zero requests on contention, retained draft, once to selected Beta after release, no global model change",
  );
}
async function rowsBefore() {
  return model()
    .locator("option")
    .evaluateAll((options) =>
      options.map((o) => [o.value, o.textContent, o.disabled]),
    );
}
async function freshModel(label) {
  await opener("model").click();
  await model().waitFor();
  if (stage === "before") {
    assert.equal(await model().getAttribute("aria-label"), "首次发送时");
    const rows = await rowsBefore();
    assert.equal(rows.filter((v) => v[2]).length, 12);
    assert.deepEqual(
      rows
        .filter((v) => !v[2])
        .map((v) => v[0])
        .sort(),
      ["", a, b].sort(),
    );
    assert.doesNotMatch(await modelDialog().innerText(), /CBA_QA_UNSET_/);
    await shot(label + "-model-closed-native-select");
    const attempted = await attemptNativeSelectCapture(
      model(),
      label + "-model-native-expand-renderer-only",
    );
    emit(
      label +
        " actual packaged baseline: first-send Model uses a single system select; 12 disabled, two available, one shared default",
      { options: rows.length, rendererCaptureDuringKeyboardExpand: attempted },
    );
  } else {
    assert.equal(await model().getAttribute("aria-label"), "首次发送时");
    await testPicker(label);
  }
  await closePopup(modelDialog(), "model");
}
async function permission(label) {
  await opener("permission").click();
  await mode().waitFor();
  if (stage === "before") {
    assert.equal(await mode().inputValue(), "ask");
    await shot(label + "-permission-closed-native-select");
    await attemptNativeSelectCapture(
      mode(),
      label + "-permission-native-expand-renderer-only",
    );
    if (!(await permDialog().isVisible())) await opener("permission").click();
    await mode().waitFor();
    await mode().selectOption("full_access");
  } else {
    const ask = exactOption(mode(), "ask"),
      high = exactOption(mode(), "full_access");
    assert.equal(await ask.getAttribute("aria-pressed"), "true");
    await shot(label + "-permission-inline");
    assert.equal(await mode().getByRole("button").count(), 3);
    await high.click();
  }
  await poll(
    async () =>
      (await confirmCount()).length >= (label.startsWith("01") ? 1 : 2),
    "trusted host routes unsafe choice for OS confirmation",
  );
  const latest = (await confirmCount()).at(-1);
  assert.equal(latest.cancelId, 0);
  assert.equal(latest.buttons[0], "取消");
  assert.equal((await config()).permissions.mode, "ask");
  if (stage === "after")
    assert.equal(
      await exactOption(mode(), "ask").getAttribute("aria-pressed"),
      "true",
    );
  emit(
    label +
      " permission default stayed Ask after intercepted native-confirmation cancellation",
    {
      confirmationButtons: latest.buttons,
      recordedHostRoute: true,
      osPopupDrawn: false,
    },
  );
  await closePopup(permDialog(), "permission");
}
async function testPicker(label) {
  // Actual renderer and trusted host routes from the packaged app.
  const search = by("composer-model-search");
  await search.waitFor();
  await poll(
    () => search.evaluate((el) => el === document.activeElement),
    "search initial autofocus",
  );
  const choice = (key) => exactOption(model(), key);
  const avail = by("composer-profile-option").filter({ visible: true });
  const details = by("composer-unavailable-profiles");
  const ariaToggle = by("composer-unavailable-trigger");
  const hasAriaToggle = (await ariaToggle.count()) === 1;
  const toggle = hasAriaToggle ? ariaToggle : details.locator("summary");
  const isExpanded = async () =>
    hasAriaToggle
      ? (await toggle.getAttribute("aria-expanded")) === "true"
      : details.evaluate((el) => el.open);
  const unavailable = by("composer-unavailable-profile");
  const geometry = () =>
    modelDialog().evaluate((panel) => {
      const rect = panel.getBoundingClientRect();
      const field = panel
        .querySelector("[data-testid=composer-model-search]")
        .getBoundingClientRect();
      return {
        anchorBottom: rect.bottom,
        panelTop: rect.top,
        searchInPanel: field.top - rect.top,
        searchTop: field.top,
        outerScrollTop: panel.scrollTop,
      };
    });
  const initialGeometry = await geometry();
  const requireStable = async (state, pendingGeometry) => {
    if (!expectStableSearch) return;
    const current = pendingGeometry ?? (await geometry());
    const deltas = Object.fromEntries(
      ["panelTop", "anchorBottom", "searchTop"].map((key) => [
        key,
        current[key] - initialGeometry[key],
      ]),
    );
    console.log(
      "STABLE_GEOMETRY",
      label,
      state,
      JSON.stringify({ deltas, outerScrollTop: current.outerScrollTop }),
    );
    assert(
      Object.values(deltas).every((delta) => Math.abs(delta) <= 2),
      "search, panel and anchor shifted during " + state,
    );
    assert.equal(
      current.outerScrollTop,
      0,
      state + " must not scroll outer menu",
    );
  };
  assert.equal(await avail.count(), 3);
  assert.equal(await choice("").getAttribute("aria-selected"), "true");
  assert.equal(await isExpanded(), false);
  assert.match(await toggle.innerText(), new RegExp(String(unavailableCount)));
  assert.equal(await unavailable.filter({ visible: true }).count(), 0);
  assert.doesNotMatch(await modelDialog().innerText(), /CBA_QA_UNSET_/);
  const rect = await modelDialog().boundingBox(),
    screen = await page.evaluate(() => ({ w: innerWidth, h: innerHeight }));
  assert(
    rect &&
      rect.x >= -1 &&
      rect.y >= -1 &&
      rect.x + rect.width <= screen.w + 1 &&
      rect.y + rect.height <= screen.h + 1,
  );
  await shot(label + "-model-single-list");
  await toggle.click();
  await page.getByText("Synthetic Observatory 12", { exact: true }).waitFor();
  assert.equal(
    await unavailable.filter({ visible: true }).count(),
    unavailableCount,
  );
  assert.equal(await model().getByRole("option").count(), 3);
  assert.doesNotMatch(await details.innerText(), /CBA_QA_UNSET_/);
  await shot(label + "-model-unavailable-collapsed-by-default-opened");

  if (pressure && label.startsWith("02")) {
    const before = await search.boundingBox();
    const sc = await unavailable.first().evaluateHandle((row) => {
      for (let p = row.parentElement; p; p = p.parentElement) {
        if (
          p.scrollHeight > p.clientHeight + 6 &&
          /auto|scroll/.test(getComputedStyle(p).overflowY)
        )
          return p;
        if (p.getAttribute("role") === "dialog") break;
      }
      return null;
    });
    const box = await sc.asElement()?.boundingBox();
    assert(box && before, "stress needs an actual bounded scrolling list");
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.wheel(0, 1250);
    await poll(
      () => sc.evaluate((el) => el.scrollTop > 100),
      "long list scrolled under real wheel",
    );
    const after = await search.boundingBox();
    assert(
      after && Math.abs(after.y - before.y) <= 2,
      "search field must not move while the option list scrolls",
    );
    await requireStable("wheel-only-results");
    await shot(label + "-model-39-unavailable-scroll-only-list");
  }
  // Record the fully laid-out prior expansion without inserting any
  // measurement IPC between the race's collapse and search actions.
  const openBeforeRace = await geometry();
  await requireStable("manually-expanded", openBeforeRace);
  await toggle.click();

  // Do not wait for any delayed native-toggle event before the new query.
  await search.fill("synthetic observatory 12");
  await unavailable.filter({ visible: true }).first().waitFor();
  assert.equal(await isExpanded(), true);
  assert(
    await search.evaluate((el) => el === document.activeElement),
    "opening the credential group from search must not move focus",
  );
  const credentialSearchRect = await geometry();
  await requireStable("unique-unavailable-result", credentialSearchRect);
  const searchScreenDelta =
    credentialSearchRect.searchTop - openBeforeRace.searchTop;
  console.log(
    "GEOMETRY",
    label,
    JSON.stringify({
      fromExpanded: openBeforeRace,
      afterSearch: credentialSearchRect,
      searchScreenDelta,
    }),
  );
  assert(
    Math.abs(openBeforeRace.anchorBottom - credentialSearchRect.anchorBottom) <=
      2 &&
      Math.abs(
        openBeforeRace.searchInPanel - credentialSearchRect.searchInPanel,
      ) <= 2,
    "query result-height change may resize an anchored popup, not displace its anchor or reorder its search",
  );
  assert.equal(await avail.count(), 0);
  assert.equal(await unavailable.filter({ visible: true }).count(), 1);
  await page.keyboard.press("Enter");
  assert(
    await modelDialog().isVisible(),
    "Enter must not pick an unavailable result",
  );
  assert.equal(f.seen.length + betaCalls.length, 0);
  await shot(label + "-model-no-pick-unavailable-search");

  await search.fill("no-such-fixture-profile");
  await poll(
    async () =>
      (await avail.count()) === 0 &&
      (await unavailable.filter({ visible: true }).count()) === 0,
    "no search matches",
  );
  await requireStable("no-results");
  await page.keyboard.press("Enter");
  assert(
    await modelDialog().isVisible(),
    "Enter must not pick a nonexistent result",
  );
  await search.fill("");
  await poll(
    async () => (await avail.count()) === 3,
    "clear restores all options",
  );
  await requireStable("clear-restores-choices");
  await search.focus();
  await page.keyboard.press("Tab");
  assert(
    await modelDialog().evaluate((panel) =>
      panel.contains(document.activeElement),
    ),
  );
  await page.keyboard.press("Shift+Tab");
  assert(
    await modelDialog().evaluate((panel) =>
      panel.contains(document.activeElement),
    ),
  );

  await search.focus();
  await page.keyboard.press("ArrowDown");
  const firstActive = await model().getAttribute("aria-activedescendant");
  await page.keyboard.press("ArrowDown");
  const nextActive = await model().getAttribute("aria-activedescendant");
  assert(firstActive && nextActive && nextActive !== firstActive);
  await page.keyboard.press("ArrowUp");
  assert.equal(
    await model().getAttribute("aria-activedescendant"),
    firstActive,
  );
  for (const query of ["qa-beta", "mock-horizon"]) {
    await search.fill(query);
    await choice(b).waitFor();
    assert.equal(await avail.count(), 1);
  }
  await search.fill("synthetic horizon");
  await choice(b).waitFor();
  assert.equal(await avail.count(), 1);
  await requireStable("unique-available-result");
  await shot(label + "-model-search-synthetic-horizon");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await modelDialog().waitFor({ state: "hidden" });
  await poll(
    () => input().evaluate((el) => el === document.activeElement),
    "keyboard choice returns to input, not a send",
  );
  assert.equal(f.seen.length + betaCalls.length, 0);
  await opener("model").click();
  await choice(b).waitFor();
  assert.equal(await choice(b).getAttribute("aria-selected"), "true");
  await shot(label + "-model-chosen-horizon");
  await choice("").click();
  await modelDialog().waitFor({ state: "hidden" });
  await poll(
    () => input().evaluate((el) => el === document.activeElement),
    "pointer selection returns to input",
  );
  assert.equal(f.seen.length + betaCalls.length, 0);
  await opener("model").click();
  await choice("").waitFor();
  assert.equal(await choice("").getAttribute("aria-selected"), "true");
  emit(
    label +
      " candidate search, keyboard selection, unavailable details and selected profile preserve local scope",
    { unavailableCount, queryCanNotPickUnavailable: true, requestCount: 0 },
  );
}

try {
  const cfg = await config();
  await new Promise((resolve, reject) => {
    betaServer.once("error", reject);
    betaServer.listen(0, "127.0.0.1", resolve);
  });
  cfg.models.services["qa-beta"] = {
    base_url: "http://127.0.0.1:" + betaServer.address().port + "/v1",
    auth: { type: "none" },
  };
  cfg.models.profiles[a].display_name = "Synthetic Clear Sky";
  cfg.models.profiles[b] = {
    ...cfg.models.profiles[b],
    service: "qa-beta",
    model: "mock-horizon",
    display_name: "Synthetic Horizon",
  };
  for (let i = 1; i <= unavailableCount; i++) {
    const padded = String(i).padStart(2, "0"),
      service = "qa-laboratory-" + String(i % 3);
    cfg.models.services[service] = {
      ...cfg.models.services.qa,
      auth: { type: "bearer_env", variable: "CBA_QA_UNSET_" + String(i % 3) },
    };
    cfg.models.profiles["fixture-unavailable-" + padded] = {
      ...cfg.models.profiles[a],
      service,
      display_name:
        "Synthetic Observatory " +
        padded +
        (pressure && i > 20
          ? " with an intentionally long synthetic model name for horizontal layout stress"
          : ""),
      model: "mock-observatory-" + padded,
    };
    assert.equal(f.env["CBA_QA_UNSET_" + String(i % 3)], undefined);
  }
  await writeFile(configPath, JSON.stringify(cfg));
  app = await _electron.launch({
    executablePath,
    args: ["--user-data-dir=" + f.userData],
    env: { ...f.env, PATH: "/usr/bin:/bin:/usr/sbin:/sbin" },
    cwd: f.repo,
    timeout: 22000,
  });
  page = await app.firstWindow({ timeout: 17000 });
  page.setDefaultTimeout(8500);
  page.on("pageerror", (e) => errors.push(e.message));
  await app.evaluate(({ dialog }, repo) => {
    globalThis.qaPickerConfirmation = [];
    dialog.showOpenDialog = async () => ({
      filePaths: [repo],
      canceled: false,
    });
    dialog.showMessageBox = async (_window, current) => {
      globalThis.qaPickerConfirmation.push({
        buttons: current.buttons,
        cancelId: current.cancelId,
        defaultId: current.defaultId,
      });
      return { response: current.cancelId, checkboxChecked: false };
    };
  }, f.repo);
  await by("project-open").click();
  const frames = [
    { width: 1330, height: 838, theme: "light", label: "01-light-1330" },
    { width: 820, height: 680, theme: "dark", label: "02-dark-820" },
  ];
  for (const v of frames) {
    await setWindow(v.width, v.height, v.theme);
    await freshModel(v.label);
    await permission(v.label);
  }
  const threadId = await seedHistory();
  assert((await config()).models.default_profile === a);
  assert.equal(await opener("permission").count(), 0);
  assert.equal(await opener("project").count(), 0);
  for (const v of [...frames].reverse()) {
    await setWindow(v.width, v.height, v.theme);
    await by("thread-" + threadId).click();
    await inbox().getByText(oldFeature, { exact: true }).waitFor();
    await opener("model").click();
    await model().waitFor();
    assert.equal(await model().getAttribute("aria-label"), "下次续写时");
    await shot(v.label + "-historical-same-id");
    await closePopup(modelDialog(), "model");
  }
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
  emit(
    "only the synthetic fixture first turn sent; saved original ID keeps model scope and has no new-default permissions control",
    {
      durableIdPresent: !!threadId,
      requestCount: f.seen.length + betaCalls.length,
    },
  );
  if (stage === "after") {
    await testCandidateLock(threadId);
    await nav().getByTestId("new-thread").click();
    const guard = "QA unsent draft underneath the model picker.";
    await input().click();
    await page.keyboard.type(guard);
    await opener("model").click();
    const search = by("composer-model-search");
    await search.fill("not an available model");
    const sends = f.seen.length + betaCalls.length;
    await page.keyboard.press("Enter");
    assert(await modelDialog().isVisible());
    assert.equal(await input().inputValue(), guard);
    assert.equal(f.seen.length + betaCalls.length, sends);
    await closePopup(modelDialog(), "model");
    assert.equal(await input().inputValue(), guard);
    emit(
      "a nonempty composer draft remains local when Enter in model search has no choice",
    );
  }

  assert.deepEqual(errors, []);
  console.log(
    JSON.stringify({
      stage,
      marks,
      nativeCapture:
        "Electron renderer only; OS dropdown/confirmation painting not observed",
    }),
  );
} catch (e) {
  if (page) {
    console.error(
      "UI:",
      (
        await page
          .locator("body")
          .innerText()
          .catch(() => "")
      ).slice(-5000),
    );
    await shot("failure").catch(() => {});
  }
  throw e;
} finally {
  if (holding) await holding.release().catch(() => {});
  if (app) await app.close().catch(() => {});
  if (betaServer.listening) {
    betaServer.closeAllConnections?.();
    await new Promise((r) => betaServer.close(r));
  }
  await f.clean();
}
