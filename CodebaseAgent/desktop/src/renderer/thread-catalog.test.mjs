import test from "node:test";
import assert from "node:assert/strict";
import {
  appendThreadPages,
  catalogKey,
  Epochs,
  refreshThreadPages,
} from "./thread-catalog.ts";

const items = (ids) =>
  ids.map((id) => ({ id: String(id), title: "session " + id, updatedAt: 0 }));

test("archive/active streams do not share identities, stale list promises lose authority", () => {
  const releases = new Epochs();
  const active = catalogKey("project", false),
    archive = catalogKey("project", true);
  assert.notEqual(active, archive);
  const a = releases.begin(active),
    b = releases.begin(archive);
  releases.invalidate(active);
  const aNext = releases.begin(active);
  assert.equal(a(), false);
  assert.equal(aNext(), true);
  assert.equal(b(), true);
});

test("manual load appends IDs once, while reloading already-expanded pages re-reads results", async () => {
  assert.deepEqual(
    appendThreadPages(
      { threads: items([1, 2]), nextOffset: 2 },
      { threads: items([2, 3, 3]), nextOffset: 4 },
    ).threads,
    items([1, 2, 3]),
  );
  const ids = [88, ...Array.from({ length: 99 }, (_, n) => n + 1)].filter(
    (v, i, a) => v !== 3 && a.indexOf(v) === i,
  );
  const reads = [];
  const page = await refreshThreadPages(
    74,
    async (offset) => {
      reads.push(offset);
      const end = offset + 45;
      return {
        threads: items(ids.slice(offset, end)),
        nextOffset: end < ids.length ? end : null,
      };
    },
    () => true,
  );
  assert.deepEqual(reads, [0, 45]);
  assert.equal(page.threads.length, 90);
  assert.equal(page.threads[0].id, "88");
  assert.ok(!page.threads.some((t) => t.id === "3"));
  assert.equal(page.nextOffset, 90);
});

test("new account of a removed project cannot accept its earlier list job", async () => {
  const epochs = new Epochs(),
    valid = epochs.begin("p");
  let complete;
  const promise = refreshThreadPages(
    100,
    () =>
      new Promise((resolve) => {
        complete = resolve;
      }),
    valid,
  );
  epochs.invalidate("p");
  const reopened = epochs.begin("p");
  complete({ threads: items([3]), nextOffset: 45 });
  assert.equal(await promise, null);
  assert.equal(reopened(), true);
});
