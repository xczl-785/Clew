// Isolated real Electron + Rust + loopback model. No browser bridge replacement.
import { releaseState } from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { mkdir, readFile, readdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";
import path from "node:path";
import { _electron } from "playwright-core";
import {
  newFixture,
  seedSearchTranscript,
  question,
  beforeText,
  afterText,
  receipt,
  navHistoryId,
  navSearchWord,
  navEarlierWord,
  navToolArgMarker,
  navToolOutputMarker,
  navStreamQuestion,
  usageQuestion,
} from "./fixture.mjs";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const option = (name) => {
  const idx = process.argv.indexOf(name);
  return idx < 0 ? null : process.argv[idx + 1];
};
const packaged = option("--packaged"),
  artifacts = option("--artifacts");
const shortcut = process.platform === "darwin" ? "Meta" : "Control";
const f = await newFixture();
let app, page;
const milestones = [];
const mark = (name) => {
  milestones.push(name);
  console.log("PASS", name);
};
const by = (id) => page.getByTestId(id);
const observedErrors = [];
const focus = (loc) =>
  loc.evaluate(async (el) => {
    for (let i = 0; i < 20 && el !== el.ownerDocument.activeElement; i++)
      await new Promise((resolve) => requestAnimationFrame(resolve));
    return el === el.ownerDocument.activeElement;
  });
const waitText = (loc, part) =>
  loc
    .getByText(part, { exact: typeof part === "string" })
    .first()
    .waitFor();
const nearBottom = (loc) =>
  loc.evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop < 6);

async function start() {
  app = await _electron.launch({
    executablePath: packaged ?? createRequire(import.meta.url)("electron"),
    args: [...(packaged ? [] : [desktop]), "--user-data-dir=" + f.userData],
    env: {
      ...f.env,
      PATH:
        process.platform === "darwin"
          ? "/usr/bin:/bin:/usr/sbin:/sbin"
          : f.env.PATH,
    },
    cwd: f.repo,
    timeout: 22000,
  });
  page = await app.firstWindow({ timeout: 18000 });
  page.setDefaultTimeout(9000);
  page.on("pageerror", (e) => observedErrors.push(e.message));
  if (process.argv.includes("--require-native-chrome-path")) {
    assert.equal(
      process.platform,
      "darwin",
      "this guard verifies the Mac path",
    );
    const chrome = await page.evaluate(() => ({
      mode: new URL(location.href).searchParams.get("cba-window"),
      active: document.documentElement.hasAttribute("data-cba-window-chrome"),
    }));
    assert.deepEqual(chrome, { mode: null, active: false });
  }
  await app.evaluate(({ dialog }, dir) => {
    dialog.showOpenDialog = async () => ({ filePaths: [dir], canceled: false });
  }, f.repo);
}
async function shot(name) {
  if (artifacts) {
    await mkdir(artifacts, { recursive: true });
    await page.screenshot({
      path: path.join(artifacts, name + ".png"),
      animations: "disabled",
    });
  }
}
async function historyFor(input) {
  const root = path.join(f.home, ".clew", "threads");
  for (const shard of await readdir(root, { withFileTypes: true })) {
    if (!shard.isDirectory()) continue;
    for (const name of await readdir(path.join(root, shard.name))) {
      if (!name.endsWith(".jsonl")) continue;
      const raw = await readFile(path.join(root, shard.name, name), "utf8");
      if (!raw.includes(input)) continue;
      return { shard: shard.name, header: JSON.parse(raw.split("\n")[0]), raw };
    }
  }
  throw Error("no isolated root transcript for " + input);
}
async function send(input) {
  await by("composer-input").fill(input);
  await by("send").click();
}
async function command(input) {
  await by("composer-input").fill(input);
  await by("composer-input").press("Enter");
}
async function openThread(id) {
  const row = by("thread-" + id).first();
  if (!(await row.isVisible())) {
    const nav = page.getByRole("navigation", { name: "项目与会话" });
    const proj = nav.getByRole("button", {
      name: path.basename(f.repo),
      exact: true,
    });
    if ((await proj.getAttribute("aria-expanded")) !== "true")
      await proj.click();
  }
  await row.click();
}
const usage = () => page.getByRole("dialog", { name: "用量" });
async function closeUsage() {
  await page.keyboard.press("Escape");
  await usage().waitFor({ state: "hidden" });
}
async function recordedUsage() {
  const p = by("usage-panel");
  await p.waitFor();
  const scopes = ["本对话累计", "最近一次已记录请求"];
  for (const scope of scopes) {
    const metrics = p.getByRole("region", { name: scope });
    await waitText(metrics, "137");
    await waitText(metrics, "17");
    await waitText(metrics, "31");
  }
  await waitText(usage(), /不含费用估算/);
  const estimate = by("composer-context-measurement");
  if (await estimate.count())
    assert.match(
      await estimate.textContent(),
      /最近一次模型输入估算.*不是会话累计用量/,
    );
  assert.doesNotMatch(await p.innerText(), /估算输入/);
  assert(!(await p.innerText()).includes("TOOLARGONLYCANARY"));
}
const timeline = () => page.getByLabel("会话记录", { exact: true });
async function openFind() {
  await page.keyboard.press(shortcut + "+f");
  await by("thread-find-input").waitFor();
  assert(
    await focus(by("thread-find-input")),
    "find shortcut should focus its query",
  );
}
async function countMatches(n) {
  const count = by("thread-find-count");
  await count.waitFor();
  const expected =
    n === 0 ? /无匹配|0\s*条/ : new RegExp("/\\s*" + n + "(?:\\D|$)");
  await waitText(count, expected);
}

