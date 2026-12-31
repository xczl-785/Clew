import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";
import { fileURLToPath } from "node:url";
const bundled = await build({
  entryPoints: [
    fileURLToPath(new URL("../src/renderer/i18n.ts", import.meta.url)),
  ],
  bundle: true,
  write: false,
  platform: "node",
  format: "esm",
});
const { tr, applyLanguage } = await import(
  "data:text/javascript;base64," +
    Buffer.from(bundled.outputFiles[0].text).toString("base64")
);
test("only owned authored keys are translated; unknown or prototype strings stay exact", () => {
  globalThis.document = { documentElement: { lang: "" } };
  for (const locale of ["en", "zh-Hant", "zh-Hans"]) {
    applyLanguage({
      locale,
      preference: locale,
      source: "selection",
      writable: true,
      version: "fixture",
    });
    for (const raw of [
      "constructor",
      "__proto__",
      "toString",
      "unrecognized runtime error",
      "old English label",
    ])
      assert.equal(tr(raw), raw);
  }
  applyLanguage({
    locale: "en",
    preference: "en",
    source: "selection",
    writable: true,
    version: "fixture",
  });
  assert.equal(tr("关闭"), "Close");
});

test("permission descriptions accurately keep routine work unprompted and explicit rules effective in every locale", () => {
  globalThis.document = { documentElement: { lang: "" } };
  const cases = [
    [
      "工作区内常规读写直接执行，普通命令在沙箱内免审运行；需要审批时由你确认。",
      "Routine workspace reads and edits run directly, and ordinary commands run in the sandbox without approval. When approval is needed, you decide.",
      "工作區內常規讀寫直接執行，普通命令在沙箱內免審執行；需要審批時由你確認。",
    ],
    [
      "与询问模式使用相同的资源范围；需要审批时由模型审核，显式 prompt 规则仍需人工确认。",
      "Uses the same resource limits as Ask. A model reviews approval requests; explicit prompt rules still require human confirmation.",
      "與詢問模式使用相同的資源範圍；需要審批時由模型審核，顯式 prompt 規則仍需人工確認。",
    ],
    [
      "关闭命令沙箱并允许联网；显式 forbidden、prompt 规则仍拒绝命令，受控文件工具范围不变（启用前需确认）。",
      "Disables command sandboxing and allows network access. Explicit forbidden and prompt rules still block commands; controlled file tools retain their scope. Confirmation required.",
      "關閉命令沙箱並允許連網；顯式 forbidden、prompt 規則仍拒絕命令，受控檔案工具範圍不變（啟用前需確認）。",
    ],
  ];
  for (const [index, locale] of ["zh-Hans", "en", "zh-Hant"].entries()) {
    applyLanguage({
      locale,
      preference: locale,
      source: "selection",
      writable: true,
      version: "fixture",
    });
    for (const row of cases) assert.equal(tr(row[0]), row[index]);
  }
});
