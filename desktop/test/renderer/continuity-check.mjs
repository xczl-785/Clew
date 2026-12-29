import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({
  headless: true,
  ...(process.env.CHROME_BIN ? { executablePath: process.env.CHROME_BIN } : {}),
  args: ["--disable-background-networking", "--no-first-run"],
});
const page = await browser.newPage({ viewport: { width: 1080, height: 780 } });
page.setDefaultTimeout(5000);
const errors = [];
page.on(
  "pageerror",
  (error) => (
    console.error("PAGEERROR", String(error)),
    errors.push(String(error))
  ),
);
const projects = [
  { id: "a".repeat(32), name: "Alpha project", path: "/fixture/alpha" },
  { id: "b".repeat(32), name: "Beta project", path: "/fixture/beta" },
];
const [alpha, beta] = projects;
const draft = "Keep this draft for the original thread";
const queued = "Do not dispatch this draft on startup";
const threadKey = beta.id + ":beta-thread";
const state = {
  archived: false,
  missing: false,
  removed: false,
  externalWriter: true,
  saved: { drafts: {}, queuedDrafts: { [threadKey]: [queued] } },
  read: [],
  open: [],
  sent: [],
  sentInputIds: [],
  failNextReservation: false,
  failedWrites: 0,
};
await page.exposeFunction("fixtureProjects", () =>
  state.removed ? [alpha] : projects,
);
await page.exposeFunction("fixtureFlags", () => ({
  archived: state.archived,
  missing: state.missing,
  externalWriter: state.externalWriter,
}));
let overrideNextLoad;
await page.exposeFunction("loadSaved", () => {
  if (overrideNextLoad) {
    state.saved = overrideNextLoad;
    overrideNextLoad = undefined;
  }
  return state.saved;
});
await page.exposeFunction("saveFixture", (ui) => {
  if (state.failNextReservation && ui.pendingInputs?.[threadKey]?.length) {
    state.failNextReservation = false;
    state.failedWrites++;
    throw Error("synthetic local write failure before delivery");
  }
  state.saved = ui;
});
await page.exposeFunction("recordFixture", (kind, args) => {
  state[kind].push(args);
});
await page.exposeFunction("recordSent", (sid, text, inputId) => {
  state.sent.push([sid, text]);
  state.sentInputIds.push(inputId);
});
await page.addInitScript(
  ({ a, b }) => {
    const snapshot = () => window.fixtureFlags();
    let receive;
    window.fixtureEmit = (frame) => {
      if (!receive) throw Error("Expected a live frame subscription");
      receive({ id: "writer", frame });
    };
    window.clew = {
      readUI: () => window.loadSaved(),
      saveUI: (ui) => window.saveFixture(ui),
      projects: () => window.fixtureProjects(),
      catalogRevision: async () => ({ catalog: "stable", project: "stable" }),
      threads: async (project, _offset, _limit, archived) => {
        const flags = await snapshot();
        const thread = project === a ? "alpha-thread" : "beta-thread";
        return {
          threads:
            project === b && (flags.missing || flags.archived !== !!archived)
              ? []
              : [{ id: thread, title: thread, updatedAt: 0 }],
          nextOffset: null,
        };
      },
      archiveState: async () =>
        (await snapshot()).archived ? "archived" : "active",
      history: async (project, id) => {
        await window.recordFixture("read", [project, id]);
        const flags = await snapshot();
        if (flags.missing && project === b) throw Error("missing_thread");
        return {
          entries: [{ id: "msg", kind: "user", text: "Saved history " + id }],
          before: null,
          archiveState: flags.archived ? "archived" : "active",
        };
      },
      // Continuity starts with a usable model; cold empty-model setup has its own test.
      settings: async () => ({
        version: "fake",
        defaultProfile: "fixture",
        profiles: [
          {
            id: "fixture",
            model: "Local test model",
            service: "Synthetic",
            credentialStatus: "not_required",
          },
        ],
      }),
      fileCandidates: async () => ({ status: "empty", items: [] }),
      childAgents: async () => ({ items: [] }),
      messageActions: async () => [],
      onFrame: (notify) => {
        receive = notify;
        return () => {
          if (receive === notify) receive = undefined;
        };
      },
      onBeforeClose: () => () => {},
      onBrowserPreview: () => () => {},
      peerInbox: async () => ({ items: [], hasMore: false }),
      openSession: async (project, id) => {
        await window.recordFixture("open", [project, id]);
        if ((await snapshot()).externalWriter)
          throw Error("thread_already_active");
        return { id: "writer", projectId: project, threadId: id };
      },
      send: (sid, text, _skills, _permission, inputId) =>
        window.recordSent(sid, text, inputId),
    };
  },
  { a: alpha.id, b: beta.id },
);