try {
  await start();
  await by("project-open").click();
  await page.getByRole("heading", { name: "新对话", exact: true }).waitFor();
  await by("new-thread").first().click();

  await command("/usage");
  await waitText(usage(), "这个对话还没有已保存的用量。");
  assert.equal(
    f.seen.length,
    0,
    "local /usage called the model for a new draft",
  );
  assert.equal(
    await by("usage-panel").getByRole("button", { name: "刷新" }).count(),
    0,
  );
  await closeUsage();
  await send(usageQuestion);
  await page
    .getByText("QA metered response complete.", { exact: true })
    .waitFor();
  await releaseState(page).waitFor();
  await by("usage-open").click();
  await recordedUsage();
  await by("usage-panel").getByRole("button", { name: "刷新" }).click();
  await recordedUsage();
  assert.deepEqual(
    f.seen.map((e) => e.user),
    [usageQuestion],
  );
  await closeUsage();
  const metered = await historyFor(usageQuestion);
  assert.match(metered.raw, /model_usage_recorded/);
  assert.doesNotMatch(
    metered.raw,
    /"content":"\/usage"/,
    "local command is not an Agent turn",
  );
  mark(
    "usage: empty draft, exact local command, real persisted SSE sample, pure refresh",
  );

  await by("new-thread").first().click();
  await send(question);
  const card = page.getByRole("group", { name: "待审批的操作" });
  await card.waitFor();
  assert.equal(
    await readFile(path.join(f.repo, "review.txt"), "utf8"),
    beforeText,
  );
  await by("review-toggle").click();
  await by("review-file").filter({ hasText: "untracked-large.txt" }).click();
  await page.getByLabel("文件差异").waitFor();
  await shot("approval-current-request-wide-light");
  const scope = card.getByTestId("approval-host-scope");
  assert(
    !(await scope.isVisible()),
    "resource paths must stay hidden until details are requested",
  );
  await card.getByText("操作详情", { exact: true }).click();
  await scope.waitFor();
  const scopeText = await scope.innerText();
  assert.match(scopeText, /可读写路径/);
  assert.match(scopeText, /尚未(批准|授予)/);
  await shot("approval-host-scope-expanded-private");
  assert.match(scopeText, /\breview\.txt\b/);
  assert.doesNotMatch(
    scopeText,
    /untracked-large\.txt|denied\.txt|Before independent review|After independent review|网络访问|不受限执行/,
  );
  assert.match(
    await card.innerText(),
    /After independent review/,
    "operation parameter is not hidden from an informed decision",
  );
  await by("approve-once").click();
  await waitText(timeline(), receipt);
  assert.equal(
    await readFile(path.join(f.repo, "review.txt"), "utf8"),
    afterText,
  );
  const unmetered = await historyFor(question);
  await by("usage-open").click();
  await waitText(usage(), "尚无已记录的模型请求。");
  assert(!(await usage().getByText("137", { exact: true }).count()));
  await closeUsage();
  await page.getByRole("button", { name: "关闭审阅" }).click();
  mark(
    "approval: scope shows only the current requested path, not diff/parameters; actual allow; missing usage stays unknown",
  );
  await seedSearchTranscript(f, metered.shard, metered.header);
  const historyFixture = await readFile(
    path.join(
      f.home,
      ".clew",
      "threads",
      metered.shard,
      navHistoryId + ".jsonl",
    ),
    "utf8",
  );
  assert(
    historyFixture.includes(navToolArgMarker) &&
      historyFixture.includes(navToolOutputMarker),
  );

  await app.close();
  await start();
  await openThread(metered.header.thread_id);
  await waitText(timeline(), "QA metered response complete.");
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(840, 620),
  );
  await page.emulateMedia({ colorScheme: "dark" });
  const beforeHistoryRead = f.seen.length;
  await by("usage-open").click();
  await recordedUsage();
  await shot("usage-history-narrow-dark");
  await closeUsage();
  assert.equal(
    f.seen.length,
    beforeHistoryRead,
    "opening persisted usage contacted the model",
  );
  mark("usage survives real app restart in selected thread only");

  await openThread(navHistoryId);
  await waitText(timeline(), "Historic reply 70");
  await openFind();
  const find = by("thread-find-input");
  const active = page.locator("[data-conversation-find-active=true]");
  await find.fill(navSearchWord.toLowerCase());
  await countMatches(2);
  assert.match(await active.innerText(), new RegExp("First " + navSearchWord));
  await by("thread-find-next").click();
  assert.match(await active.innerText(), new RegExp("Second " + navSearchWord));
  await find.press("Shift+Enter");
  assert.match(await active.innerText(), new RegExp("First " + navSearchWord));
  await by("thread-find-prev").click();
  assert.match(await active.innerText(), new RegExp("Second " + navSearchWord));
  await shot("find-second-result-narrow-dark");
  await find.fill("read_file");
  await countMatches(1);
  await active.getByRole("button").first().click();
  const expandedTool = active.locator(".message-activity-body");
  await expandedTool.waitFor();
  assert.match(await expandedTool.innerText(), new RegExp(navToolArgMarker));
  assert.match(await expandedTool.innerText(), new RegExp(navToolOutputMarker));
  for (const secret of [navToolArgMarker, navToolOutputMarker]) {
    await find.fill(secret);
    await countMatches(0);
  }
  await find.fill(navEarlierWord);
  await countMatches(0);
  assert.match(
    await by("thread-find-scope").innerText(),
    /仅.*(已显示|已加载)/,
  );
  const older = by("thread-find-load-more");
  await older.waitFor();
  await shot("find-limited-scope-narrow-dark");
  for (let i = 0; i < 9; i++) {
    if ((await by("thread-find-count").innerText()).match(/\/\s*1\b/)) break;
    const previousLength = (await timeline().innerText()).length;
    await older.click();
    await page.waitForFunction(
      ({ n, olderWord }) => {
        const t = document.querySelector(".timeline");
        return (
          !!t && (t.innerText.length > n || t.innerText.includes(olderWord))
        );
      },
      { n: previousLength, olderWord: navEarlierWord },
    );
  }
  await countMatches(1);
  assert.match(await active.innerText(), new RegExp(navEarlierWord));
  await openThread(unmetered.header.thread_id);
  await waitText(timeline(), receipt);
  if (await find.isVisible()) assert.equal(await find.inputValue(), "");
  else await openFind();
  await find.fill(navSearchWord);
  await countMatches(0);
  assert.equal(await active.count(), 0, "matches leaked from another thread");
  await by("thread-find-close").click();
  mark(
    "find: ordinary text and title only, per-thread scope, up/down, older cursor and no hidden arguments or output",
  );

  // This is an actual provider turn, not a replay of the read-only seeded history.
  await by("new-thread").first().click();
  await send(navStreamQuestion);
  await waitText(timeline(), "NAVSTREAMFIRST 23");
  await openFind();
  await by("thread-jump-latest").click();
  await page.waitForFunction(() => {
    const t = document.querySelector(".timeline");
    return t.scrollHeight - t.scrollTop - t.clientHeight < 6;
  });
  await timeline().evaluate((t) => {
    t.scrollTop = Math.max(0, t.scrollTop - 500);
  });
  await page.waitForFunction(() => {
    const t = document.querySelector(".timeline");
    return t.scrollHeight - t.scrollTop - t.clientHeight > 300;
  });
  const readAnchor = await timeline().evaluate((t) => t.scrollTop);
  f.advanceNavigationStream();
  await waitText(timeline(), "NAVSTREAMMORE 23");
  assert(
    !(await nearBottom(timeline())),
    "long streaming output stole the current reading position",
  );
  const afterGrowth = await timeline().evaluate((t) => t.scrollTop);
  assert(
    Math.abs(afterGrowth - readAnchor) < 15,
    "view jumped while the user was reading history",
  );
  await by("thread-jump-latest").click();
  await page.waitForFunction(() => {
    const t = document.querySelector(".timeline");
    return t.scrollHeight - t.scrollTop - t.clientHeight < 6;
  });
  f.finishNavigationStream();
  await waitText(timeline(), "NAVSTREAMFINISHED.");
  assert(
    await nearBottom(timeline()),
    "return to latest did not restore follow",
  );
  const noCommand = "QA: explain /usage as quoted text.";
  await by("new-thread").first().click();
  await command(noCommand);
  await waitText(timeline(), receipt);
  assert(
    f.seen.some((e) => e.user === noCommand),
    "embedded /usage must remain an ordinary message",
  );
  assert.deepEqual(observedErrors, []);
  assert.deepEqual(f.errors, []);
  mark(
    "streaming: verified new chunks do not steal scroll, latest restores following",
  );
  console.log(
    JSON.stringify({ mode: packaged ? "packaged" : "dev", milestones }),
  );
} catch (error) {
  if (page) {
    console.error(
      "UI at failure:",
      (
        await page
          .locator("body")
          .innerText()
          .catch(() => "")
      ).slice(-5000),
    );
    await shot("experience-failure").catch(() => {});
  }
  throw error;
} finally {
  f.advanceNavigationStream();
  f.finishNavigationStream();
  if (app) await app.close().catch(() => {});
  await f.clean();
}
