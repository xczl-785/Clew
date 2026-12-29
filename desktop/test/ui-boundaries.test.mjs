import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  baselinePath,
  scanSource,
  scanRenderer,
  groupOccurrences,
  checkBoundaries,
  pruneBaseline,
} from "../scripts/check-ui-boundaries.mjs";

const empty = () => ({ version: 1, legacy: [], visualizations: [] });
const allow = (file, source) => ({
  ...empty(),
  legacy: groupOccurrences(scanSource(file, source)),
});
const addedRules = (file, source, baseline = empty()) =>
  checkBoundaries(scanSource(file, source), baseline).added.map(
    (item) => item.rule,
  );

test("new TSX native controls include multiline and expression-valued input types", () => {
  const source = `export function Bad() { return <><select\n aria-label="choose" /><dialog /><details /><input type={"checkbox"} /><input type={\`radio\`} /></>; }`;
  assert.deepEqual(addedRules("New.tsx", source), [
    "native-select",
    "native-dialog",
    "native-details",
    "native-checkbox",
    "native-radio",
  ]);
  assert.equal(scanSource("New.tsx", "\n\nconst a = <select />;")[0].line, 3);
});

test("an old file is not an exemption: even an identical new select exceeds its allowance", () => {
  const old = "const first = <select aria-label='model' />;";
  const baseline = allow("Old.tsx", old);
  assert.deepEqual(addedRules("Old.tsx", old, baseline), []);
  assert.deepEqual(
    addedRules(
      "Old.tsx",
      `${old}\nconst second = <select aria-label='model' />;`,
      baseline,
    ),
    ["native-select"],
  );
  assert.deepEqual(
    addedRules(
      "Old.tsx",
      `${old}\nconst second = <select aria-label='other' />;`,
      baseline,
    ),
    ["native-select"],
  );
});

test("file moves and rule substitutions cannot borrow another occurrence's allowance", () => {
  const source = "const a = <select />;";
  const baseline = allow("Old.tsx", source);
  assert.deepEqual(addedRules("New.tsx", source, baseline), ["native-select"]);
  assert.deepEqual(addedRules("Old.tsx", "const a = <dialog />;", baseline), [
    "native-dialog",
  ]);
});

test("new CSS is blocked outside the two foundation files; third-party imports remain legal", () => {
  assert.deepEqual(addedRules("foo.css", ".a { display: flex }"), [
    "legacy-css",
  ]);
  assert.deepEqual(addedRules("nested/foo.css", ""), ["legacy-css"]);
  assert.deepEqual(addedRules("styles/foo.css", ""), ["legacy-css"]);
  assert.deepEqual(
    addedRules(
      "styles/index.css",
      "@import 'tailwindcss'; @theme { --color-canvas: var(--ui-canvas); }",
    ),
    [],
  );
  assert.deepEqual(
    addedRules("index.tsx", "import '@xterm/xterm/css/xterm.css';"),
    [],
  );
});

test("literal colors in old CSS still require their own occurrence allowances", () => {
  const old = ".a { color: #fff; }";
  const baseline = allow("old.css", old);
  const result = addedRules(
    "old.css",
    old +
      "\n.b { color: #fff; background: rgb(1, 2, 3); border-color: #abcd; }",
    baseline,
  );
  assert.deepEqual(result, [
    "hardcoded-color",
    "hardcoded-color",
    "hardcoded-color",
  ]);
});

test("literal hex and rgb in TSX, TS, templates and arbitrary Tailwind values are blocked", () => {
  assert.deepEqual(
    addedRules(
      "New.tsx",
      `const a = <div style={{ color: '#aabbcc', background: 'rgba(1,2,3,.2)' }} className="bg-[#ff00ff]" />;`,
    ),
    ["hardcoded-color", "hardcoded-color", "hardcoded-color"],
  );
  assert.deepEqual(addedRules("theme.ts", "const a = `#aabbccdd`;"), [
    "hardcoded-color",
  ]);
});

test("comments, CSS ID selectors and semantic token references are not color debt", () => {
  assert.deepEqual(
    addedRules(
      "styles/index.css",
      "/* color: #fff */ #abc { color: var(--ui-text); }",
    ),
    [],
  );
  assert.deepEqual(
    addedRules(
      "New.tsx",
      '// <select /> #fff\nconst a = <Input value="safe" />;',
    ),
    [],
  );
});

test("only tokens.css allows colors and layer numbers; ui/ is not a blanket escape hatch", () => {
  assert.deepEqual(
    addedRules(
      "styles/tokens.css",
      ":root { --ui-text: #123456; --ui-layer-modal: 60; }",
    ),
    [],
  );
  assert.deepEqual(
    addedRules("styles/index.css", ".a { color: #fff; z-index: 80; }"),
    ["hardcoded-color", "magic-z-index"],
  );
  assert.deepEqual(
    addedRules(
      "ui/Bad.tsx",
      "const a = <select style={{ zIndex: 40, color: '#fff' }} />;",
    ),
    ["native-select", "magic-z-index", "hardcoded-color"],
  );
  assert.deepEqual(
    addedRules(
      "ui/Good.tsx",
      'const a = <RadixSelect.Root><RadixSelect.Trigger /><Input /><input type="text" /><textarea /></RadixSelect.Root>;',
    ),
    [],
  );
});

