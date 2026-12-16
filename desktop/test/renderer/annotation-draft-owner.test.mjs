import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";
import { fileURLToPath } from "node:url";

// Bundle only this pure owner: no renderer, Electron bridge, or model is loaded.
const { outputFiles } = await build({
  entryPoints: [
    fileURLToPath(new URL("../../src/renderer/annotation-draft-owner.ts", import.meta.url)),
  ],
  bundle: true,
  write: false,
  platform: "node",
  format: "cjs",
  target: "node22",
});
const module = { exports: {} };
new Function("module", "exports", outputFiles[0].text)(module, module.exports);
const { AnnotationDraftOwner } = module.exports;

function selection(number = 1, note = "Make the primary action clearer") {
  return {
    number,
    note,
    anchor: {
      tag: "button",
      classes: ["primary"],
      selector: "#action",
      rect: { x: 20, y: 40, width: 80, height: 32 },
      text: "Apply",
      styles: {
        display: "block",
        fontSize: "14px",
        color: "rgb(0, 0, 0)",
        padding: "8px",
      },
    },
    image: "fixture-pixels",
  };
}
function snapshot(
  id = "browser-a",
  documentRevision = 1,
  drafts = [selection()],
  overrides = {},
) {
  return {
    id,
    kind: "annotation-drafts",
    documentRevision,
    drafts,
    active: true,
    editing: false,
    available: true,
    ...overrides,
  };
}
function fixture() {
  const owner = new AnnotationDraftOwner(() => {});
  owner.bind("browser-a", "thread-a");
  return owner;
}

test("browser binding preserves source scope, including snapshots received before binding", () => {
  const owner = fixture();
  owner.accept(snapshot());
  owner.accept(snapshot("browser-b", 1, [selection(1, "Other browser")]));
  assert.equal(owner.rows("thread-a").length, 1);
  assert.deepEqual(owner.rows("thread-b"), []);
  owner.bind("browser-b", "thread-b");
  assert.equal(owner.rows("thread-b")[0].draft.note, "Other browser");
  owner.bind("browser-a", "thread-b");
  assert.equal(
    owner.rows("thread-a").length,
    1,
    "a known browser cannot silently move scopes",
  );
  assert.equal(owner.rows("thread-b").length, 1);
  assert.notEqual(owner.rows("thread-a")[0].key, owner.rows("thread-b")[0].key);
});

test("same-scope browsers retain separate drafts even with matching number and document revision", () => {
  const owner = fixture();
  owner.bind("browser-b", "thread-a");
  owner.accept(snapshot());
  owner.accept(snapshot("browser-b", 1, [selection(1, "Second page")]));
  const rows = owner.rows("thread-a");
  assert.equal(rows.length, 2);
  assert.equal(new Set(rows.map((row) => row.key)).size, 2);
  owner.accept(snapshot("browser-b", 1, []));
  assert.equal(owner.rows("thread-a")[0].browser, "browser-a");
});

test("saved edits update attachments; editor cancellation preserves saved text and revision", () => {
  const owner = fixture();
  const first = snapshot();
  owner.accept(first);
  const saved = owner.rows("thread-a")[0];
  owner.accept({ ...first, editing: true });
  assert.equal(owner.editing("thread-a"), true);
  assert.equal(owner.editing("thread-b"), false);
  assert.deepEqual(owner.rows("thread-a")[0], saved);
  owner.accept(first);
  assert.equal(owner.editing("thread-a"), false);
  assert.deepEqual(
    owner.rows("thread-a")[0],
    saved,
    "cancel publishes unchanged saved snapshot",
  );
  owner.accept(snapshot("browser-a", 1, [selection(1, "Saved replacement")]));
  const edited = owner.rows("thread-a")[0];
  assert.equal(edited.key, saved.key);
  assert.equal(edited.version, saved.version + 1);
  assert.equal(edited.draft.note, "Saved replacement");
  assert.equal(edited.attached, true);
  assert.equal(
    owner.current([saved]),
    false,
    "a prepared older payload cannot claim new text",
  );
});

