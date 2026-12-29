import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";
import { readFile } from "node:fs/promises";
import { rendererStyles } from "../scripts/renderer-styles.mjs";

const compiled = await build({
  entryPoints: ["src/renderer/ui/cn.ts"],
  bundle: true,
  write: false,
  platform: "node",
  format: "esm",
});
const { cn } = await import(
  `data:text/javascript;base64,${Buffer.from(compiled.outputFiles[0].text).toString("base64")}`
);
test("semantic utilities preserve caller overrides rather than relying on CSS order", () => {
  for (const [first, second] of [
    ["z-dropdown", "z-modal"],
    ["rounded-control", "rounded-panel"],
    ["h-control-md", "h-control-lg"],
    ["shadow-float", "shadow-dialog"],
    ["bg-canvas", "bg-action"],
    ["text-primary", "text-muted"],
  ])
    assert.equal(cn(first, second), second);
  assert.equal(cn("text-sm", "text-primary"), "text-sm text-primary");
});

test("production omits showcase code, preview includes it; both compile the same semantic foundation", async () => {
  const results = [];
  for (const enabled of [false, true]) {
    const result = await build({
      entryPoints: ["src/renderer/index.tsx"],
      outfile: "dist/test-foundation/index.js",
      bundle: true,
      write: false,
      minify: true,
      charset: "utf8",
      platform: "browser",
      jsx: "automatic",
      target: "chrome134",
      plugins: [rendererStyles()],
      define: {
        __CLEW_UI_KIT__: String(enabled),
        "process.env.NODE_ENV": '"production"',
      },
    });
    const js = result.outputFiles.find((f) => f.path.endsWith(".js")).text;
    const css = result.outputFiles.find((f) => f.path.endsWith(".css")).text;
    assert.equal(js.includes("标准件验收"), enabled);
    assert.match(css, /--ui-canvas:/);
    assert.match(css, /\.z-modal\{/);
    assert.match(css, /\.h-control-md\{/);
    assert.doesNotMatch(css, /\.z-modal\{[^}]*!important/);
    assert.match(css, /\.xterm \.xterm-viewport\{/);
    results.push(css);
  }
  assert.equal(
    results[0],
    results[1],
    "release and preview use identical compiled CSS",
  );
});

test("semantic tokens do not recreate legacy aliases or relax the package CSP", async () => {
  const tokens = await readFile("src/renderer/styles/tokens.css", "utf8");
  assert.doesNotMatch(tokens, /--(?:bg|fg|line|sel|ink|side|panel|muted)\s*:/);
  const html = await readFile("src/renderer/index.html", "utf8");
  assert.match(html, /script-src 'self';/);
  assert.match(html, /connect-src 'none';/);
  assert.doesNotMatch(html, /script-src[^;]*unsafe/);
});
