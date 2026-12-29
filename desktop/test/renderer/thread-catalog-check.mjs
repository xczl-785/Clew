// Synthetic desktop UI to exercise list/state ordering, no actual local files.
import { openThreadMenu, releaseState } from "../e2e/thread-menu.mjs";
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
  viewport: { width: 920, height: 710 },
  colorScheme: "light",
});
page.setDefaultTimeout(7000);
const errors = [];
page.on("pageerror", (e) => {
  errors.push(String(e));
  console.error(e.message);
});
try {
  await page.addInitScript(() => {
    const project = {
      id: "p",
      path: "/isolated/fixture-project",
      name: "Fixture Project",
    };
    const fixture = {
      known: false,
      otherKnown: false,
      holdArchive: false,
      finishArchive: null,
      holdActivePage: false,
      finishActivePage: null,
      removed: false,
      holdDiscovery: false,
      archived: false,
      archiveAttempts: 0,
      externalWriter: false,
      desktopWriter: false,
      stalled: null,
      refresh: 0,
      historyRead: 0,
      opened: 0,
      sends: 0,
      releases: 0,
      newSession: false,
      catalogTick: 0,
    };
    window.fixture = fixture;
    let saved = { drafts: {}, archivedThreads: ["p:legacy-hidden"] };
    let receive,
      seq = 0;
    const workingModel = {
      profile: "fixture",
      model: "fixture-model",
      name: "Fixture model",
      reasoning: { mode: "off" },
    };
    const modelSettings = () => ({
      version: "1",
      status: "configured",
      diagnostic: "configured",
      workingModel,
      defaultProfile: "fixture",
      permission: "ask",
      providers: [],
      profiles: [
        {
          id: "fixture",
          service: "fixture-sdk",
          model: "fixture-model",
          displayName: "Fixture model",
          credentialStatus: "not_required",
          contextWindowTokens: 65536,
          maxOutputTokens: 4096,
          contextMode: "manual",
          compactThresholdMode: "manual",
          protocol: "responses",
          visible: true,
        },
      ],
      services: [
        {
          id: "fixture-sdk",
          backend: "openai_sdk",
          displayName: "Fixture SDK",
          authKind: "none",
          visible: true,
          connected: true,
        },
      ],
    });
    const emit = (event) =>
      receive?.({ id: "writer", frame: { kind: "event", seq: ++seq, event } });
    window.clew = {
      onBrowserPreview: () => () => {},
      peerInbox: async () => ({ items: [], hasMore: false }),
      messageActions: async () => [],
      settings: async () => modelSettings(),
      modelSettings: async () => modelSettings(),
      threadPermission: async () => ({ mode: "ask" }),
      sessionPermission: async () => ({ mode: "ask", version: 1 }),
      desktopSources: async () => ({ platform: "darwin", sources: [] }),
      pluginsSettings: async () => ({ version: "1", items: [] }),
      pluginsExternalUpdateStatus: async () => [],
      catalogRevision: async (id) => ({
        catalog: [fixture.known, fixture.catalogTick].join(":"),
        project: id ? [fixture.newSession, fixture.archived].join(":") : null,
      }),
      projects: async () => {
        fixture.refresh++;
        const snapshot = [
          ...(fixture.known && !fixture.removed ? [project] : []),
          ...(fixture.otherKnown
            ? [
                {
                  id: "q",
                  name: "Other Project",
                  path: "/isolated/other-project",
                },
              ]
            : []),
        ];
        if (fixture.holdDiscovery) {
          fixture.holdDiscovery = false;
          return new Promise((done) => {
            fixture.stalled = () => done(snapshot);
          });
        }
        return snapshot;
      },
      chooseProject: async () => {
        fixture.known = true;
        fixture.removed = false;
        return project;
      },
      removeProject: async (id) => {
        if (id === "q") {
          fixture.otherKnown = false;
          return [project];
        }
        if (fixture.desktopWriter) throw Error("project_has_open_sessions");
        fixture.removed = true;
        return [];
      },
      threads: async (_project, _offset, _limit, archive) => {
        const ids =
          _project === "q"
            ? ["Q"]
            : archive
              ? fixture.archived
                ? ["A"]
                : []
              : [
                  ...(fixture.archived ? [] : ["A"]),
                  "legacy-hidden",
                  ...(fixture.newSession ? ["B"] : []),
                ];
        const result = {
          threads: ids.map((id) => ({
            id,
            title:
              id === "A"
                ? "Original conversation"
                : id === "B"
                  ? "New TUI conversation"
                  : "Older local hidden preference",
            updatedAt: 0,
          })),
          nextOffset: null,
        };
        if (_project === "p" && !archive && fixture.holdActivePage) {
          fixture.holdActivePage = false;
          return new Promise((resolve) => {
            fixture.finishActivePage = () => resolve(result);
          });
        }
        return result;
      },
      archiveCatalog: async (ids) => ({
        rows:
          ids.includes("p") && fixture.archived
            ? [
                {
                  projectId: "p",
                  id: "A",
                  title: "Original conversation",
                  updatedAt: 0,
                },
              ]
            : [],
        next: null,
        incomplete: false,
      }),
      archiveState: async (_project, id) =>
        id === "A" && fixture.archived ? "archived" : "active",
      history: async (_project, id) => {
        fixture.historyRead++;
        return {
          entries: [
            {
              id: "saved",
              kind: "user",
              text: "Read-only genuine history " + id,
            },
          ],
          before: null,
          archiveState: id === "A" && fixture.archived ? "archived" : "active",
        };
      },
      archiveThread: async () => {
        fixture.archiveAttempts++;
        if (fixture.holdArchive) {
          fixture.holdArchive = false;
          await new Promise((done) => {
            fixture.finishArchive = done;
          });
          fixture.finishArchive = null;
        }
        if (fixture.externalWriter || fixture.desktopWriter)
          throw Error("thread_active");
        fixture.archived = true;
      },
      restoreThread: async () => {
        fixture.archived = false;
      },
      readUI: async () => saved,
      saveUI: async (state) => {
        saved = state;
      },
      onFrame: (handler) => {
        receive = handler;
        fixture.startTurn = () =>
          emit({ type: "turn_started", thread: "A", turn: 2 });
        return () => {};
      },
      fileCandidates: async () => ({ status: "empty", items: [] }),
      onBeforeClose: () => () => {},
      openSession: async (_p, tid) => {
        fixture.opened++;
        fixture.lastOpened = tid;
        if (fixture.archived) throw Error("thread_archived");
        if (fixture.externalWriter) throw Error("thread_already_active");
        fixture.desktopWriter = true;
        return { id: "writer", projectId: "p", threadId: "A", workingModel };
      },
      release: async () => {
        fixture.releases++;
        fixture.desktopWriter = false;
      },
      send: async (_sid, text) => {
        fixture.sends++;
        emit({ type: "turn_started", thread: "A", turn: 1 });
        emit({ type: "input_recorded", thread: "A", turn: 1, content: text });
        emit({
          type: "turn_result",
          thread: "A",
          turn: 1,
          outcome: "completed",
        });
      },
      steer: async () => {},
      reviewFiles: async () => ({ kind: "git", files: [], truncated: false }),
    };
  });
  await page.goto(
    new URL("../../dist/renderer/index.html", import.meta.url).href,
  );
  const by = (id) => page.getByTestId(id);
  const menu = (label) =>
    page.getByRole("menuitem", { name: label, exact: true });
  const openProject = async (id) => {
    await by("project-menu-" + id).click();
    await menu("打开项目").click();
  };
  const openArchives = async () => {
    await by("settings").click();
    await page.locator('[aria-controls="cba-settings-panel-archives"]').click();
    await by("settings-archive-project").click();
    await page
      .getByRole("option")
      .and(page.locator('[data-value="p"]'))
      .click();
  };
  const restoreFromArchives = async () => {
    await openArchives();
    await by("settings-archive-restore").click();
    await by("settings-archive-restore").waitFor({ state: "hidden" });
    await by("settings-back").click();
    await by("settings-page").waitFor({ state: "hidden" });
    await by("thread-A").waitFor();
  };
  const nativeRemove = async () => {
    await by("project-menu-p").click();
    await menu("从桌面移除").click();
    await page.getByRole("dialog", { name: "从桌面移除项目" }).waitFor();
    await by("project-remove-confirm").click();
  };
  await page.getByRole("heading", { name: "打开一个项目" }).waitFor();
  await page.evaluate(() => {
    window.fixture.known = true;
  });
  await by("project-p").waitFor();
  assert.equal(
    await by("composer-input").count(),
    0,
    "discovery does not change the active page",
  );
  await openProject("p");
  await by("composer-input").fill("project draft");
  await by("thread-A").click();
  await page
    .getByText("Read-only genuine history A", { exact: true })
    .waitFor();
  await by("composer-input").fill("saved independently");
  await page.evaluate(() => {
    window.fixture.newSession = true;
  });
  await by("thread-B").waitFor();
  assert.equal(await by("composer-input").inputValue(), "saved independently");
  await by("thread-legacy-hidden").waitFor();
  assert.equal(await by("project-refresh").count(), 0);
  assert.equal(await by("project-thread-active").count(), 0);
  assert.equal(await by("project-thread-archived").count(), 0);
  await openThreadMenu(page);
  assert.equal(await menu("从桌面侧栏隐藏").count(), 0);
  await page.keyboard.press("Escape");
  const reads = await page.evaluate(() => window.fixture.historyRead);
  await page.evaluate(() => {
    window.fixture.archived = true;
  });
  await by("archived-readonly").waitFor();
  assert.equal(await by("composer-input").isEnabled(), false);
  assert.equal(
    await page.evaluate(() => window.fixture.historyRead),
    reads,
    "refresh reads state, not transcript",
  );
  assert.ok(
    await page
      .getByText("Read-only genuine history A", { exact: true })
      .isVisible(),
  );
  assert.equal(await by("resume-session").count(), 0);
  await by("thread-A").waitFor({ state: "hidden" });
  await openArchives();
  await by("settings-archive-open").click();
  await by("archived-readonly").waitFor();
  assert.equal(await by("composer-input").inputValue(), "saved independently");
  assert.equal(await by("thread-A").count(), 0);
  await restoreFromArchives();
  await page.waitForFunction(
    () =>
      document.querySelector('[data-testid="composer-input"]')?.disabled ===
      false,
  );
  assert.equal(
    await page.evaluate(() => window.fixture.opened),
    0,
    "restore never opens a writer",
  );
  await page.evaluate(() => {
    window.fixture.externalWriter = true;
  });
  await openThreadMenu(page);
  await menu("归档会话").click();
  await by("archive-lock-conflict").waitFor();
  const send = by("send");
  const unobstructed = () =>
    send.evaluate((el) => {
      const r = el.getBoundingClientRect(),
        at = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
      return at === el || el.contains(at);
    });
  assert.ok(
    await unobstructed(),
    "archive write refusal cannot obstruct the composer pointer",
  );
  await send.click();
  await by("writer-conflict").waitFor();
  assert.equal(
    await by("composer-input").inputValue(),
    "saved independently",
    "denied send retains the identical draft",
  );
  assert.equal(
    await page.evaluate(() => window.fixture.sends),
    0,
    "denied resume never sends or makes a replacement",
  );
  await openThreadMenu(page);
  await menu("归档会话").click();
  await page.waitForFunction(() => window.fixture.archiveAttempts === 2);
  await by("archive-lock-conflict").waitFor();
  await page.getByRole("menu").waitFor({ state: "hidden" });
  await page.evaluate(() => {
    window.fixture.externalWriter = false;
  });
  // The current occupied-conversation surface offers an explicit refresh,
  // rather than letting a stale writer-conflict mask pass clicks through.
  await by("occupied-refresh").click();
  await by("writer-conflict").waitFor({ state: "hidden" });
  assert.ok(
    await unobstructed(),
    "ordinary pointer resumes after real release",
  );
  await send.click();
  await releaseState(page).waitFor();
  await page.waitForFunction(
    () =>
      document.querySelector('[data-testid="composer-input"]')?.value === "",
  );
  assert.deepEqual(
    await page.evaluate(() => [
      window.fixture.lastOpened,
      window.fixture.sends,
    ]),
    ["A", 1],
    "first ordinary send resumes only original A, and exactly once",
  );
  await by("composer-input").fill("saved independently");
  await nativeRemove();
  await page
    .getByRole("dialog", { name: "从桌面移除项目" })
    .getByRole("alert")
    .filter({ hasText: /左侧该会话.*菜单释放/ })
    .waitFor();
  assert.equal(
    await page.evaluate(() => window.fixture.releases),
    0,
    "failed removal must not detach owner",
  );
  await page.getByRole("button", { name: "取消", exact: true }).click();
  await openThreadMenu(page);
  await menu("归档会话").click();
  await page.waitForFunction(
    () =>
      document.querySelector('[data-testid="composer-input"]')?.value ===
      "project draft",
  );
  await releaseState(page).waitFor({ state: "detached" });
  assert.equal(await page.evaluate(() => window.fixture.releases), 1);
  assert.equal(await by("archived-readonly").count(), 0);
  assert.equal(await by("composer-input").isEnabled(), true);
  await page.waitForFunction(
    () =>
      document.activeElement?.getAttribute("data-testid") === "composer-input",
  );
  await restoreFromArchives();
  await by("thread-A").click();
  assert.equal(await by("composer-input").inputValue(), "saved independently");
  await send.click();
  await releaseState(page).waitFor();
  await page.waitForFunction(
    () =>
      document.querySelector('[data-testid="composer-input"]')?.value === "",
  );
  await by("composer-input").fill("saved independently");
  await page.evaluate(() => window.fixture.startTurn());
  await by("stop").waitFor();
  assert.equal(await page.locator(".compose-phase").count(), 0);
  const sidebarArchive = async () => {
    await page
      .getByRole("button", {
        name: "整理会话 Original conversation",
        exact: true,
      })
      .click();
    await menu("归档会话").click();
  };
  await sidebarArchive();
  const stopConfirm = page.getByRole("dialog", { name: "停止并归档会话" });
  await stopConfirm.getByRole("button", { name: "取消" }).click();
  assert.equal(await page.evaluate(() => window.fixture.releases), 1);
  await sidebarArchive();
  await stopConfirm.getByRole("button", { name: "停止并归档" }).click();
  await page.waitForFunction(
    () =>
      document.querySelector('[data-testid="composer-input"]')?.value ===
      "project draft",
  );
  assert.equal(await by("archived-readonly").count(), 0);
  assert.equal(await page.evaluate(() => window.fixture.releases), 2);
  await restoreFromArchives();
  await by("thread-A").waitFor();
  // Archive is asynchronous: completion owns metadata, not subsequent navigation.
  const restoreA = restoreFromArchives;
  const finishArchive = async () => {
    await page.evaluate(() => window.fixture.finishArchive());
    await by("thread-A").waitFor({ state: "hidden" });
    await page.waitForFunction(() => window.fixture.archived);
  };
  await by("thread-B").click();
  await by("composer-input").fill("B draft must remain selected");
  await page.waitForFunction(
    () => !document.querySelector(".thread-list[aria-busy=true]"),
  );
  await page.evaluate(() => {
    window.fixture.holdActivePage = true;
  });
  await by("project-menu-p").click();
  await menu("刷新会话").click();
  await page.waitForFunction(() => !!window.fixture.finishActivePage);
  await sidebarArchive();
  await by("thread-A").waitFor({ state: "hidden" });
  await page.evaluate(() => window.fixture.finishActivePage());
  await page.evaluate(
    () =>
      new Promise((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(resolve)),
      ),
  );
  assert.equal(
    await by("thread-A").count(),
    0,
    "late active page resurrected a just archived item",
  );
  assert.equal(
    await by("composer-input").inputValue(),
    "B draft must remain selected",
  );
  await page
    .getByText("Read-only genuine history B", { exact: true })
    .waitFor();
  await restoreA();
  await by("thread-A").click();
  await page.evaluate(() => {
    window.fixture.holdArchive = true;
  });
  await sidebarArchive();
  await page.waitForFunction(() => !!window.fixture.finishArchive);
  await by("thread-B").click();
  await by("composer-input").focus();
  await finishArchive();
  assert.equal(
    await by("composer-input").inputValue(),
    "B draft must remain selected",
  );
  assert.equal(
    await by("composer-input").evaluate((el) => document.activeElement === el),
    true,
  );
  await restoreA();
  await by("thread-A").click();
  await page.evaluate(() => {
    window.fixture.otherKnown = true;
    window.fixture.catalogTick++;
    window.fixture.holdArchive = true;
  });
  await by("project-q").waitFor();
  await sidebarArchive();
  await page.waitForFunction(() => !!window.fixture.finishArchive);
  await openProject("q");
  await by("composer-input").fill("Other project draft");
  await finishArchive();
  assert.equal(await by("composer-input").inputValue(), "Other project draft");
  assert.equal(await by("project-q").getAttribute("aria-current"), "true");
  assert.equal(
    await by("composer-input").evaluate((el) => document.activeElement === el),
    true,
  );
  await openProject("p");
  await restoreA();
  await by("thread-A").click();
  assert.equal(await by("composer-input").inputValue(), "saved independently");
  await by("project-menu-q").click();
  await menu("从桌面移除").click();
  await by("project-remove-confirm").click();
  await by("project-q").waitFor({ state: "hidden" });
  await page.evaluate(() => {
    window.fixture.holdArchive = true;
  });
  await sidebarArchive();
  await page.waitForFunction(() => !!window.fixture.finishArchive);
  await page.getByRole("button", { name: "设置", exact: true }).click();
  await by("settings-page").waitFor();
  await by("settings-back").focus();
  await finishArchive();
  assert.equal(await by("settings-page").isVisible(), true);
  assert.equal(
    await by("settings-back").evaluate((el) => document.activeElement === el),
    true,
  );
  await by("settings-back").click();
  await by("archived-readonly").waitFor();
  assert.equal(await by("composer-input").inputValue(), "saved independently");
  await restoreA();
  await by("thread-A").click();
  await page.evaluate(() => {
    window.fixture.holdArchive = true;
  });
  await sidebarArchive();
  await page.waitForFunction(() => !!window.fixture.finishArchive);
  await by("review-toggle").click();
  await finishArchive();
  assert.equal(await by("review-toggle").getAttribute("aria-pressed"), "true");
  assert.equal(await by("composer-input").inputValue(), "saved independently");
  await by("review-toggle").click();
  await restoreA();
  await by("thread-A").click();
  await page.evaluate(() => {
    window.fixture.holdDiscovery = true;
    window.fixture.catalogTick++;
  });
  await page.waitForFunction(() => window.fixture.stalled);
  await nativeRemove();
  await by("project-p").waitFor({ state: "detached" });
  await page.evaluate(() => window.fixture.stalled());
  await page.getByRole("heading", { name: "打开一个项目" }).waitFor();
  assert.equal(
    await by("project-p").count(),
    0,
    "late project discovery must not revive removal",
  );
  await page
    .getByRole("main")
    .getByRole("button", { name: "打开文件夹" })
    .click();
  await by("project-p").waitFor();
  await by("thread-A").click();
  assert.equal(
    await by("composer-input").inputValue(),
    "saved independently",
    "removal retains draft for reopening",
  );
  assert.equal(await page.evaluate(() => window.fixture.sends), 2);
  assert.deepEqual(errors, []);
  console.log(
    JSON.stringify({
      passed: true,
      checks: [
        "foreground discovery without selection",
        "visible same-project automatic discovery preserves draft",
        "external archive state-only refresh",
        "archived history is readable/no send",
        "restore does not open",
        "natural single send on original thread and nonblocking archive refusal",
        "remove rejects owner without release",
        "archive clears the current pane to the same project draft, retains history/draft and restores the same thread",
        "inactive and delayed archive never hijack another thread/project or composer focus",
        "late archive preserves newly opened Settings, its focus and review surface",
        "sidebar archive requires confirmation before releasing a running writer",
        "late discovery discarded",
        "reopen preserves draft and local hidden preference",
      ],
    }),
  );
} finally {
  await browser.close();
}
