import assert from "node:assert/strict";
import { test } from "node:test";
import { modelAccessFeedback } from "../src/renderer/model-access-feedback.ts";
const tr = (text) => text;
test("feedback accepts bounded codes, not provider text", () => {
  for (const [code, expected] of [
    ["http_401", /401.*认证/],
    ["http_403", /403.*权限/],
    ["http_429", /429.*重试/],
    ["timeout", /超时.*重试/],
    ["network", /网络.*重试/],
    ["probe_mismatch", /已收到模型回复/],
  ]) {
    assert.match(
      modelAccessFeedback("model_access_" + code, "probe", tr),
      expected,
    );
  }
  assert.equal(
    modelAccessFeedback("model_access_private-secret", "probe", tr),
    undefined,
  );
  assert.equal(
    modelAccessFeedback("HTTP 401 raw upstream key", "catalog", tr),
    undefined,
  );
  assert.match(
    modelAccessFeedback("model_access_http_404", "catalog", tr),
    /模型目录.*不代表模型调用不可用/,
  );
  assert.match(
    modelAccessFeedback("model_access_http_404", "probe", tr),
    /模型 ID/,
  );
});
