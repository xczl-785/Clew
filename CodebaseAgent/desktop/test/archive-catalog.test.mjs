import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";
import { fileURLToPath } from "node:url";

const { outputFiles } = await build({
  entryPoints: [
    fileURLToPath(new URL("../src/main/archive-catalog.ts", import.meta.url)),
  ],
  bundle: true,
  write: false,
  format: "esm",
});
const { readArchiveCatalog } = await import(
  "data:text/javascript;base64," +
    Buffer.from(outputFiles[0].text).toString("base64")
);

test("merges stable archive pages past equal timestamps and failed projects without duplicates", async () => {
  const ids = ["b", "gone", "a", "b"];
  const records = Object.fromEntries(
    ["a", "b"].map((p) => [
      p,
      Array.from({ length: 46 }, (_, i) => ({
        id: String(i).padStart(2, "0"),
        title: `${p}${i}`,
        updatedAt: i < 40 ? 2 : 1,
      })),
    ]),
  );
  const read = async (projectId, after, limit) => {
    if (!(projectId in records)) throw Error("unavailable");
    const tail = records[projectId].filter(
      (t) =>
        !after ||
        t.updatedAt < after.updatedAt ||
        (t.updatedAt === after.updatedAt &&
          (t.id > after.id || (t.id === after.id && after.includeEqual))),
    );
    return { threads: tail.slice(0, limit), hasMore: tail.length > limit };
  };
  const signal = new AbortController().signal;
  const first = await readArchiveCatalog(ids, null, read, signal);
  assert.equal(first.rows.length, 45);
  assert.equal(first.incomplete, true);
  assert.deepEqual(first.next, { updatedAt: 2, id: "22", projectId: "a" });
  // Removing an item on the preceding page must not hide an unseen row.
  records.a.shift();
  const second = await readArchiveCatalog(ids, first.next, read, signal);
  assert.deepEqual(
    second.rows.slice(0, 3).map((r) => [r.projectId, r.id]),
    [
      ["b", "22"],
      ["a", "23"],
      ["b", "23"],
    ],
  );
  assert.equal(second.rows.length, 45);
  const third = await readArchiveCatalog(ids, second.next, read, signal);
  assert.equal(third.next, null);
  assert.equal(third.rows.length, 2);
  const keys = [...first.rows, ...second.rows, ...third.rows].map(
    (r) => r.projectId + r.id,
  );
  assert.equal(new Set(keys).size, 92);
});

test("an obsolete archive request never produces a partial success", async () => {
  const controller = new AbortController();
  await assert.rejects(
    readArchiveCatalog(
      ["a"],
      null,
      async () => {
        controller.abort();
        return { threads: [], hasMore: false };
      },
      controller.signal,
    ),
    { name: "AbortError" },
  );
});
