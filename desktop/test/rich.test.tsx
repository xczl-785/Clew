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

import { Ask } from "../src/renderer/parts";
import type { Approval } from "../src/renderer/session";

function renderApproval(a: Approval) {
  const card = renderToStaticMarkup(
    <Ask
      a={a}
      answer={() => assert.fail("inspection must not answer")}
      disabled={false}
    />,
  );
  const group = card.match(
    /<section[^>]*data-testid="approval-host-scope"[^>]*>([\s\S]*?)<\/section>/,
  )?.[1];
  assert.ok(group, "host scope is a distinct section");
  return { card, group, summary: card.slice(0, card.indexOf("<details")) };
}

test("approval details project host paths, not patch targets or raw model permission arguments", () => {
  const { card, group, summary } = renderApproval({
    request_id: 0,
    tool: "apply_patch",
    reason: "",
    arguments: {
      patch:
        "*** Begin Patch\n*** Update File: within.txt\n@@\n+synthetic-body-marker\n*** Update File: restricted.txt\n@@\n+x\n*** End Patch",
      additional_permissions: { readwrite: ["/fixture/not-a-host-path.txt"] },
    },
    scope: {
      readwrite: ["/fixture/restricted.txt"],
      network: true,
      unrestricted: false,
      unknown: "synthetic-scope-extra-marker",
    },
    extra: true,
    policy: null,
  });
  assert.match(summary, /改动 within\.txt，另 1 个目标/);
  assert.match(summary, /本次请求可读写 1 个路径/);
  assert.doesNotMatch(summary, /\/fixture\/|synthetic-body-marker/);
  assert.match(group, /可读写路径（1）/);
  assert.match(group, /\/fixture\/restricted\.txt/);
  assert.match(group, /请求网络访问/);
  assert.match(group, /此申请尚未批准/);
  assert.doesNotMatch(
    group,
    /within\.txt|not-a-host-path|synthetic|请求不受限执行|&quot;network&quot;|false/,
  );
  assert.doesNotMatch(card, /synthetic-scope-extra-marker/);
  assert.ok(card.indexOf("宿主权限范围") < card.indexOf("操作参数"));
  assert.match(card, /操作参数[\s\S]*synthetic-body-marker/);
  assert.match(card, /操作参数[\s\S]*not-a-host-path\.txt/);
  assert.match(card, /data-testid="approve-once"/);
  assert.match(card, /data-testid="approve-deny"/);
});

test("approval with no reported extra permissions does not claim a denial or successful authorization", () => {
  const sample: Approval = {
    request_id: 0,
    tool: "run_command",
    reason: "",
    arguments: {
      command: "git status",
      additional_permissions: { network: true },
    },
    scope: null,
    extra: null,
    policy: null,
  };
  for (const scope of [
    null,
    { readwrite: [], network: false, unrestricted: false },
    {
      readwrite: [{ path: "not-a-path" }, ""],
      network: "true",
      unrestricted: 1,
    },
  ]) {
    const { group, summary } = renderApproval({ ...sample, scope });
    assert.match(group, /宿主未列出本次申请的额外资源范围，不代表操作已获授权/);
    assert.doesNotMatch(group, /请求网络访问|不受限执行|已禁止|not-a-path/);
    assert.match(summary, /命令：git status/);
  }
});

test("host scope distinguishes unrestricted and network requests and keeps path lines unambiguous", () => {
  const normalPath = "C:\\fixture\\physical target.txt";
  const unusualPath = "/fixture/item\nspoof\u202e";
  const { group } = renderApproval({
    request_id: 0,
    tool: "run_command",
    reason: "",
    arguments: { command: "git status" },
    scope: {
      readwrite: [normalPath, unusualPath],
      network: false,
      unrestricted: true,
    },
    extra: null,
    policy: "synthetic",
  });
  assert.match(group, /请求不受限执行/);
  assert.doesNotMatch(group, /请求网络访问/);
  assert.ok(
    group.includes(
      normalPath + "\n〔控制字符已转义〕 /fixture/item\\u000aspoof\\u202e",
    ),
  );
  assert.ok(!group.includes(unusualPath));
});

import { Message } from "../src/renderer/parts";
import { ActivityRows } from "../src/renderer/ActivityRows";
import type { Item } from "../src/renderer/session";
test("transcript progress is unboxed prose; real command details remain a single disclosure", () => {
  const progress = renderToStaticMarkup(
    <Message
      transcript
      item={{ id: "p", kind: "process", text: "Checking the actual state." }}
    />,
  );
  assert.match(progress, /message process/);
  assert.doesNotMatch(progress, /data-ui="disclosure-trigger"|工作过程/);
  const tool = renderToStaticMarkup(
    <Message
      transcript
      item={{
        id: "t",
        kind: "tool",
        text: "run_command",
        activity: {
          state: "success",
          arguments: '{"command":"git status --short"}',
        },
        detail: "clean",
      }}
    />,
  );
  assert.match(tool, /运行命令/);
  const summary = tool.slice(
    tool.indexOf("<button"),
    tool.indexOf("</button>"),
  );
  assert.doesNotMatch(summary, /git status --short/);
  assert.match(tool, /git status --short/);
  assert.match(tool, /run_command/);
  assert.equal((tool.match(/data-ui="disclosure-trigger"/g) || []).length, 1);
});

test("real active work is expanded; completed work is folded with final and user steer outside", () => {
  const items: Item[] = [
    { id: "u", kind: "user", text: "Inspect", turnKey: "s:1" },
    { id: "p", kind: "process", text: "Checking the entry", turnKey: "s:1" },
    {
      id: "t",
      kind: "tool",
      text: "run_command",
      turnKey: "s:1",
      activity: { state: "success" },
    },
    { id: "steer", kind: "user", text: "Also verify tests", turnKey: "s:1" },
    { id: "q", kind: "process", text: "Checking tests", turnKey: "s:1" },
    {
      id: "a",
      kind: "assistant",
      text: "**Done**",
      turnKey: "s:1",
      elapsedMs: 61000,
    },
  ];
  const render = (item: Item, hideElapsed?: boolean) => (
    <Message key={item.id} transcript item={item} hideElapsed={hideElapsed} />
  );
  const active = renderToStaticMarkup(
    <ActivityRows items={items} activeTurnKey="s:1" render={render} />,
  );
  assert.equal(
    (
      active.match(
        /<div data-state="open"[^>]*class="turn-work\b[^>]*data-active="true"/g,
      ) || []
    ).length,
    1,
  );
  assert.match(active, /class="turn-work-continuation\b[^"]*\bblock\b/);
  const complete = renderToStaticMarkup(
    <ActivityRows items={items} render={render} />,
  );
  assert.doesNotMatch(complete, /data-state="open"/);
  assert.equal((complete.match(/耗时 1 分 1 秒/g) || []).length, 1);
  assert.match(
    complete,
    /<\/div><div><article aria-label="你" class="message\b[^"]*\buser\b[^"]*">/,
  );
  assert.match(
    complete,
    /<\/div><div><article aria-label="Clew" class="message\b[^"]*\bassistant\b[^"]*">/,
  );
  assert.match(complete, /<strong>Done<\/strong>/);
});