const target = new URL("../../dist/renderer/index.html", import.meta.url).href;
const by = (id) => page.getByTestId(id);
const input = by("composer-input");
const waitSave = async (find) => {
  const end = Date.now() + 3200;
  while (!find(state.saved)) {
    if (Date.now() >= end) throw Error("Expected desktop state was not saved");
    await new Promise((r) => setTimeout(r, 45));
  }
};
const reopen = () => page.reload();
try {
  await page.goto(target);
  await by("project-" + alpha.id).waitFor();
  assert.equal(await input.inputValue(), "");
  await by("project-" + beta.id).click();
  await by("thread-beta-thread").click();
  await page.getByText("Saved history beta-thread", { exact: true }).waitFor();
  await input.fill(draft);
  await waitSave((ui) => ui.drafts[threadKey] === draft);
  state.read = [];
  await reopen();
  await page.getByText("Saved history beta-thread", { exact: true }).waitFor();
  assert.equal(await input.inputValue(), draft);
  await page.getByText(queued, { exact: true }).waitFor();
  assert.deepEqual(state.read, [[beta.id, "beta-thread"]]);
  await page
    .getByRole("heading", { name: "beta-thread", exact: true })
    .waitFor();
  assert.deepEqual(state.open, []);
  assert.deepEqual(state.sent, []);
  await by("send").click();
  await by("writer-conflict").waitFor();
  assert.equal(await input.inputValue(), draft);
  state.externalWriter = false;
  await by("occupied-refresh").click();
  await by("writer-conflict").waitFor({ state: "hidden" });
  state.failNextReservation = true;
  await by("send").click();
  await page
    .getByText("synthetic local write failure before delivery", {
      exact: false,
    })
    .waitFor();
  assert.equal(state.failedWrites, 1);
  assert.equal(await input.inputValue(), draft);
  assert.deepEqual(state.sent, []);
  console.log(
    "PASS failed local save restores the draft without a provider send",
  );
  await by("send").click();
  await waitSave((ui) => !ui.drafts[threadKey]);
  assert.deepEqual(state.open, [
    [beta.id, "beta-thread"],
    [beta.id, "beta-thread"],
  ]);
  assert.deepEqual(state.sent, [["writer", draft]]);
  assert.deepEqual(state.saved.queuedDrafts[threadKey], [queued]);
  console.log(
    "PASS persistent final project + original thread/draft/queue; explicit send only; other writer protected",
  );

  const [sentId] = state.sentInputIds;
  assert.match(sentId, /^[a-f0-9-]{36}$/);
  assert.equal(state.saved.pendingInputs[threadKey][0].id, sentId);
  await page.evaluate(
    ({ received, sentId }) => {
      const event = (seq, type, more = {}) =>
        window.fixtureEmit({
          kind: "event",
          seq,
          event: {
            type,
            thread: "beta-thread",
            session: "main",
            turn: 9,
            ...more,
          },
        });
      event(1, "turn_started");
      event(2, "input_recorded", { content: received, input_id: sentId });
      event(3, "input_recorded", {
        input_id: "a3cf00ce-320b-4551-a293-fc85bbdd3993",
        content: "A later steer, not the first input",
      });
    },
    { received: draft, sentId },
  );
  await waitSave((ui) => !ui.pendingInputs?.[threadKey]);
  const newer = "Do not overwrite what I just wrote";
  await input.fill(newer);
  await page.evaluate(() => {
    window.fixtureEmit({
      kind: "event",
      seq: 4,
      event: {
        type: "turn_failed",
        thread: "beta-thread",
        session: "main",
        turn: 9,
      },
    });
    window.fixtureEmit({
      kind: "event",
      seq: 5,
      event: {
        type: "turn_result",
        outcome: "failed",
        failure_kind: "model_auth",
        diagnostic: "DO-NOT-SHOW-SECRET-FIXTURE",
      },
    });
  });
  await page.getByText("模型服务未接受当前认证", { exact: false }).waitFor();
  assert.equal(await page.getByText("DO-NOT-SHOW-SECRET-FIXTURE").count(), 0);
  assert.equal(await by("recall-failed-input").count(), 0);
  // A failed run puts still-queued text before newly typed text; its exact
  // recorded first input must not be restored or submitted again.
  assert.equal(await input.inputValue(), queued + "\n" + newer);
  await input.fill("");
  await by("recall-failed-input").click();
  assert.equal(await input.inputValue(), draft);
  assert.equal(
    await input.evaluate((input) => document.activeElement === input),
    true,
  );
  assert.deepEqual(state.sent, [["writer", draft]]);
  assert.deepEqual(state.open, [
    [beta.id, "beta-thread"],
    [beta.id, "beta-thread"],
  ]);
  console.log(
    "PASS evidence-based failure reason and explicitly editing the original input; no overwrite, resend, claim or diagnostic leak",
  );

  state.archived = true;
  await reopen();
  await by("archived-readonly").waitFor();
  assert.equal(await input.isDisabled(), true);
  // An archive can be the selected read-only view without appearing among
  // active sidebar rows. The archives settings has its own catalog checks.
  await page.getByText("Saved history beta-thread", { exact: true }).waitFor();
  assert.equal(await by("thread-beta-thread").count(), 0);
  assert.equal(state.open.length, 2);
  console.log(
    "PASS archived last conversation remains readable but no write or implicit restore",
  );

  state.archived = false;
  state.missing = true;
  await reopen();
  await page.getByText("未能打开上次的会话", { exact: false }).waitFor();
  assert.equal(await input.isEnabled(), true);
  assert.equal(
    await by("project-" + beta.id).getAttribute("aria-current"),
    "true",
  );
  assert.equal(state.sent.length, 1);
  console.log(
    "PASS missing/corrupt last thread falls back to a blank view of the same project",
  );

  state.removed = true;
  overrideNextLoad = {
    ...state.saved,
    lastView: { projectId: beta.id, threadId: "beta-thread" },
  };
  state.read = [];
  await reopen();
  await by("project-" + alpha.id).waitFor();
  assert.equal(await by("project-" + beta.id).count(), 0);
  assert.deepEqual(state.read, []);
  await waitSave((ui) => ui.lastView?.projectId === alpha.id);
  console.log(
    "PASS a removed project is never touched to restore a stale pointer",
  );

  state.missing = state.removed = false;
  const targetDraft =
    "new:" + beta.id + ":b8d81039-6450-4610-9d0c-58e6a4ffdc2e";
  overrideNextLoad = {
    drafts: {
      ["new:" + beta.id]: "An older blank draft",
      [targetDraft]: "Recent blank draft",
    },
    lastView: { projectId: beta.id, draftKey: targetDraft },
  };
  await reopen();
  assert.equal(
    await input.inputValue(),
    "Recent blank draft",
    JSON.stringify(state.saved),
  );
  assert.deepEqual(state.read, []);
  console.log(
    "PASS exact existing unsent draft is restored, not another draft in the same project",
  );
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
}