test("detach survives repeated snapshots and mode changes; a new saved edit attaches again", () => {
  const owner = fixture();
  const saved = snapshot();
  owner.accept(saved);
  owner.detach("thread-a");
  owner.accept(saved);
  owner.accept({ ...saved, active: false, editing: false });
  owner.accept({ ...saved, active: true, editing: true });
  assert.deepEqual(owner.rows("thread-a"), []);
  owner.accept(
    snapshot("browser-a", 1, [selection(1, "An explicitly saved edit")]),
  );
  assert.equal(owner.rows("thread-a").length, 1);
  assert.equal(
    owner.rows("thread-a")[0].draft.note,
    "An explicitly saved edit",
  );
});

test("refresh retains attached summaries as unavailable; reused numbers never replace the old document", () => {
  const owner = fixture();
  owner.accept(snapshot());
  const previous = owner.rows("thread-a")[0];
  owner.accept(
    snapshot("browser-a", 2, [], { available: false, active: false }),
  );
  assert.equal(owner.rows("thread-a")[0].available, false);
  assert.equal(owner.rows("thread-a")[0].draft.note, previous.draft.note);
  owner.accept(snapshot("browser-a", 2, [selection(1, "Different document")]));
  const rows = owner.rows("thread-a");
  assert.equal(rows.length, 2);
  const oldPage = rows.find((row) => row.documentRevision === 1);
  const newPage = rows.find((row) => row.documentRevision === 2);
  assert.equal(oldPage.available, false);
  assert.equal(oldPage.draft.note, previous.draft.note);
  assert.equal(newPage.available, true);
  assert.equal(newPage.draft.note, "Different document");
  assert.notEqual(oldPage.key, newPage.key);
});

test("claim hides submitted rows and a matching receipt removes only its original source", () => {
  const owner = fixture();
  owner.accept(snapshot());
  const rows = owner.rows("thread-a");
  owner.claim("connection-a", "input-1", rows);
  assert.deepEqual(owner.rows("thread-a"), []);
  assert.deepEqual(
    owner.record("connection-b", "input-1"),
    [],
    "other connections cannot consume a claim",
  );
  assert.deepEqual(owner.record("connection-a", "different-input"), []);
  const removals = owner.record("connection-a", "input-1");
  assert.equal(removals.length, 1);
  assert.equal(removals[0].key, rows[0].key);
  assert.equal(removals[0].draft.number, 1);
  assert.deepEqual(owner.rows("thread-a"), []);
  assert.deepEqual(
    owner.record("connection-a", "input-1"),
    [],
    "receipts are idempotent",
  );
});

test("a later saved version survives an older input receipt and stale claims are rejected", () => {
  const owner = fixture();
  owner.accept(snapshot());
  const submitted = owner.rows("thread-a");
  owner.claim("connection-a", "input-1", submitted);
  owner.accept(
    snapshot("browser-a", 1, [selection(1, "Edited while submitting")]),
  );
  const latest = owner.rows("thread-a")[0];
  assert.equal(latest.version, submitted[0].version + 1);
  assert.deepEqual(
    owner.record("connection-a", "input-1"),
    [],
    "old receipt must not request removal of newer native text",
  );
  assert.equal(owner.rows("thread-a")[0].draft.note, "Edited while submitting");
  assert.throws(
    () => owner.claim("connection-a", "input-2", submitted),
    /annotation_draft_changed/,
  );
  assert.equal(owner.current([latest]), true);
});

test("a real receipt for a previous document cannot remove a reused number in the new document", () => {
  const owner = fixture();
  owner.accept(snapshot());
  const oldRows = owner.rows("thread-a");
  owner.claim("connection-a", "input-1", oldRows);
  owner.accept(
    snapshot("browser-a", 2, [selection(1, "New page, same number")]),
  );
  assert.deepEqual(owner.record("connection-a", "input-1"), []);
  const remaining = owner.rows("thread-a");
  assert.equal(remaining.length, 1);
  assert.equal(remaining[0].documentRevision, 2);
  assert.equal(remaining[0].draft.note, "New page, same number");
});

