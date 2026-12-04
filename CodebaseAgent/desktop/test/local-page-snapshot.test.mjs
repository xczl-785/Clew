import assert from "node:assert/strict";
import { test } from "node:test";
import { checkedLocalPageSnapshot } from "../src/main/local-page-snapshot.ts";

const bundle = (assets = []) => ({
  name: "结果.html",
  html: "<title>本地结果</title>",
  assets,
  omissions: { unavailable: 0, unsupported: 0, too_large: 0 },
});
const css = {
  path: "files/主题.css",
  mime: "text/css",
  data: Buffer.from("body{color:green}").toString("base64"),
};

test("preview bytes become a private exact asset map and a stable content revision", () => {
  const first = checkedLocalPageSnapshot(bundle([css]));
  assert(first);
  assert.equal(
    first.assets.get(css.path).bytes.toString(),
    "body{color:green}",
  );
  assert.equal(
    first.revision,
    checkedLocalPageSnapshot(bundle([css])).revision,
  );
  assert.notEqual(
    first.revision,
    checkedLocalPageSnapshot({ ...bundle([css]), html: "<p>新内容</p>" })
      .revision,
  );
});

test("a display bundle cannot include duplicate or nonlocal keys, arbitrary MIME, or unbounded data", () => {
  assert.equal(checkedLocalPageSnapshot(bundle([css, css])), null);
  for (const path of [
    "../a.css",
    "/a.css",
    "C:\\a.css",
    "a//b.css",
    "结果.html",
  ]) {
    assert.equal(checkedLocalPageSnapshot(bundle([{ ...css, path }])), null);
  }
  assert.equal(
    checkedLocalPageSnapshot(bundle([{ ...css, mime: "text/javascript" }])),
    null,
  );
  assert.equal(
    checkedLocalPageSnapshot(
      bundle([{ ...css, data: "AAAA".repeat(1 << 20) }]),
    ),
    null,
  );
});
