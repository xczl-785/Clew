// Isolated Chromium UI: no actual project, token, model requests or clipboard.
import { releaseState } from "../e2e/thread-menu.mjs";
import assert from "node:assert/strict";
import { chromium } from "playwright-core";
const browser = await chromium.launch({
  headless: true,
  ...(process.env.CHROME_BIN ? { executablePath: process.env.CHROME_BIN } : {}),
  args: [
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
    "--no-first-run",
  ],
});
const page = await browser.newPage({
  viewport: { width: 1040, height: 740 },
  colorScheme: "dark",
});
page.setDefaultTimeout(6500);
const errors = [];
page.on("pageerror", (e) => errors.push(String(e)));
try {
  await page.addInitScript(() => {
    const p = { id: "project-a", path: "/isolated", name: "Isolated" };
    const rows = Array.from({ length: 74 }, (_, n) => ({
      id: "r" + n,
      kind: n % 2 ? "user" : "assistant",
      text: "Scrollable history row " + n + ".",
    }));
    rows[4].text = "older-match scoped words";
    rows[29].text = "first scoped **words** scoped words";
    rows[54].text =
      "second scoped words [displayed link](https://example.invalid/hiddenuri)";
    rows[61] = {
      id: "r61",
      kind: "tool",
      text: "inspect_workspace · Completed\nprivateparameter\nprivateoutput",
    };
    rows[62].text = "ΟΣ ΤΈΛΟΣ";
    rows[66].text =
      "visible prefix\n\n" + "a".repeat(16100) + "\n\ntruncatedtail";
    rows[70].text = "a [literal?] question";
    const historyCalls = [],
      writes = [],
      usage = [];
    let listener = () => {},
      sequence = 0;
    window.synthetic = {
      historyCalls,
      writes,
      usage,
      emit: (event) =>
        listener({
          id: "live-current",
          frame: {
            kind: "event",
            seq: ++sequence,
            event: { turn: 1, thread: "A", ...event },
          },
        }),
    };
    window.clew = {
      projects: async () => [p],
      chooseProject: async () => p,
      readUI: async () => ({ drafts: {}, theme: "dark" }),
      saveUI: async () => {},
      onFrame: (fn) => {
        listener = fn;
        return () => {
          listener = () => {};
        };
      },
      onBrowserPreview: () => () => {},
      peerInbox: async () => ({ items: [], hasMore: false }),
      messageActions: async () => [],
      onBeforeClose: () => () => {},
      threads: async () => ({
        nextOffset: null,
        threads: [
          { id: "A", title: "Search target", updatedAt: 2 },
          { id: "B", title: "Distinct history", updatedAt: 1 },
        ],
      }),
      history: async (pid, tid, before, limit) => {
        historyCalls.push([pid, tid, before, limit]);
        if (tid === "B")
          return {
            entries: [{ id: "b", kind: "user", text: "Distinct text" }],
            before: null,
          };
        const end = before ?? rows.length,
          start = Math.max(0, end - limit);
        return { entries: rows.slice(start, end), before: start || null };
      },
      openSession: async () => {
        writes.push("open");
        return { id: "live-current", projectId: p.id, threadId: "A" };
      },
      send: async (...args) => {
        writes.push(["send", ...args]);
      },
      steer: async () => {},
      fileCandidates: async () => ({ status: "ready", items: [] }),
      usage: async (pid, tid) => {
        usage.push([pid, tid]);
        return {
          requests: "3",
          input: "220",
          output: "40",
          cached: "10",
          cacheWrite: null,
          last: {
            model: "synthetic",
            input: "205",
            output: "35",
            cached: "10",
            cacheWrite: null,
          },
          historyIncomplete: false,
          partialTail: false,
        };
      },
      reviewFiles: async () => ({ kind: "git", truncated: false, files: [] }),
    };
  });
  await page.goto(
    new URL("../../dist/renderer/index.html", import.meta.url).href,
  );
  const by = (id) => page.getByTestId(id);
  const count = by("thread-find-count");
  const input = by("thread-find-input");
  const selected = page.locator('[data-conversation-find-active="true"]');
  const counted = (text) => count.getByText(text, { exact: true }).waitFor();
  await by("thread-A").click();

  await page.getByText("Scrollable history row 73.", { exact: true }).waitFor();
  await by("composer-input").fill("draft in A");
  await page.keyboard.press("Control+KeyF");
  await input.waitFor();
  await input.fill("scoPED   WORDS");
  await counted("1 / 2 条");
  assert.match(await selected.innerText(), /first scoped words/);
  await input.press("Enter");
  await counted("2 / 2 条");
  assert.match(await selected.innerText(), /second scoped words/);
  assert.equal(
    await input.evaluate((el) => el === document.activeElement),
    true,
  );
  await by("thread-find-next").click();
  await counted("1 / 2 条");
  await by("thread-find-prev").click();
  await counted("2 / 2 条");
  assert.equal(
    await input.evaluate((el) => el === document.activeElement),
    true,
  );
  await by("thread-find-load-more").click();
  await counted("3 / 3 条");
  assert.match(await selected.innerText(), /second scoped words/);
  await input.press("Enter");
  await counted("1 / 3 条");
  assert.match(await selected.innerText(), /older-match/);
  const timeline = page.getByLabel("会话记录", { exact: true });
  const offset = await timeline.evaluate((el) => el.scrollTop);
  assert.ok(offset < 800, "earlier result actually navigates");
  await by("thread-jump-latest").click();
  assert.ok(
    await timeline.evaluate(
      (el) => el.scrollHeight - el.scrollTop - el.clientHeight < 2,
    ),
  );
  assert.equal(await page.evaluate(() => window.synthetic.writes.length), 0);
  assert.ok((await by("thread-find-scope").innerText()).includes("已显示"));
  for (const privateText of [
    "privateparameter",
    "privateoutput",
    "hiddenuri",
    "truncatedtail",
    "Distinct text",
  ]) {
    await input.fill(privateText);
    await counted("无匹配");
    assert.equal(await selected.count(), 0);
  }
  await page.getByText(/inspect_workspace · 已完成/).click();
  // Even a manually expanded tool pane is not a searchable surface.
  await input.fill("privateoutput");
  await counted("无匹配");
  await input.fill("inspect_workspace");
  await counted("1 / 1 条");
  await input.fill("τέλοσ");
  await counted("1 / 1 条");
  await input.fill("[literal?]");
  await counted("1 / 1 条");
  await page.keyboard.press("Escape");
  assert.equal(await input.count(), 0);
  await page.waitForFunction(
    () =>
      document.querySelector('[data-testid="composer-input"]') ===
      document.activeElement,
  );
  assert.equal(await by("composer-input").inputValue(), "draft in A");
  await by("thread-find-toggle").click();
  await input.fill("scoped");
  await counted("1 / 3 条");
  await by("thread-B").click();
  await page.getByText("Distinct text", { exact: true }).waitFor();
  assert.equal(await input.count(), 0);
  assert.equal(await by("composer-input").inputValue(), "");
  await page.keyboard.press("Control+KeyK");
  await page.getByRole("dialog", { name: "查找会话" }).waitFor();
  await page.keyboard.press("Escape");
  await by("thread-A").click();
  assert.equal(await by("composer-input").inputValue(), "draft in A");
  await by("composer-input").fill("/usage");
  await by("composer-input").press("Enter");
  await by("usage-panel").waitFor();
  await page.waitForFunction(() =>
    window.synthetic.usage.some(([p, t]) => p === "project-a" && t === "A"),
  );
  assert.equal(await page.evaluate(() => window.synthetic.writes.length), 0);
  await page.keyboard.press("Escape");
  assert.equal(await by("composer-input").inputValue(), "");
  await by("composer-input").fill(
    "Continue this thread with one ordinary send",
  );
  await by("send").click();
  await releaseState(page).waitFor();
  await page.evaluate(() => {
    window.synthetic.emit({ type: "turn_started" });
    window.synthetic.emit({
      type: "preview",
      text: "new streamed scoped words",
    });
  });
  await page.getByText("new streamed scoped words", { exact: true }).waitFor();
  await page.setViewportSize({ width: 680, height: 530 });
  const drawer = page.locator('[data-nav-drawer="true"]');
  await drawer.waitFor();
  await page.keyboard.press("Control+KeyF");
  assert.equal(await input.count(), 0, "find must not open behind the drawer");
  assert.equal(await drawer.count(), 1, "find must not dismiss the drawer");
  await page.keyboard.press("Escape");
  await drawer.waitFor({ state: "hidden" });
  await page.keyboard.press("Control+KeyF");
  await input.fill("first scoped");
  await counted("1 / 1 条");
  const anchored = await timeline.evaluate((el) => el.scrollTop);
  await page.evaluate(() =>
    window.synthetic.emit({
      type: "preview",
      text: "new streamed scoped words\n\n" + "grow\n\n".repeat(105),
    }),
  );
  await page
    .getByText("grow", { exact: true })
    .first()
    .waitFor({ state: "attached" });
  assert.ok(
    Math.abs((await timeline.evaluate((el) => el.scrollTop)) - anchored) < 6,
  );
  assert.match(await selected.innerText(), /first scoped/);
  assert.ok(
    await by("composer-input").evaluate(
      (el) => el.getBoundingClientRect().bottom < innerHeight,
    ),
  );
  assert.deepEqual(errors, []);
  console.log(
    JSON.stringify({
      passed: true,
      evidence: [
        "current rendered literal scope",
        "tool title but not output/arguments",
        "hidden Markdown URL & clipped tail excluded",
        "paging keeps active selection",
        "keys and focus",
        "latest follow and stream pin",
        "workspace isolation",
        "narrow editor",
        "/usage is local",
      ],
    }),
  );
} finally {
  await browser.close();
}