test("failed delivery releases the exact claim without losing newer saved text", () => {
  const owner = fixture();
  owner.accept(snapshot());
  const rows = owner.rows("thread-a");
  owner.claim("connection-a", "input-1", rows);
  owner.release("connection-b", "input-1");
  assert.deepEqual(owner.rows("thread-a"), []);
  owner.release("connection-a", "input-1");
  assert.equal(owner.rows("thread-a")[0].version, rows[0].version);
  owner.claim("connection-a", "input-2", owner.rows("thread-a"));
  owner.accept(snapshot("browser-a", 1, [selection(1, "Newer draft")]));
  owner.release("connection-a", "input-2");
  assert.equal(owner.rows("thread-a")[0].draft.note, "Newer draft");
  assert.equal(owner.rows("thread-a")[0].version, rows[0].version + 1);
});

test("recorded snapshots stay settled until a saved change or native removal permits a new draft", () => {
  const owner = fixture();
  const saved = snapshot();
  owner.accept(saved);
  owner.claim("connection-a", "input-1", owner.rows("thread-a"));
  owner.record("connection-a", "input-1");
  owner.accept(saved);
  owner.accept({ ...saved, active: false });
  assert.deepEqual(
    owner.rows("thread-a"),
    [],
    "native echoes must not reattach a recorded submission",
  );

  const changed = snapshot("browser-a", 1, [
    selection(1, "Explicitly saved after submission"),
  ]);
  owner.accept(changed);
  assert.equal(
    owner.rows("thread-a")[0].draft.note,
    "Explicitly saved after submission",
  );
  owner.claim("connection-a", "input-2", owner.rows("thread-a"));
  owner.record("connection-a", "input-2");
  owner.accept(changed);
  assert.deepEqual(owner.rows("thread-a"), []);

  owner.accept(snapshot("browser-a", 1, []));
  owner.accept(changed);
  assert.equal(
    owner.rows("thread-a").length,
    1,
    "confirmed native removal allows the number and same text to be reused",
  );
  assert.equal(
    owner.rows("thread-a")[0].draft.note,
    "Explicitly saved after submission",
  );
});

test("restored queue annotations remain unavailable in their own scope and can be restored or discarded", () => {
  const owner = fixture();
  owner.import("thread-a", [selection(1, "Recovered queue draft")]);
  owner.import("thread-b", [selection(1, "Other thread queue draft")]);
  const restored = owner.rows("thread-a");
  assert.equal(restored.length, 1);
  assert.equal(restored[0].available, false);
  assert.equal(restored[0].documentRevision, -1);
  assert.notEqual(restored[0].key, owner.rows("thread-b")[0].key);
  owner.claim("old-connection", "queue-input", restored);
  assert.deepEqual(owner.rows("thread-a"), []);
  assert.equal(owner.restoreInput("missing-input"), false);
  assert.equal(owner.restoreInput("queue-input"), true);
  assert.equal(owner.rows("thread-a")[0].draft.note, "Recovered queue draft");
  assert.equal(
    owner.rows("thread-b")[0].draft.note,
    "Other thread queue draft",
  );
  owner.claim("new-connection", "queue-input", owner.rows("thread-a"));
  assert.deepEqual(
    owner.discardInput("queue-input"),
    [],
    "recovered drafts cannot request native removal",
  );
  assert.deepEqual(owner.rows("thread-a"), []);
  assert.equal(owner.rows("thread-b").length, 1);
  assert.equal(owner.restoreInput("queue-input"), false);
});

test("connection rebind requires the original scope and invalidates only the old connection receipt", () => {
  const owner = fixture();
  owner.bind("browser-b", "thread-b");
  owner.accept(snapshot());
  owner.accept(snapshot("browser-b", 1, [selection(1, "Other thread draft")]));
  const first = owner.rows("thread-a");
  owner.claim("old-connection", "queue-input", first);
  owner.rebind("queue-input", "wrong-connection", "thread-b");
  assert.deepEqual(owner.record("wrong-connection", "queue-input"), []);
  assert.deepEqual(owner.rows("thread-a"), []);
  owner.rebind("queue-input", "new-connection", "thread-a");
  assert.deepEqual(owner.record("old-connection", "queue-input"), []);
  const removed = owner.record("new-connection", "queue-input");
  assert.equal(removed.length, 1);
  assert.equal(removed[0].key, first[0].key);
  assert.equal(removed[0].scope, "thread-a");
  assert.equal(owner.rows("thread-b")[0].draft.note, "Other thread draft");
});
