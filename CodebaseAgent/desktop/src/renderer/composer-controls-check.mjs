// Isolated renderer checks. Native TUI locking and real model-profile routing
// are verified by package acceptance and are not claimed by these bridge spies.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const path = process.env.CHROME_BIN;
assert(path, "Set CHROME_BIN to an isolated-use Chrome/Chromium executable");
const browser = await chromium.launch({
  executablePath: path,
  headless: true,
  args: [
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
  ],
});
const page = await browser.newPage({ viewport: { width: 1330, height: 870 } });
page.setDefaultTimeout(6000);
const checks = [];
try {
  await page.addInitScript(() => {
    const project = { id: "origin", path: "/fixture/root", name: "原工作区" };
    const linked = {
      id: "linked",
      path: "/fixture/linked-tree",
      name: "已有工作树",
    };
    let receiver,
      seq = 0,
      sidSeq = 0,
      configVersion = 1,
      nextReference,
      refuseResume = false,
      forceConflict = false,
      permission = "ask",
      effort = "low",
      explicitAvailable = true;
    const calls = {
      opens: [],
      sends: [],
      settings: 0,
      permissions: [],
      efforts: [],
      chooser: 0,
    };
    const sessions = new Map();
    const settings = () => ({
      diagnostic: "configured",
      permission,
      defaultProfile: "standard",
      version: String(configVersion),
      profiles: [
        {
          id: "standard",
          model: "Fixture",
          reasoning: { mode: "enabled", effort },
          reasoningLevels: ["low", "high"],
          credentialStatus: "not_required",
        },
        ...(explicitAvailable
          ? [{ id: "chosen", model: "Fixture", credentialStatus: "unverified" }]
          : []),
        {
          id: "no-secret",
          model: "Needs environment",
          credentialStatus: "env_missing",
        },
      ],
    });
    const emit = (id, event) =>
      receiver?.({ id, frame: { kind: "event", seq: ++seq, event } });
    window.composerFixture = {
      calls,
      resolveFile: (f) => nextReference?.(f),
      nextBusy: () => {
        refuseResume = true;
      },
      nextConfigConflict: () => {
        forceConflict = true;
      },
      removeChoice: () => {
        explicitAvailable = false;
      },
    };
    window.cba = {
      projects: async () => [project, linked],
      chooseProject: async () => linked,
      threads: async (pid, _start, _limit, archived) => ({
        threads:
          !archived && pid === "origin"
            ? [{ id: "saved-origin", title: "已保存的对话", updatedAt: 1 }]
            : [],
        nextOffset: null,
      }),
      catalogRevision: async (pid) => ({
        catalog: "a".repeat(64),
        project: pid ? "b".repeat(64) : null,
      }),
      archiveState: async () => "active",
      history: async () => ({
        entries: [{ id: "m-1", kind: "assistant", text: "已保存的消息" }],
        before: null,
        archiveState: "active",
      }),
      readUI: async () => ({ drafts: {}, theme: "light" }),
      saveUI: async () => {},
      onBeforeClose: () => () => {},
      onFrame: (cb) => {
        receiver = cb;
        return () => {
          receiver = undefined;
        };
      },
      settings: async () => {
        calls.settings++;
        return settings();
      },
      setPermission: async (_p, mode, version) => {
        calls.permissions.push({ mode, version });
        if (mode === "full_access") throw Error("confirmation_cancelled");
        if (forceConflict) {
          forceConflict = false;
          configVersion++;
          throw Error("stale_version");
        }
        assertFixtureVersion(version);
        permission = mode;
        configVersion++;
        return settings();
      },
      setReasoning: async (_p, profile, value, version) => {
        calls.efforts.push({ profile, value, version });
        if (forceConflict) {
          forceConflict = false;
          configVersion++;
          throw Error("version_conflict");
        }
        assertFixtureVersion(version);
        effort = value;
        configVersion++;
        return settings();
      },
      chooseReference: async () => {
        calls.chooser++;
        return new Promise((resolve) => {
          nextReference = resolve;
        });
      },
      skills: async () => ({ items: [], complete: true, diagnosticCount: 0 }),
      fileCandidates: async () => ({ status: "ready", items: [] }),
      openSession: async (pid, tid, profile) => {
        calls.opens.push({ pid, tid, profile });
        if (tid && refuseResume) {
          refuseResume = false;
          throw Error("thread_already_active");
        }
        if (profile === "chosen" && !explicitAvailable)
          throw Error("model_profile_unavailable");
        const id = "side-" + ++sidSeq,
          thread = tid || "generated-" + sidSeq;
        sessions.set(id, thread);
        return { id, projectId: pid, threadId: tid };
      },
      send: async (sid, text) => {
        calls.sends.push({ sid, text });
        const thread = sessions.get(sid);
        emit(sid, { type: "turn_started", thread, turn: 1 });
        emit(sid, { type: "input_recorded", turn: 1, thread, content: text });
        setTimeout(() => {
          emit(sid, {
            type: "assistant_committed",
            thread,
            turn: 1,
            content: "Fixture accepted.",
          });
          emit(sid, {
            type: "turn_result",
            thread,
            turn: 1,
            outcome: "completed",
          });
        }, 170);
      },
      reviewFiles: async () => ({
        kind: "not-repo",
        files: [],
        truncated: false,
      }),
    };
    function assertFixtureVersion(version) {
      if (version !== String(configVersion)) throw Error("version_conflict");
    }
  });
  await page.goto(
    new URL("../../dist/renderer/index.html", import.meta.url).href,
  );
  const by = (id) => page.getByTestId(id);
  const value = () => by("composer-input").inputValue();
  const stats = () => page.evaluate(() => window.composerFixture.calls);
  const waitFocus = (t) =>
    page.waitForFunction(
      (id) => document.activeElement?.dataset.testid === id,
      t,
    );
  const dismiss = () => page.keyboard.press("Escape");
  const selectModel = async (id) => {
    await by("composer-model").click();
    await by("composer-start-profile").selectOption(id);
    await dismiss();
  };
  const selectProject = async (name) => {
    await by("composer-project").click();
    await by("composer-project-option").filter({ hasText: name }).click();
  };

  await by("composer-input").waitFor();
  assert.equal(
    (await stats()).settings,
    0,
    "settings should not poll or load on mount",
  );
  await by("composer-add").focus();
  await page.keyboard.press("Enter");
  await waitFocus("composer-reference");
  await page.keyboard.press("ArrowDown");
  await waitFocus("composer-skills");
  await dismiss();
  await waitFocus("composer-add");
  await by("composer-add").click();
  await by("composer-skills").click();
  await page.getByRole("dialog", { name: "技能", exact: true }).waitFor();
  await dismiss();
  await waitFocus("composer-add");
  checks.push("keyboard popup, focus return, actual skills entry");

  await by("composer-input").fill("分析 这个");
  await by("composer-input").evaluate((e) => e.setSelectionRange(3, 3));
  await by("composer-add").click();
  await by("composer-reference").click();
  await page.evaluate(() =>
    window.composerFixture.resolveFile("src/测试 文件.rs"),
  );
  await waitFocus("composer-input");
  assert.equal(await value(), '分析 "src/测试 文件.rs" 这个');
  assert.equal((await stats()).sends.length, 0);
  await by("composer-add").click();
  await by("composer-reference").click();
  await by("composer-input").fill("较新的输入不能被迟到选择覆盖");
  await page.evaluate(() => window.composerFixture.resolveFile("old.rs"));
  await by("composer-add").waitFor();
  assert.equal(await value(), "较新的输入不能被迟到选择覆盖");
  checks.push(
    "caret reference is path-only, no send, stale chooser is ignored",
  );

  await by("composer-model").focus();
  await page.keyboard.press("Enter");
  await by("composer-start-profile").waitFor();
  if (
    await page
      .getByRole("dialog", { name: "模型配置", exact: true })
      .evaluate((e) => document.activeElement === e)
  )
    await page.keyboard.press("Tab");
  await waitFocus("composer-start-profile");
  assert(
    await page
      .getByRole("combobox", { name: "首次发送时", exact: true })
      .isVisible(),
  );
  assert.deepEqual(
    await by("composer-start-profile")
      .locator("option")
      .evaluateAll((o) => o.map((e) => [e.value, e.textContent, e.disabled])),
    [
      ["", "使用共享默认", false],
      ["standard", "Fixture · standard", false],
      ["chosen", "Fixture · chosen", false],
      ["no-secret", "Needs environment · 凭据未确认", true],
    ],
  );
  await by("composer-effort").selectOption("high");
  await page.waitForFunction(
    () => window.composerFixture.calls.efforts.length === 1,
  );
  await page.evaluate(() => window.composerFixture.nextConfigConflict());
  await by("composer-effort").selectOption("low");
  await page
    .getByRole("alert")
    .getByText(/共享配置已由其他客户端更新/)
    .waitFor();
  assert.equal(await by("composer-effort").inputValue(), "high");
  assert.equal((await stats()).efforts.length, 2);
  await by("composer-start-profile").selectOption("chosen");
  await dismiss();
  await waitFocus("composer-model");
  await by("composer-permission").click();
  await by("composer-default-permission").selectOption("full_access");
  await page.waitForFunction(
    () => window.composerFixture.calls.permissions.length === 1,
  );
  assert.equal(await by("composer-default-permission").inputValue(), "ask");
  await by("composer-default-permission").selectOption("auto");
  await page.waitForFunction(
    () =>
      document.querySelector('[data-testid="composer-default-permission"]')
        ?.value === "auto",
  );
  await dismiss();
  checks.push(
    "same-label models, no-credential guard, versioned effort, safe permission cancel",
  );

  await selectProject("已有工作树");
  await waitFocus("composer-input");
  assert.equal(await value(), "");
  await by("composer-input").fill("子工作区草稿");
  await by("composer-model").click();
  await by("composer-start-profile").waitFor();
  assert.equal(await by("composer-start-profile").inputValue(), "");
  await dismiss();
  await selectProject("原工作区");
  assert.equal(await value(), "较新的输入不能被迟到选择覆盖");
  await by("composer-model").click();
  await by("composer-start-profile").waitFor();
  assert.equal(await by("composer-start-profile").inputValue(), "chosen");
  await dismiss();
  checks.push(
    "project/worktree switch keeps independent draft and launch profile",
  );

  // At 820 the side rail and review compress the actual input column to about 320px.
  await page.setViewportSize({ width: 820, height: 650 });
  await by("review-toggle").click();
  const visibleLabel = (id) =>
    by(id).locator(":scope > span:visible").innerText();
  assert.equal(await visibleLabel("composer-model"), "模型");
  assert.equal(await visibleLabel("composer-permission"), "默认权限");
  const footerFit = await page.locator(".composer-toolbar").evaluate((bar) => {
    const viewport = bar.getBoundingClientRect();
    return (
      viewport.width < 390 &&
      [...bar.querySelectorAll("button")].every((b) => {
        const r = b.getBoundingClientRect();
        return r.left >= viewport.left - 1 && r.right <= viewport.right + 1;
      })
    );
  });
  assert.equal(
    footerFit,
    true,
    "fresh toolbar controls must stay within the compressed three-panel column",
  );
  await by("composer-permission").click();
  await page
    .getByRole("dialog", { name: "新会话默认权限", exact: true })
    .waitFor();
  await dismiss();
  await by("review-toggle").click();
  await page.setViewportSize({ width: 1330, height: 870 });
  checks.push(
    "compressed fresh toolbar has clear model and default permission actions",
  );

  await by("composer-input").fill("中文首发");
  const composerBox = () => page.locator(".composer").boundingBox();
  const before = await composerBox();
  await by("composer-input").evaluate((e) => {
    e.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: "Enter",
        isComposing: true,
        bubbles: true,
        cancelable: true,
      }),
    );
  });
  assert.equal((await stats()).opens.length, 0, "IME Enter must not submit");
  await by("composer-input").press("Enter");
  await page.getByText("Fixture accepted.", { exact: true }).waitFor();
  const after = await composerBox();
  assert(after && before);
  assert(Math.abs(after.x - before.x) <= 8);
  assert(Math.abs(after.y + after.height - before.y - before.height) <= 8);
  assert.deepEqual((await stats()).opens[0], {
    pid: "origin",
    tid: undefined,
    profile: "chosen",
  });
  assert.deepEqual(
    (await stats()).sends.map((o) => o.text),
    ["中文首发"],
  );
  assert.equal(await by("composer-permission").count(), 0);
  await by("composer-model").click();
  await page.getByText(/不会立刻替换该连接/).waitFor();
  assert.equal(await by("composer-start-profile").count(), 0);
  await dismiss();
  checks.push(
    "IME gate, first-send anchors, actual launch argument, connected model read scope",
  );

  await by("thread-saved-origin").click();
  await page.getByText("已保存的消息", { exact: true }).waitFor();
  await by("composer-model").click();
  await page
    .getByRole("combobox", { name: "下次续写时", exact: true })
    .waitFor();
  await by("composer-start-profile").selectOption("chosen");
  await dismiss();
  await by("composer-input").fill("恢复到原来的一条");
  await page.evaluate(() => window.composerFixture.nextBusy());
  await by("send").click();
  await by("writer-conflict").waitFor();
  assert.equal(await value(), "恢复到原来的一条");
  assert.equal((await stats()).sends.length, 1);
  await page.evaluate(() => window.composerFixture.removeChoice());
  await by("send").click();
  await page
    .getByRole("alert")
    .getByText(/选择的模型配置已无法打开/)
    .waitFor();
  assert.equal(await value(), "恢复到原来的一条");
  await selectModel("");
  await by("send").click();
  await page.getByText("Fixture accepted.", { exact: true }).waitFor();
  const result = await stats();
  assert.deepEqual(result.opens.slice(1), [
    { pid: "origin", tid: "saved-origin", profile: "chosen" },
    { pid: "origin", tid: "saved-origin", profile: "chosen" },
    { pid: "origin", tid: "saved-origin", profile: undefined },
  ]);
  assert.deepEqual(
    result.sends.map((o) => o.text),
    ["中文首发", "恢复到原来的一条"],
  );
  assert.equal(await value(), "");
  checks.push(
    "busy and stale profile retain draft, retry only sends original ID once",
  );

  for (const [width, height] of [
    [1330, 870],
    [820, 650],
    [680, 510],
  ]) {
    await page.setViewportSize({ width, height });
    if (width === 820) await by("review-toggle").click();
    const backdrop = page.getByRole("button", {
      name: "关闭侧栏",
      exact: true,
    });
    if (await backdrop.isVisible()) await backdrop.click();
    await by("composer-model").click();
    await page.getByRole("dialog", { name: "模型配置", exact: true }).waitFor();
    assert(
      await page.evaluate(() => {
        const popup = document
          .querySelector(".compose-popup")
          .getBoundingClientRect();
        const tool = document
          .querySelector(".composer-toolbar")
          .getBoundingClientRect();
        const send = document
          .querySelector('[data-testid="send"]')
          .getBoundingClientRect();
        return (
          popup.left >= 0 &&
          popup.right <= innerWidth &&
          popup.top >= 0 &&
          popup.bottom < send.bottom &&
          send.right <= tool.right + 1 &&
          document.documentElement.scrollWidth === innerWidth
        );
      }),
      "narrow popup and actions remain in bounds",
    );
    await dismiss();
  }
  checks.push("narrow and stacked review popup bounds");
  console.log(JSON.stringify({ passed: true, checks }));
} finally {
  await browser.close();
}
