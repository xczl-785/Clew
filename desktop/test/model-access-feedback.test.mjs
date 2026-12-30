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
    ["proxy_config", /代理配置无效.*系统代理/],
    ["proxy_automatic", /不支持自动代理.*直连/],
    ["proxy_failed", /代理发现或连接失败.*重试/],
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

test("Google failures distinguish catalog, auth, request encoding and resource limits", () => {
  assert.match(
    modelAccessFeedback("google_catalog_unavailable", "catalog", tr),
    /目录.*仍保留.*手动/,
  );
  assert.match(
    modelAccessFeedback("google_authentication", "probe", tr),
    /ADC/,
  );
  assert.match(
    modelAccessFeedback("google_rate_limited", "probe", tr),
    /可用资源/,
  );
  assert.match(
    modelAccessFeedback("google_invalid_request", "probe", tr),
    /协议或签名/,
  );
  assert.equal(
    modelAccessFeedback("google_raw_token=secret", "probe", tr),
    undefined,
  );
});