test("only the persistent workspace surface owns a native top-layer dialog", () => {
  const adapter = '<dialog {...props} ref={ref} data-ui="persistent-dialog" />';
  assert.deepEqual(
    addedRules("ui/Dialog.tsx", "const surface = " + adapter),
    [],
  );
  assert.deepEqual(
    addedRules(
      "RightWorkspace.tsx",
      "const surface = <PersistentDialogSurface />;",
    ),
    [],
  );
  assert.deepEqual(
    addedRules("Other.tsx", "const surface = <PersistentDialogSurface />;"),
    ["persistent-dialog-use"],
  );
  assert.deepEqual(
    addedRules("RightWorkspace.tsx", "const surface = " + adapter),
    ["native-dialog"],
  );
  assert.deepEqual(addedRules("ui/Dialog.tsx", "const extra = <dialog />;"), [
    "native-dialog",
  ]);
  assert.deepEqual(addedRules("ui/Other.tsx", "const surface = " + adapter), [
    "native-dialog",
  ]);
});

test("Tailwind numeric z-index utilities cannot bypass the semantic layer tokens", () => {
  const source = `const a=<div className="z-50 z-[9999] -z-10 z-[-1] hover:z-50 md:!z-[9999] [&:focus]:-z-20 z-30! [z-index:500]"/>;`;
  assert.deepEqual(
    addedRules("New.tsx", source),
    Array(9).fill("magic-z-index"),
  );
  assert.deepEqual(addedRules("New.ts", 'const layers = "z-0";'), [
    "magic-z-index",
  ]);
  assert.equal(
    scanSource("New.tsx", '\nconst x = <div className="\n  z-50" />;')[0].line,
    3,
  );
});

test("Tailwind semantic z-index utilities and variable references remain legal", () => {
  assert.deepEqual(
    addedRules(
      "New.tsx",
      `const a=<div className="z-modal z-[var(--ui-layer-modal)] z-(--ui-layer-modal) hover:z-tooltip z-auto foo-z-50 z-50-marker" />;`,
    ),
    [],
  );
});

test("all inline SVG is blocked except the exact, reasoned data-visualization occurrence", () => {
  const graphic =
    'const a = <svg viewBox="0 0 20 20"><circle r={percent} /></svg>;';
  const baseline = {
    ...empty(),
    visualizations: groupOccurrences(scanSource("Gauge.tsx", graphic)).map(
      (item) => ({ ...item, reason: "measured capacity ring" }),
    ),
  };
  assert.deepEqual(addedRules("Gauge.tsx", graphic, baseline), []);
  assert.deepEqual(
    addedRules(
      "Gauge.tsx",
      `${graphic}\nconst b = <svg><path /></svg>;`,
      baseline,
    ),
    ["inline-svg"],
  );
  assert.deepEqual(addedRules("Other.tsx", graphic, baseline), ["inline-svg"]);
  assert.deepEqual(
    addedRules("Gauge.tsx", graphic.replace("circle", "path"), baseline),
    ["inline-svg"],
  );
});

test("three native helper windows only are excluded; similarly named and new HTML is checked", () => {
  const source =
    '<select></select><svg></svg><input type="checkbox"><div style="color:#fff">';
  for (const file of [
    "credential.html",
    "confirmation.html",
    "browser-annotation-editor.html",
  ])
    assert.deepEqual(addedRules(file, source), []);
  for (const file of ["new.html", "nested/credential.html"])
    assert.deepEqual(addedRules(file, source), [
      "native-select",
      "inline-svg",
      "native-checkbox",
      "hardcoded-color",
    ]);
});

test("removed debt fails as stale, prune tightens counts and cannot bless new violations", () => {
  const source = "const a = <select />; const b = <select />;";
  const baseline = allow("Old.tsx", source);
  const changed = scanSource(
    "Old.tsx",
    "const a = <select />; const b = <dialog />;",
  );
  assert.equal(checkBoundaries(changed, baseline).stale.length, 1);
  const pruned = pruneBaseline(changed, baseline);
  assert.equal(pruned.legacy[0].count, 1);
  assert.deepEqual(
    checkBoundaries(changed, pruned).added.map((item) => item.rule),
    ["native-dialog"],
  );
  assert.deepEqual(pruneBaseline([], baseline).legacy, []);
});

test("recursive filesystem scan blocks a real newly created foo.css and select", () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "clew-ui-boundaries-"));
  try {
    fs.mkdirSync(path.join(root, "nested"));
    fs.writeFileSync(
      path.join(root, "nested", "New.tsx"),
      "\nconst a = <select />;",
    );
    fs.writeFileSync(path.join(root, "foo.css"), ".foo { color: #fff; }");
    const { added } = checkBoundaries(scanRenderer(root), empty());
    assert.equal(added.length, 3);
    assert.ok(
      added.some(
        (item) =>
          item.file === "nested/New.tsx" &&
          item.line === 2 &&
          item.rule === "native-select",
      ),
    );
    assert.ok(
      added.some(
        (item) => item.file === "foo.css" && item.rule === "legacy-css",
      ),
    );
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test("checked-in migration baseline is current and each persistent SVG exception explains why", () => {
  const baseline = JSON.parse(fs.readFileSync(baselinePath, "utf8"));
  assert.equal(baseline.version, 1);
  assert.ok(
    baseline.visualizations.every(
      (item) =>
        item.rule === "inline-svg" &&
        item.count === 1 &&
        item.reason?.length > 20,
    ),
  );
  const result = checkBoundaries(scanRenderer(), baseline);
  assert.deepEqual(result.added, []);
  assert.deepEqual(result.stale, []);
});
