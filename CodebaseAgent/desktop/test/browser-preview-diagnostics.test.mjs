import assert from "node:assert/strict";
import { test } from "node:test";
import { BrowserPreviewDiagnostics } from "../src/main/browser-preview-diagnostics.ts";

const tick = () => new Promise(setImmediate);
const prefix = "CBA_BROWSER_PREVIEW ";
test("projection keeps only safe typed fields and distinguishes missing from real zero", async () => {
  const lines = [];
  const diagnostics = new BrowserPreviewDiagnostics((line) => lines.push(line));
  const secret = "http://localhost:1337/token-or-private-label";
  diagnostics.observe(
    secret,
    undefined,
    {
      visible: [secret],
      controls: [{ label: secret }],
      limited: true,
      extra: secret,
    },
    {
      width: 257,
      height: 0,
      visited: 0,
      visibility: secret,
      ready: "complete",
      body: true,
      path: secret,
    },
  );
  diagnostics.observe("no_eligible_tab");
  await tick();
  assert(lines.every((x) => x.startsWith(prefix) && !x.includes(secret)));
  assert.deepEqual(
    lines.map((x) => JSON.parse(x.slice(prefix.length))),
    [
      {
        sequence: 1,
        event: "observe",
        status: "other",
        visible: 1,
        controls: 1,
        limited: true,
        dom: {
          width: 320,
          height: 0,
          visited: 0,
          visibility: "other",
          ready: "complete",
          body: true,
        },
      },
      { sequence: 2, event: "observe", status: "no_eligible_tab" },
    ],
  );
});

test("output is bounded, and an unavailable sink cannot throw into a caller", async () => {
  const rows = [];
  const diagnostics = new BrowserPreviewDiagnostics((line) =>
    rows.push(JSON.parse(line.slice(prefix.length))),
  );
  for (let i = 0; i < 1000; i++) diagnostics.observe("observed");
  assert.equal(diagnostics.active, false);
  await tick();
  assert.equal(rows.length, 256);
  assert.deepEqual(rows.at(-1), { sequence: 256, event: "capture_limit" });
  const broken = new BrowserPreviewDiagnostics(() => {
    throw Error("private I/O failure");
  });
  assert.doesNotThrow(() => broken.observe("observed"));
  await tick();
  assert.equal(broken.active, false);
});
