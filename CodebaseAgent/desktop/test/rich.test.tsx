import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import assert from "node:assert/strict";
import test from "node:test";
import { Rich, webURL, copyFromGesture } from "../src/renderer/rich";

test("renders GFM table, fenced code, ordered list and link controls without injecting provider markup", () => {
  const result = renderToStaticMarkup(
    <Rich
      text={
        '# Result\n\n1. **one**\n2. two\n\n|a|b|\n|-|-|\n|1|2|\n\n~~~js\nconst s = "<script>";\n~~~\n\n[Documentation](https://example.org/guide)\n\n![diagram](https://example.org/image.png)\n\n<img src=x onerror=alert(1)>'
      }
    />,
  );
  assert.match(result, /<table>/);
  assert.match(result, /<ol>/);
  assert.match(result, /<strong>one<\/strong>/);
  assert.match(result, /const s = &quot;&lt;script&gt;&quot;;/);
  assert.match(result, /复制所示代码/);
  assert.match(result, /复制链接地址/);
  assert.doesNotMatch(result, /<img |<script|onerror=/i);
  assert.match(result, /\[图片：diagram\]/);
});
test("user-generated URLs cannot launch local file, credentials, an alternate scheme, or a protocol-relative target", () => {
  for (const s of [
    "javascript:alert(1)",
    "file:///etc/passwd",
    "data:text/html,hi",
    "//example.org/a",
    "https://user:pw@example.org/a",
    "https://example.org/\nfoo",
    "https:\\\\example.org",
    "https://example.org/" + "a".repeat(2048),
  ])
    assert.equal(webURL(s), null);
  assert.equal(
    webURL("https://example.org/book#p2"),
    "https://example.org/book#p2",
  );
});
test("long answers render incrementally, not as an unbounded DOM on first render", () => {
  const view = renderToStaticMarkup(
    <Rich text={"x".repeat(20000) + "secret-end"} />,
  );
  assert.doesNotMatch(view, /secret-end/);
  assert.match(view, /继续显示/);
});
test("copy uses only a synthetic write sink and preserves exact user text", async () => {
  const real = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  const writes: string[] = [];
  Object.defineProperty(globalThis, "navigator", {
    configurable: true,
    value: {
      clipboard: {
        writeText: async (v: string) => {
          writes.push(v);
        },
      },
    },
  });
  try {
    await copyFromGesture("  const n = 2;\n");
    assert.deepEqual(writes, ["  const n = 2;\n"]);
  } finally {
    if (real) Object.defineProperty(globalThis, "navigator", real);
    else Reflect.deleteProperty(globalThis, "navigator");
  }
});

import { approvalContext } from "../src/renderer/approval";
test("approval summary names only patch headers and reports explicit privileges", () => {
  const p = approvalContext({
    request_id: 0,
    tool: "apply_patch",
    reason: "",
    arguments: {
      patch:
        "*** Begin Patch\n*** Update File: a.txt\n@@\n+*** Add File: fake.txt\n*** Delete File: b.txt\n*** End Patch",
    },
    scope: { network: true, unrestricted: true, readwrite: ["/fixture"] },
    extra: null,
    policy: null,
  });
  assert.equal(p.target, "改动 a.txt，另 1 个目标");
  assert.equal(p.rights.length, 3);
});
