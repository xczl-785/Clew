import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

// Render the actual component, not a duplicate of its filtering policy.
await build({
  stdin: {
    contents: `import React from 'react';
      import { renderToStaticMarkup } from 'react-dom/server';
      import { LaunchModelChoices } from './src/renderer/ComposerChoicePopovers';
      import { applyLanguage } from './src/renderer/i18n';
      import { composerCopy } from './src/renderer/composer-copy';
      export const render = (props) => renderToStaticMarkup(React.createElement(LaunchModelChoices, props));
      export const localFailure = (locale) => {
        globalThis.document = {documentElement: {}};
        applyLanguage({ locale, preference: locale, source: 'test', version: 'test', writable: true });
        return composerCopy('当前模型配置或凭据不可用。本次未发送到模型服务，请核对模型和接入。');
      };`,
    resolveDir: fileURLToPath(new URL("..", import.meta.url)),
    loader: "tsx",
  },
  outfile: fileURLToPath(
    new URL("../dist/tests/model-picker-render.cjs", import.meta.url),
  ),
  bundle: true,
  platform: "node",
  format: "cjs",
  loader: { ".css": "empty" },
});
const { render, localFailure } = createRequire(import.meta.url)(
  "../dist/tests/model-picker-render.cjs",
);
const blocked = [
  "siwc_signed_out",
  "siwc_identity_only",
  "siwc_needs_login",
  "siwc_refresh_uncertain",
  "siwc_unavailable",
  "siwc_unsupported",
  "env_missing",
  "unknown",
  undefined,
];
const allowed = [
  "siwc_ready",
  "not_required",
  "protected_configured",
  "unverified",
  "adc_configured",
];
const profile = (status, i) => ({
  id: `profile-${i}`,
  model: `Model-${i}`,
  credentialStatus: status,
  service: `service-${i}`,
  serviceLabel: `Service-${i}`,
});
const profiles = [...blocked, ...allowed].map(profile);
const props = {
  label: "选择模型",
  profiles,
  labels: new Map(profiles.map((p) => [p.id, p.model])),
  loaded: true,
  waiting: false,
  feedback: null,
  onChoose() {
    throw Error("render cannot select");
  },
};
test("working picker only renders credential-eligible rows, not an unavailable disclosure", () => {
  const html = render(props);
  for (const p of profiles.slice(0, blocked.length))
    assert(
      !html.includes(`>${p.model}<`),
      `${p.credentialStatus} leaked into picker`,
    );
  for (const p of profiles.slice(blocked.length))
    assert(
      html.includes(`data-value="${p.id}"`),
      `${p.credentialStatus} missing`,
    );
  assert(!html.includes("composer-unavailable"));
  assert.equal(
    profiles.length,
    blocked.length + allowed.length,
    "projection leaves source metadata intact",
  );
});
test("a disconnected current choice retains identity and exact reason but cannot be selected", () => {
  const html = render({ ...props, selected: profiles[0].id });
  assert(html.includes("Model-0"));
  assert(html.includes("ChatGPT 账号已断开"));
  assert(html.includes("已无法选择"));
  assert(!html.includes('data-value="profile-0"'));
  assert(
    !html.includes('aria-selected="true"'),
    "must not silently choose another service",
  );
});
test("unknown host status is not reported as an account disconnect", () => {
  const html = render({ ...props, selected: "profile-7" });
  assert(html.includes("桌面未能确认凭据"));
  assert(!html.includes("账号已断开"));
});

test("only unavailable metadata gives setup empty state and current name fallback", () => {
  const html = render({
    ...props,
    profiles: profiles.slice(0, blocked.length),
    selected: "profile-0",
    labels: new Map(),
  });
  assert(html.includes("未找到可选模型"));
  assert(!html.includes("没有匹配"));
  assert(html.includes("Model-0"));
  assert(!html.includes('role="option"'));
});

test("local setup failure has authored three-language copy, not provider diagnostics", () => {
  assert.match(localFailure("en"), /not sent to the model service/);
  assert.match(localFailure("zh-Hant"), /未傳送至模型服務/);
  assert.match(localFailure("zh-Hans"), /未发送到模型服务/);
});
