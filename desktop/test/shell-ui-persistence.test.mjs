import assert from "node:assert/strict";
import test from "node:test";
import { createShellUIPersistence } from "../src/renderer/shell-ui-persistence.ts";

function fixture(save = async () => {}) {
  let state = { drafts: {} };
  let loaded = false;
  const writes = [];
  const reported = [];
  const persistence = createShellUIPersistence(
    () => state,
    () => loaded,
    async (snapshot) => {
      writes.push(snapshot.drafts.source);
      return save(snapshot);
    },
    (error) => reported.push(error),
  );
  return {
    ...persistence,
    writes,
    reported,
    load: () => (loaded = true),
    edit: (text) => {
      state = { drafts: { source: text } };
      persistence.scheduleDraftSave();
    },
  };
}

test("cold draft edits neither save nor replace the main close snapshot until hydrated", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const ui = fixture();
  ui.edit("partial load");
  t.mock.timers.tick(200);
  await Promise.resolve();
  assert.deepEqual(ui.writes, []);
  assert.equal(ui.snapshotForClose(), null);
  ui.load();
  ui.edit("first");
  t.mock.timers.tick(170);
  ui.edit("latest");
  t.mock.timers.tick(179);
  assert.deepEqual(ui.writes, []);
  t.mock.timers.tick(1);
  await Promise.resolve();
  assert.deepEqual(ui.writes, ["latest"]);
  assert.deepEqual(ui.snapshotForClose(), { drafts: { source: "latest" } });
});

test("delivery waits behind the in-flight write, captures its own snapshot and propagates failure", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const first = Promise.withResolvers();
  const rejected = Error("fixture write failed");
  const ui = fixture(({ drafts }) => {
    if (drafts.source === "earlier") return first.promise;
    if (drafts.source === "reserved") throw rejected;
  });
  ui.load();
  ui.edit("earlier");
  t.mock.timers.tick(180);
  await Promise.resolve();
  ui.edit("reserved");
  const delivery = ui.persistBeforeDelivery();
  ui.edit("later typing");
  assert.deepEqual(ui.writes, ["earlier"]);
  first.resolve();
  await assert.rejects(delivery, (error) => error === rejected);
  assert.deepEqual(ui.reported, []);
  assert.deepEqual(ui.writes, ["earlier", "reserved"]);
  await ui.persistBeforeDelivery();
  assert.deepEqual(ui.writes, ["earlier", "reserved", "later typing"]);
});

test("background save failure is reported, and page hide forwards the newest pending snapshot once", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const err = Error("background fixture failure");
  const ui = fixture(({ drafts }) => {
    if (drafts.source === "would fail") throw err;
  });
  ui.load();
  ui.edit("would fail");
  t.mock.timers.tick(180);
  await new Promise(setImmediate);
  assert.deepEqual(ui.reported, [err]);
  ui.edit("on close");
  ui.flushOnPageHide();
  ui.flushOnPageHide();
  t.mock.timers.tick(180);
  await Promise.resolve();
  assert.deepEqual(ui.writes, ["would fail", "on close"]);
});
