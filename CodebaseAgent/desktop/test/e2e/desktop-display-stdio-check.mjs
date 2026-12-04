import assert from "node:assert/strict";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { newFixture } from "./fixture.mjs";
import { deadline, peer } from "./sidecar-check.mjs";

assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const bin =
  process.env.CBA_QA_BIN ??
  path.join(
    desktop,
    "resources",
    "bin",
    "codebase-agent" + (process.platform === "win32" ? ".exe" : ""),
  );
const published = new Map();
const browserPublished = new Map();
const manualList = "native display manual browser list";
const received = [];
const fixtures = {
  "native display without opt-in": { kind: "file", path: "review.txt" },
  "native display authorized file": { kind: "file", path: "review.txt" },
  "native display rejects scope": { kind: "changes", scope: "another-project" },
  "native display no fabricated exact diff": { kind: "turn_diff" },
};
const f = await newFixture({
  scriptTurn({ body, msgs, user, toolReply, emit }) {
    if (!Object.hasOwn(fixtures, user) && user !== manualList) return false;
    browserPublished.set(
      user,
      (body.tools ?? []).some((x) => x.function?.name === "browser_control"),
    );
    published.set(
      user,
      (body.tools ?? []).some((x) => x.function?.name === "open_in_cba"),
    );
    if (toolReply) {
      received.push({ user, content: msgs.at(-1).content });
      emit({ content: "Finished scripted display test." }, "stop");
    } else
      emit(
        {
          tool_calls: [
            {
              index: 0,
              id: "qa-display-request",
              type: "function",
              function: {
                name: user === manualList ? "browser_control" : "open_in_cba",
                arguments: JSON.stringify(
                  user === manualList ? { action: "list" } : fixtures[user],
                ),
              },
            },
          ],
        },
        "tool_calls",
      );
    return true;
  },
});
const children = [];
const opened = async () => {
  const connection = peer(bin, ["app-server", "--stdio", "--repo", f.repo], f);
  children.push(connection);
  assert.equal(
    (await deadline(connection.request("hello_identity", { version: 1 })))
      .desktopDisplay,
    true,
  );
  return connection;
};
const done = (connection, offset) =>
  deadline(
    connection.wait(
      (f) =>
        connection.history.indexOf(f) >= offset &&
        f.kind === "event" &&
        f.event.type === "turn_result",
    ),
  );
try {
  const raw = await opened();
  const noCapability = "native display without opt-in";
  await deadline(
    raw.request("start", { input_id: "no-opt-in", text: noCapability }),
  );
  await done(raw, 0);
  assert.equal(published.get(noCapability), false);
  assert.equal(
    raw.history.some((f) => f.event?.type === "desktop_display_request"),
    false,
  );
  await deadline(raw.request("close"));
  await deadline(raw.exit);

  const active = await opened();
  assert.equal(
    (await deadline(active.request("enable_desktop_display"))).enabled,
    true,
  );
  const question = "native display authorized file";
  const start = active.history.length;
  await deadline(
    active.request("start", { input_id: "open-file", text: question }),
  );
  const notice = (
    await deadline(
      active.wait((f) => f.event?.type === "desktop_display_request"),
    )
  ).event;
  const turn = active.history.find(
    (f) => f.event?.type === "turn_started",
  ).event;
  assert.equal(notice.turn, turn.turn);
  assert.equal(notice.thread, turn.thread);
  assert.equal(notice.session, turn.session);
  assert.deepEqual(notice.target, {
    kind: "file",
    path: "review.txt",
    line: null,
    presentation: "background",
  });
  assert.equal(
    (
      await deadline(
        active.request("desktop_display_reply", {
          request_id: notice.request_id,
          outcome: "displayed",
        }),
      )
    ).received,
    true,
  );
  await done(active, start);
  assert.equal(published.get(question), true);
  assert.match(
    received.find((x) => x.user === question).content,
    /view_presented/,
  );
  assert.match(
    received.find((x) => x.user === question).content,
    /"content_loaded":false/,
  );
  assert(
    !received
      .find((x) => x.user === question)
      .content.includes("Before independent review."),
  );
  assert.equal(
    active.history.filter((f) => f.event?.type === "desktop_display_request")
      .length,
    1,
  );
  await assert.rejects(
    deadline(
      active.request("desktop_display_reply", {
        request_id: notice.request_id,
        outcome: "displayed",
      }),
    ),
  );
  for (const [i, user] of [
    "native display rejects scope",
    "native display no fabricated exact diff",
  ].entries()) {
    const start = active.history.length;
    await deadline(
      active.request("start", { input_id: "negative-" + i, text: user }),
    );
    await done(active, start);
    assert.equal(
      active.history
        .slice(start)
        .some((f) => f.event?.type === "desktop_display_request"),
      false,
    );
    assert.match(
      received.find((x) => x.user === user).content,
      i === 0 ? /invalid_display_target/ : /no_recorded_turn_diff/,
    );
  }
  for (const ordinary of [
    noCapability,
    question,
    "native display rejects scope",
  ])
    assert.equal(browserPublished.get(ordinary), false);
  const manualAt = active.history.length;
  await deadline(
    active.request("start", {
      input_id: "manual-live-test",
      text: manualList,
      desktop_user: true,
    }),
  );
  const typedBrowserRequest = (
    await deadline(
      active.wait((frame) => frame.event?.type === "desktop_browser_request"),
    )
  ).event;
  assert.equal(typedBrowserRequest.task_input_id, "manual-live-test");
  const started = active.history
    .slice(manualAt)
    .find((frame) => frame.event?.type === "turn_started").event;
  assert.equal(started.task_input_id, typedBrowserRequest.task_input_id);
  assert.equal(started.turn, typedBrowserRequest.turn);
  assert.equal(started.session, typedBrowserRequest.session);
  assert.equal(started.thread, typedBrowserRequest.thread);
  await deadline(
    active.request("desktop_browser_reply", {
      request_id: typedBrowserRequest.request_id,
      outcome: { status: "listed", tabs: [] },
    }),
  );
  const terminal = await done(active, manualAt);
  assert.equal(terminal.event.task_input_id, "manual-live-test");
  assert.equal(browserPublished.get(manualList), true);
  assert.deepEqual(
    JSON.parse(received.find((item) => item.user === manualList).content),
    { status: "listed", tabs: [] },
  );
  console.log(
    "PASS manual Desktop request-local tool and same input ID on native start, action, and terminal; absent from automatic starts",
  );
  await deadline(active.request("close"));
  await deadline(active.exit);
  assert.deepEqual(f.errors, []);
  console.log(
    "PASS real STDIO model declaration opt-in, typed file presentation + exact scoped ACK, no file contents, replay rejection and no fabricated diff",
  );
} finally {
  await Promise.all(children.map((child) => child.dispose()));
  await f.clean();
}
