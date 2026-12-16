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
    const pendingOnly =
      new URLSearchParams(location.search).get("density") === "pending";
    let receiver,
      seq = 0,
      sidSeq = 0,
      configVersion = 1,
      nextReference,
      refuseResume = false,
      forceConflict = false,
      permission = "ask",
      defaultProfile = pendingOnly ? null : "standard",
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
    const sessionModes = new Map();
    const settings = () => ({
      diagnostic: "configured",
      permission,
      defaultProfile,
      version: String(configVersion),
      profiles: [
        {
          id: "standard",
          model: "Fixture",
          service: "service-12345",
          backend: "OpenAI API SDK",
          reasoning: { mode: "enabled", effort },
          reasoningLevels: ["legacy-only"],
          reasoningChoices: [
            { value: "low", mode: "enabled", effort: "low" },
            { value: "high", mode: "enabled", effort: "high" },
          ],
          reasoningSource: "declared",
          credentialStatus: "not_required",
        },
        ...(explicitAvailable
          ? [
              {
                id: "chosen",
                model: "Fixture",
                service: "service-67890",
                backend: "OpenCode Go",
                credentialStatus: "unverified",
                reasoningChoices: [],
                reasoningSource: "unknown",
              },
            ]
          : []),
        {
          id: "no-secret",
          model: "需要环境变量",
          credentialStatus: "env_missing",
        },
        {
          id: "chatgpt-ready",
          model: "Ready account fixture",
          service: "service-22222",
          serviceLabel: "ChatGPT fixture",
          credentialStatus: "siwc_ready",
        },
        {
          id: "chatgpt-needs-login",
          model: "Reauthorize account fixture",
          service: "service-33333",
          serviceLabel: "ChatGPT fixture 2",
          credentialStatus: "siwc_needs_login",
        },
        {
          id: "embed-verified",
          model: "Embedding fixture",
          credentialStatus: "not_required",
        },
        ...Array.from({ length: 18 }, (_, i) => ({
          id: "optional-" + i,
          model: "Optional " + i,
          service: "Other fixture provider",
          credentialStatus: "not_required",
        })),
        ...Array.from({ length: 133 }, (_, i) => ({
          id: "tts-unverified-" + i,
          model: "TTS fixture " + i,
          credentialStatus: "unknown",
        })),
      ].filter(
        (model) =>
          !pendingOnly ||
          ["env_missing", "unknown"].includes(model.credentialStatus),
      ),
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
    window.clew = {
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
        await new Promise((resolve) => setTimeout(resolve, 70));
        return settings();
      },
      modelSettings: async () => ({
        ...settings(),
        status: "configured",
        services: [],
        providers: [],
      }),
      setProfile: async (_p, id, version) => {
        assertFixtureVersion(version);
        defaultProfile = id;
        configVersion++;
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
      chooseDraftPermission: async (mode) => {
        calls.permissions.push({ mode });
        if (mode === "full_access") throw Error("confirmation_cancelled");
        if (forceConflict) {
          forceConflict = false;
          throw Error("stale_permission_mode");
        }
        return { mode };
      },
      sessionPermission: async (sid) => ({
        mode: sessionModes.get(sid) || "ask",
        version: 0,
        autoAvailable: true,
      }),
      threadPermission: async () => ({ mode: "ask" }),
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
      openSession: async (pid, tid, profile, draftPermission) => {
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
        sessionModes.set(id, draftPermission?.mode || "ask");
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
  const modelPanel = () =>
    page.getByRole("dialog", { name: "模型配置", exact: true });
  const profileOption = (id) =>
    by("composer-profile-option").and(
      page.locator('[data-value="' + id + '"]'),
    );
  const effortOption = (id) =>
    by("composer-effort-option").and(page.locator('[data-value="' + id + '"]'));
  const permissionOption = (id) =>
    by("composer-permission-option").and(
      page.locator('[data-value="' + id + '"]'),
    );
  const selectModel = async (id) => {
    await by("composer-model").click();
    const option = profileOption(id);
    await option.waitFor();
    await page.waitForFunction(
      (id) =>
        [
          ...document.querySelectorAll(
            '[data-testid="composer-profile-option"]',
          ),
        ].some(
          (option) =>
            option.dataset.value === id &&
            option.getAttribute("aria-disabled") !== "true",
        ),
      id,
    );
    await option.click();
    await modelPanel().waitFor({ state: "hidden" });
    await waitFocus("composer-input");
  };
  const selectProject = async (name) => {
    await by("composer-project").click();
    await by("composer-project-option").filter({ hasText: name }).click();
  };

  await by("composer-input").waitFor();
  assert.equal(
    (await stats()).settings,
    1,
    "initial project loads exactly one snapshot for visible composer settings",
  );
  const permission = by("composer-permission");
  const compactPermission = permission.locator(".compose-permission-icon");
  const widePermission = permission.locator(":scope > span");
  const assertToolbarFit = () =>
    page.locator(".composer-toolbar").evaluate((bar) => {
      const toolbar = bar.getBoundingClientRect();
      const buttons = [...bar.querySelectorAll("button")].map((button) =>
        button.getBoundingClientRect(),
      );
      return buttons.every(
        (button, index) =>
          button.left >= toolbar.left - 1 &&
          button.right <= toolbar.right + 1 &&
          buttons
            .slice(index + 1)
            .every(
              (next) =>
                button.right <= next.left + 1 ||
                next.right <= button.left + 1 ||
                button.bottom <= next.top + 1 ||
                next.bottom <= button.top + 1,
            ),
      );
    });
  assert.equal(await widePermission.isVisible(), true);
  await by("review-toggle").click();
  const splitter = page.locator(".splitter.review");
  const dragSplit = async (dx) => {
    const box = await splitter.boundingBox();
    assert(box, "right workspace splitter must be visible");
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2 + dx, box.y + box.height / 2, {
      steps: 8,
    });
    await page.mouse.up();
  };
  // Drag to just inside the split limit, not into the intentional fullscreen overshoot.
  const maximumDrag = await splitter.evaluate((el) => {
    const app = el.closest(".app");
    const panel = app.querySelector(".right-workspace");
    const sidebar =
      app.querySelector(".sidebar")?.getBoundingClientRect().width ?? 0;
    const min = parseFloat(
      getComputedStyle(app).getPropertyValue("--review-chat-min"),
    );
    return Math.ceil(
      panel.getBoundingClientRect().width + sidebar + min - app.clientWidth,
    );
  });
  const halfway = Math.round(maximumDrag * 0.65);
  await dragSplit(halfway);
  assert(
    await assertToolbarFit(),
    "no controls overlap in an intermediate split",
  );
  await dragSplit(maximumDrag - halfway);
  assert(
    await compactPermission.isVisible(),
    "permission icon visible at narrow split",
  );
  assert.equal(await widePermission.isVisible(), false);
  assert(await assertToolbarFit(), "no controls overlap at narrow split");
  assert.equal(
    await permission.getAttribute("title"),
    await permission.getAttribute("aria-label"),
  );
  await permission.focus();
  await page.keyboard.press("Enter");
  await page.getByRole("dialog", { name: "新会话权限", exact: true }).waitFor();
  await dismiss();
  await waitFocus("composer-permission");
  await dragSplit(-maximumDrag);
  assert(
    await widePermission.isVisible(),
    "permission label returns when dragged wider",
  );
  assert.equal(await compactPermission.isVisible(), false);
  assert(
    await assertToolbarFit(),
    "no controls overlap when split is restored",
  );
  await by("review-toggle").click();
  checks.push(
    "splitter live drag collapses permission with no overlap and restores its label",
  );
  if (process.env.ONLY_COMPOSER_SPLIT === "1") {
    console.log(checks[0]);
    await browser.close();
    process.exit(0);
  }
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
  assert.equal(
    (await stats()).settings,
    1,
    "draft edits and opening other controls do not refresh settings",
  );
  assert.match(await by("composer-reasoning").innerText(), /思考 低/);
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
  const search = by("composer-model-search");
  const choices = by("composer-start-profile");
  const results = by("composer-model-results");
  await waitFocus("composer-model-search");
  await profileOption("").waitFor();
  assert(
    await page
      .getByRole("listbox", { name: "首次发送时", exact: true })
      .isVisible(),
  );
  assert.equal(await profileOption("").getAttribute("aria-selected"), "true");
  assert.equal(
    await choices
      .getByRole("group", { name: "OpenAI API" })
      .getByRole("option")
      .count(),
    1,
  );
  assert.equal(
    await choices
      .getByRole("group", { name: "OpenCode Go" })
      .getByRole("option")
      .count(),
    1,
  );
  assert.doesNotMatch(await choices.innerText(), /service-\d+/);
  assert.deepEqual(
    (
      await choices
        .getByRole("option")
        .evaluateAll((o) =>
          o.map((e) => [e.dataset.value, e.querySelector("b")?.textContent]),
        )
    ).slice(0, 3),
    [
      ["", "使用共享默认"],
      ["standard", "Fixture · standard"],
      ["chosen", "Fixture · chosen"],
    ],
  );
  assert.equal(
    await profileOption("embed-verified").count(),
    1,
    "do not hide a profile based on name",
  );
  assert(
    await choices.evaluate((list) => {
      const box = list
        .closest("[data-testid=composer-model-results]")
        .getBoundingClientRect();
      return [...list.querySelectorAll('[role="option"]')]
        .slice(0, 3)
        .every((row) => {
          const bounds = row.getBoundingClientRect();
          return bounds.top >= box.top - 1 && bounds.bottom <= box.bottom + 1;
        });
    }),
    "ordinary desktop height shows the default and two choices completely",
  );
  const unavailable = by("composer-unavailable-trigger");
  assert.equal(await unavailable.getAttribute("aria-expanded"), "false");
  assert.match(await unavailable.innerText(), /135/);
  await page.keyboard.press("Tab");
  await waitFocus("composer-start-profile");
  await page.keyboard.press("End");
  assert(
    await results.evaluate(
      (e) => e.scrollTop > 0 && e.clientHeight < e.scrollHeight,
    ),
  );
  await page.keyboard.press("Home");
  await page.keyboard.press("Shift+Tab");
  await waitFocus("composer-model-search");
  // Native regression: disclosure opened and closed just before the user searches.
  // From the model listbox, the next Tab reveals the disclosure, not a nested scroller.
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await waitFocus("composer-unavailable-trigger");
  await page.keyboard.press("Enter");
  assert.equal(await unavailable.getAttribute("aria-expanded"), "true");
  assert.equal(await by("composer-unavailable-profile").count(), 135);
  const pendingCapacity = await results.evaluate((el) => {
    const pending = el.querySelector(".compose-choice-unavailable-list");
    const available = el.querySelector(".compose-choice-list");
    const children = [...pending.children];
    el.scrollTop = el.scrollHeight;
    const r = el.getBoundingClientRect();
    return {
      pendingIsScroll: /scroll|auto/.test(getComputedStyle(pending).overflowY),
      availableIsScroll: /scroll|auto/.test(
        getComputedStyle(available).overflowY,
      ),
      visible: children.filter((e) => {
        const b = e.getBoundingClientRect();
        return b.top >= r.top - 1 && b.bottom <= r.bottom + 1;
      }).length,
      lastVisible:
        children.at(-1).getBoundingClientRect().bottom <= r.bottom + 1,
    };
  });
  assert.deepEqual(
    [
      pendingCapacity.pendingIsScroll,
      pendingCapacity.availableIsScroll,
      pendingCapacity.lastVisible,
    ],
    [false, false, true],
  );
  assert(
    pendingCapacity.visible >= 5,
    "opened group must use the overall menu height",
  );
  await unavailable.click();
  await search.fill("环境变量");
  assert.equal(await choices.getByRole("option").count(), 0);
  assert.equal(await unavailable.getAttribute("aria-expanded"), "true");
  assert.equal(await by("composer-unavailable-profile").count(), 1);
  const missing = by("composer-unavailable-profile").and(
    page.locator('[data-value="no-secret"]'),
  );
  await missing.waitFor();
  assert.match(await missing.innerText(), /缺少所需的环境凭据/);
  await search.press("Enter");
  assert(await modelPanel().isVisible());
  await search.fill("ChatGPT fixture");
  assert.equal(
    await choices
      .getByRole("group", { name: "ChatGPT fixture" })
      .getByRole("option")
      .count(),
    1,
  );
  assert.equal(await profileOption("chatgpt-ready").count(), 1);
  assert.equal(await profileOption("chatgpt-needs-login").count(), 0);
  assert.match(
    await by("composer-unavailable-profile").innerText(),
    /ChatGPT 账号需要重新授权/,
  );
  await search.fill("OpenCode Go");
  assert.equal(await choices.getByRole("group").count(), 1);
  assert.equal(await profileOption("chosen").count(), 1);
  await search.fill("CHOSEN");
  await search.evaluate((e) => {
    e.dispatchEvent(
      new CompositionEvent("compositionstart", { bubbles: true }),
    );
    e.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: "Enter",
        bubbles: true,
        cancelable: true,
      }),
    );
    e.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: "Enter",
        keyCode: 229,
        bubbles: true,
        cancelable: true,
      }),
    );
    e.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true }));
  });
  assert(await modelPanel().isVisible(), "IME Enter must not select");
  assert.equal(
    (await stats()).sends.length,
    0,
    "model search never submits the message",
  );
  await search.press("ArrowDown");
  await waitFocus("composer-start-profile");
  await page.keyboard.press("Enter");
  await modelPanel().waitFor({ state: "hidden" });
  await waitFocus("composer-input");
  assert.equal(await value(), "较新的输入不能被迟到选择覆盖");
  checks.push(
    "scoped model search, visibly selected, bounded list, collapsed credential group, Unicode and IME",
  );
  if (process.argv.includes("--picker-only")) {
    console.log(`Composer picker passed ${checks.length} checks.`);
    await browser.close();
    process.exit(0);
  }

  await selectModel("");
  await by("composer-reasoning").click();
  await page.getByRole("dialog", { name: "思考等级", exact: true }).waitFor();
  assert.equal(
    await by("composer-start-profile").count(),
    0,
    "effort has an independent popover",
  );
  await waitFocus("composer-effort-option");
  assert.equal(await effortOption("low").getAttribute("aria-pressed"), "true");
  assert.equal(
    await effortOption("legacy-only").count(),
    0,
    "both selectors must read the new typed choice values, not stale legacy levels",
  );
  await effortOption("high").click();
  await page.waitForFunction(
    () => window.composerFixture.calls.efforts.length === 1,
  );
  await page.waitForFunction(
    () =>
      document
        .querySelector(
          '[data-testid="composer-effort-option"][data-value="high"]',
        )
        ?.getAttribute("aria-pressed") === "true",
  );
  await page.evaluate(() => window.composerFixture.nextConfigConflict());
  await effortOption("low").click();
  await page
    .getByRole("alert")
    .getByText(/会话权限已变化/)
    .waitFor();
  assert.equal(await effortOption("high").getAttribute("aria-pressed"), "true");
  assert.equal((await stats()).efforts.length, 2);
  await dismiss();
  await waitFocus("composer-reasoning");
  assert.match(await by("composer-reasoning").innerText(), /思考 高/);
  await selectModel("chosen");
  await by("composer-reasoning").click();
  await page.getByText(/没有已声明的可调等级/).waitFor();
  assert.equal(await by("composer-effort").count(), 0);
  await dismiss();

  await by("settings").click();
  const settingsPage = by("settings-page");
  await settingsPage.waitFor();
  assert.equal(
    await settingsPage
      .getByRole("tab", { name: "模型与接入", exact: true })
      .getAttribute("aria-selected"),
    "true",
  );
  const sharedSetting = by("settings-default-model");
  await sharedSetting.waitFor();
  const highChoice = by("settings-reasoning").locator('[value="high"]');
  assert.equal(await highChoice.count(), 1);
  assert.equal(
    await by("settings-reasoning").locator('[value="legacy-only"]').count(),
    0,
  );
  assert.match(
    await sharedSetting.locator('[value="no-secret"]').innerText(),
    /缺凭据/,
  );
  await sharedSetting.selectOption("no-secret");
  await settingsPage.getByText(/设为默认不会补上凭据/).waitFor();
  assert.equal(await by("settings-reasoning").count(), 0);
  const beforeSettingsClose = (await stats()).settings;
  await dismiss();
  await settingsPage.waitFor({ state: "hidden" });
  assert.match(
    await by("composer-model").innerText(),
    /Fixture · chosen/,
    "explicit launch override must survive shared default edits",
  );
  assert.equal((await stats()).settings, beforeSettingsClose);
  await selectModel("");
  assert.match(await by("composer-model").innerText(), /需要环境变量/);
  await by("settings").click();
  await sharedSetting.selectOption("standard");
  await by("settings-reasoning").waitFor();
  assert.equal(await by("settings-reasoning").inputValue(), "high");
  const afterRestore = (await stats()).settings;
  await dismiss();
  await settingsPage.waitFor({ state: "hidden" });
  assert.match(await by("composer-reasoning").innerText(), /思考 高/);
  assert.equal(
    (await stats()).settings,
    afterRestore,
    "confirmed settings snapshot updates toolbar without a second read",
  );
  await selectModel("chosen");
  checks.push(
    "settings distinguish shared model, credential status, and per-profile declared effort",
  );

  await by("composer-permission").click();
  await page.waitForFunction(
    () => document.activeElement?.dataset.value === "ask",
  );
  assert.equal(
    await permissionOption("ask").getAttribute("aria-pressed"),
    "true",
  );
  assert.match(
    await permissionOption("full_access").innerText(),
    /禁用的操作仍受限制/,
  );
  await page.waitForFunction(
    () =>
      document
        .querySelector(
          '[data-testid="composer-permission-option"][data-value="full_access"]',
        )
        ?.getAttribute("aria-disabled") !== "true",
  );
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.waitForFunction(
    () => window.composerFixture.calls.permissions.length === 1,
  );
  assert.equal(
    await permissionOption("ask").getAttribute("aria-pressed"),
    "true",
  );
  assert.equal(
    await permissionOption("full_access").getAttribute("aria-pressed"),
    "false",
  );
  await page.evaluate(() => window.composerFixture.nextConfigConflict());
  await permissionOption("auto").click();
  await page
    .getByRole("alert")
    .getByText(/共享配置已由其他客户端更新/)
    .waitFor();
  assert.equal(
    await permissionOption("ask").getAttribute("aria-pressed"),
    "true",
  );
  assert.equal(
    (await stats()).permissions.length,
    2,
    "never automatically retry a policy write",
  );
  await permissionOption("auto").click();
  await permissionOption("auto").waitFor({ state: "hidden" });
  await waitFocus("composer-permission");
  assert.equal(
    await by("composer-permission").locator("span").innerText(),
    "自动审核",
  );
  await by("composer-permission").click();
  await page.waitForFunction(
    () => document.activeElement?.dataset.value === "auto",
  );
  await by("composer-input").click();
  await page
    .getByRole("dialog", { name: "新会话权限", exact: true })
    .waitFor({ state: "hidden" });
  await waitFocus("composer-input");
  checks.push(
    "versioned shared effort, policy keyboard selection, confirmation cancel and explicit conflict retry",
  );

  await selectProject("已有工作树");
  await waitFocus("composer-input");
  assert.equal(await value(), "");
  await by("composer-input").fill("子工作区草稿");
  await by("composer-model").click();
  await by("composer-start-profile").waitFor();
  assert.equal(await profileOption("").getAttribute("aria-selected"), "true");
  await dismiss();
  await selectProject("原工作区");
  assert.equal(await value(), "较新的输入不能被迟到选择覆盖");
  await by("composer-model").click();
  await by("composer-start-profile").waitFor();
  assert.equal(
    await profileOption("chosen").getAttribute("aria-selected"),
    "true",
  );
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
  assert.equal(
    await by("composer-permission").locator("span").isVisible(),
    false,
  );
  assert.equal(
    await by("composer-permission")
      .locator(".compose-permission-icon")
      .isVisible(),
    true,
  );
  assert.match(
    await by("composer-permission").getAttribute("aria-label"),
    /自动审核/,
  );
  assert.match(await visibleLabel("composer-reasoning"), /^思考/);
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
  const permissionPanel = page.getByRole("dialog", {
    name: "新会话权限",
    exact: true,
  });
  await permissionPanel.waitFor();
  assert.equal(await permissionPanel.evaluate((el) => el.style.height), "");
  await permissionOption("full_access").waitFor();
  await dismiss();

  await selectModel("");
  const searchGeometry = [];
  for (const [width, height, theme] of [
    [1330, 870, "light"],
    [820, 650, "dark"],
    [680, 510, "dark"],
    [680, 510, "light"],
  ]) {
    await page.setViewportSize({ width, height });
    await page.evaluate((theme) => {
      document.documentElement.dataset.theme = theme;
    }, theme);
    const closeNav = page.getByRole("button", {
      name: "关闭侧栏",
      exact: true,
    });
    if (await closeNav.isVisible()) await closeNav.click();
    await by("composer-model").click();
    await by("composer-model-search").waitFor();
    await page.waitForFunction(
      () =>
        document
          .querySelector(
            '[data-testid="composer-profile-option"][data-value=""]',
          )
          ?.getAttribute("aria-disabled") !== "true",
    );
    assert.equal(await by("composer-effort").count(), 0);
    const readGeometry = () =>
      modelPanel().evaluate((el) => {
        const panel = el.getBoundingClientRect();
        const list = el.querySelector(".compose-model-results");
        const input = el.querySelector('input[type="search"]');
        const search = input.getBoundingClientRect();
        return {
          left: panel.left,
          top: panel.top,
          right: panel.right,
          bottom: panel.bottom,
          viewport: innerWidth,
          contentHeight: list.scrollHeight,
          listHeight: list.clientHeight,
          listBottom: list.getBoundingClientRect().bottom,
          searchY: search.top,
          panelScroll: el.scrollTop,
          inputFocused: document.activeElement === input,
        };
      });
    const result = await readGeometry();
    assert(
      result.left >= 0 &&
        result.top >= 0 &&
        result.right <= result.viewport + 1 &&
        result.contentHeight > result.listHeight &&
        result.listHeight >= 64 &&
        result.listHeight >= 180 &&
        result.listBottom <= result.bottom + 1,
      "the single results pane uses the available height: " +
        JSON.stringify(result),
    );
    await results.hover();
    await page.mouse.wheel(0, 210);
    await page.waitForFunction(
      () => document.querySelector(".compose-model-results")?.scrollTop > 0,
    );
    assert.equal(
      (await readGeometry()).panelScroll,
      0,
      "wheel must stay in results",
    );

    const variants = [];
    for (const keyword of [
      "环境变量",
      "model that does not exist",
      "CHOSEN",
      "",
    ]) {
      await search.fill(keyword);
      const state = await readGeometry();
      variants.push(state.searchY);
      assert.equal(
        state.searchY,
        result.searchY,
        "search moved while filtering at " + width + " / " + theme,
      );
      assert.equal(state.top, result.top);
      assert.equal(state.bottom, result.bottom);
      assert.equal(state.panelScroll, 0);
      assert(state.inputFocused, "filtering moved input focus");
      assert.equal(
        state.listBottom,
        result.listBottom,
        "result viewport moved while filtering",
      );
    }
    searchGeometry.push({
      width,
      height,
      theme,
      searchY: result.searchY,
      listHeight: result.listHeight,
      variants,
    });
    await dismiss();
  }
  await by("review-toggle").click();
  await page.setViewportSize({ width: 1330, height: 870 });
  if (!(await by("thread-saved-origin").isVisible()))
    await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
  checks.push(
    "compressed fresh toolbar has clear model and default permission actions",
    "single model scrollbar and search coordinates remain stable in four layouts",
  );

  await selectModel("chosen");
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
  assert.match(
    await by("composer-permission").getAttribute("aria-label"),
    /^会话权限/,
  );
  await by("composer-model").click();
  await page.getByText(/不会立刻替换该连接/).waitFor();
  assert.equal(await by("composer-start-profile").count(), 0);
  assert.equal(await modelPanel().evaluate((el) => el.style.height), "");
  await dismiss();
  assert.equal(
    await by("composer-reasoning").innerText(),
    "思考",
    "live connection must not impersonate the stored shared level",
  );
  await by("composer-reasoning").click();
  await page.getByText("此会话尚未报告思考配置。", { exact: true }).waitFor();
  assert.equal(await effortOption("high").count(), 0);
  await dismiss();
  checks.push(
    "IME gate, first-send anchors, actual launch argument, connected model read scope",
  );

  await by("thread-saved-origin").click();
  await page.getByText("已保存的消息", { exact: true }).waitFor();
  await by("composer-model").click();
  await page
    .getByRole("listbox", { name: "下次续写时", exact: true })
    .waitFor();
  await profileOption("chosen").click();
  await modelPanel().waitFor({ state: "hidden" });
  await waitFocus("composer-input");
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
  await by("composer-model").click();
  await modelPanel()
    .getByRole("status")
    .getByText(/原选项 chosen 已无法选择/)
    .waitFor();
  await profileOption("").click();
  await modelPanel().waitFor({ state: "hidden" });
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
  const firstPageDensity = [];
  for (const [width, height, theme] of [
    [420, 420, "light"],
    [680, 510, "dark"],
    [820, 650, "dark"],
    [1330, 870, "light"],
  ]) {
    await page.setViewportSize({ width, height });
    await page.goto(
      new URL("../../dist/renderer/index.html?density=pending", import.meta.url)
        .href,
    );
    await by("composer-input").waitFor();
    await page.evaluate(
      (theme) => (document.documentElement.dataset.theme = theme),
      theme,
    );
    const closeNav = page.getByRole("button", {
      name: "关闭侧栏",
      exact: true,
    });
    if (await closeNav.isVisible()) await closeNav.click();
    await by("composer-model").click();
    await waitFocus("composer-model-search");
    const beforeSearch = await search.boundingBox();
    await by("composer-unavailable-trigger").click();
    await by("composer-unavailable-profile").first().waitFor();
    assert.equal(
      await profileOption("").locator("small").innerText(),
      "未设置",
    );
    assert.equal(await choices.getByRole("option").count(), 1);
    const density = await modelPanel().evaluate((el) => {
      const viewport = el
        .querySelector(".compose-model-results")
        .getBoundingClientRect();
      const rows = Array.from(
        el.querySelectorAll('[data-testid="composer-unavailable-profile"]'),
      );
      return {
        complete: rows.filter((row) => {
          const r = row.getBoundingClientRect();
          return r.top >= viewport.top - 1 && r.bottom <= viewport.bottom + 1;
        }).length,
        height: rows[0].getBoundingClientRect().height,
        clips: el.scrollTop,
        scopeCopies: el.innerText.match(/首次发送时/g)?.length || 0,
        reasons: rows
          .slice(0, 2)
          .map((row) => row.querySelector("small").innerText),
      };
    });
    assert(
      density.complete >= 4,
      width + "×" + height + ": " + JSON.stringify(density),
    );
    assert.equal(density.scopeCopies, 1);
    assert.equal(density.clips, 0);
    assert.deepEqual(density.reasons, [
      "缺少所需的环境凭据",
      "桌面未能确认凭据",
    ]);
    assert.equal((await search.boundingBox()).y, beforeSearch.y);
    await search.fill("TTS fixture 131");
    assert.equal((await search.boundingBox()).y, beforeSearch.y);
    assert.equal(await by("composer-unavailable-profile").count(), 1);
    firstPageDensity.push({
      width,
      height,
      theme,
      complete: density.complete,
      rowHeight: density.height,
    });
    await dismiss();
  }
  checks.push(
    "no shared default is explicit; each credential reason and at least four complete rows stay readable without moving the search header",
  );
  console.log(
    JSON.stringify({
      passed: true,
      checks,
      searchGeometry,
      firstPageDensity,
    }),
  );
} finally {
  await browser.close();
}
