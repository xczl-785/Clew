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
