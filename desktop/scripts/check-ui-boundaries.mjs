/** Progressive UI guardrail. Baseline entries match occurrences, never whole source files.
 * Run --prune-baseline after migration: it can only remove/reduce existing allowances.
 * ui/ has no blanket exemption: ordinary dialogs use Radix; the persistent
 * workspace adapter alone owns its native top-layer element.
 * Only styles/tokens.css owns literal colors/z-indices. The three native helper HTML
 * windows are outside this React migration. Data SVG exceptions are exact, explained records.
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import postcss from "postcss";

const desktop = fileURLToPath(new URL("../", import.meta.url));
export const rendererRoot = path.join(desktop, "src/renderer");
export const baselinePath = path.join(
  desktop,
  "scripts/ui-boundaries-baseline.json",
);
const excluded = new Set([
  "credential.html",
  "confirmation.html",
  "browser-annotation-editor.html",
]);
const colors =
  /#[\da-fA-F]{8}\b|#[\da-fA-F]{6}\b|#[\da-fA-F]{4}\b|#[\da-fA-F]{3}\b|\brgba?\([^)]*\)/g;
// Tailwind's direct numeric utilities, with optional variant/important/negative
// prefixes. Semantic layer names and CSS-variable references stay allowed.
const numericLayerUtilities =
  /(?:^|[\s"'`:}])(!?(?:-?z-(?:\d+|\[[+-]?\d+\])|\[z-index:[+-]?\d+\])!?)(?=$|[\s"'`])/g;
const normalize = (value) => value.replace(/\s+/g, " ").trim();
const key = ({ file, rule, signature }) =>
  JSON.stringify([file, rule, signature]);

export function scanSource(file, source) {
  if (excluded.has(file)) return [];
  const found = [];
  const add = (rule, offset, signature) =>
    found.push({
      file,
      rule,
      line: source.slice(0, offset).split("\n").length,
      signature: normalize(signature),
    });
  const findColors = (text, offset, signature) => {
    for (const match of text.matchAll(colors))
      add(
        "hardcoded-color",
        offset + match.index,
        `${signature} :: ${match[0]}`,
      );
  };
  if (file.endsWith(".css")) {
    if (file !== "styles/index.css" && file !== "styles/tokens.css")
      add("legacy-css", 0, file);
    if (file === "styles/tokens.css") return found;
    try {
      postcss.parse(source, { from: file }).walkDecls((decl) => {
        const start = decl.source.start.offset;
        findColors(
          decl.value,
          start + decl.prop.length + decl.raws.between.length,
          `${decl.prop}: ${decl.value}`,
        );
        if (decl.prop === "z-index" && /^-?\d+$/.test(decl.value.trim()))
          add("magic-z-index", start, decl.toString());
      });
    } catch (error) {
      add(
        "invalid-css",
        error.input?.offset ?? 0,
        error.reason ?? error.message,
      );
    }
    return found;
  }
  if (/\.[cm]?[jt]sx?$/.test(file)) {
    const tree = ts.createSourceFile(
      file,
      source,
      ts.ScriptTarget.Latest,
      true,
      /[jt]sx$/.test(file) ? ts.ScriptKind.TSX : ts.ScriptKind.TS,
    );
    const visit = (node) => {
      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        const name = node.tagName.getText(tree);
        const persistentSurface =
          file === "ui/Dialog.tsx" &&
          normalize(node.getText(tree)) ===
            '<dialog {...props} ref={ref} data-ui="persistent-dialog" />';
        if (
          ["select", "dialog", "details"].includes(name) &&
          !persistentSurface
        )
          add(`native-${name}`, node.getStart(tree), node.getText(tree));
        if (name === "PersistentDialogSurface" && file !== "RightWorkspace.tsx")
          add("persistent-dialog-use", node.getStart(tree), node.getText(tree));
        if (name === "svg")
          add(
            "inline-svg",
            node.getStart(tree),
            ts.isJsxOpeningElement(node)
              ? node.parent.getText(tree)
              : node.getText(tree),
          );
        if (name === "input") {
          const type = node.attributes.properties.find(
            (attr) =>
              ts.isJsxAttribute(attr) && attr.name.getText(tree) === "type",
          )?.initializer;
          const value =
            type &&
            (ts.isStringLiteral(type)
              ? type.text
              : ts.isJsxExpression(type) &&
                  type.expression &&
                  (ts.isStringLiteral(type.expression) ||
                    ts.isNoSubstitutionTemplateLiteral(type.expression))
                ? type.expression.text
                : undefined);
          if (value === "checkbox" || value === "radio")
            add(`native-${value}`, node.getStart(tree), node.getText(tree));
        }
      }
      if (
        ts.isStringLiteral(node) ||
        ts.isNoSubstitutionTemplateLiteral(node) ||
        ts.isTemplateHead(node) ||
        ts.isTemplateMiddle(node) ||
        ts.isTemplateTail(node)
      ) {
        const text = node.getText(tree);
        const start = node.getStart(tree);
        findColors(text, start, text);
        for (const match of text.matchAll(numericLayerUtilities))
          add(
            "magic-z-index",
            start + match.index + match[0].length - match[1].length,
            `${text} :: ${match[1]}`,
          );
      }
      if (
        ts.isPropertyAssignment(node) &&
        node.name.getText(tree).replace(/["']/g, "") === "zIndex" &&
        ts.isNumericLiteral(node.initializer)
      )
        add("magic-z-index", node.getStart(tree), node.getText(tree));
      ts.forEachChild(node, visit);
    };
    visit(tree);
    return found;
  }
  if (file.endsWith(".html")) {
    // Independent windows above are the only exclusions; newly added HTML is not exempt.
    const clean = source.replace(/<!--[\s\S]*?-->/g, (comment) =>
      comment.replace(/[^\n]/g, " "),
    );
    for (const match of clean.matchAll(
      /<(select|dialog|details|input|svg)\b(?:"[^"]*"|'[^']*'|[^'">])*>/gi,
    )) {
      const tag = match[1].toLowerCase();
      const type =
        tag === "input"
          ? /\btype\s*=\s*["']?(checkbox|radio)\b/i
              .exec(match[0])?.[1]
              .toLowerCase()
          : undefined;
      if (tag !== "input" || type)
        add(
          tag === "svg" ? "inline-svg" : `native-${type ?? tag}`,
          match.index,
          match[0],
        );
    }
    findColors(clean, 0, "HTML literal");
  }
  return found;
}

export function scanRenderer(root = rendererRoot) {
  const found = [];
  const walk = (dir) => {
    for (const entry of fs
      .readdirSync(dir, { withFileTypes: true })
      .sort((a, b) => a.name.localeCompare(b.name))) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.isFile() && /\.(css|html|[cm]?[jt]sx?)$/.test(entry.name))
        found.push(
          ...scanSource(
            path.relative(root, full).split(path.sep).join("/"),
            fs.readFileSync(full, "utf8"),
          ),
        );
    }
  };
  walk(root);
  return found;
}

export function groupOccurrences(occurrences) {
  const grouped = new Map();
  for (const occurrence of occurrences) {
    const id = key(occurrence);
    if (grouped.has(id)) grouped.get(id).count++;
    else grouped.set(id, { ...occurrence, count: 1 });
  }
  return [...grouped.values()];
}

export function checkBoundaries(occurrences, baseline) {
  const remaining = new Map();
  for (const entry of [...baseline.legacy, ...baseline.visualizations])
    remaining.set(key(entry), (remaining.get(key(entry)) ?? 0) + entry.count);
  const added = occurrences.filter((occurrence) => {
    const id = key(occurrence),
      count = remaining.get(id) ?? 0;
    if (!count) return true;
    remaining.set(id, count - 1);
    return false;
  });
  const stale = [...baseline.legacy, ...baseline.visualizations].filter(
    (entry) => remaining.get(key(entry)) > 0,
  );
  return { added, stale };
}

export function pruneBaseline(occurrences, baseline) {
  const counts = new Map(
    groupOccurrences(occurrences).map((entry) => [key(entry), entry.count]),
  );
  const prune = (entries) =>
    entries.flatMap((entry) => {
      const count = Math.min(entry.count, counts.get(key(entry)) ?? 0);
      counts.set(key(entry), (counts.get(key(entry)) ?? 0) - count);
      return count ? [{ ...entry, count }] : [];
    });
  return {
    ...baseline,
    legacy: prune(baseline.legacy),
    visualizations: prune(baseline.visualizations),
  };
}

function main() {
  const args = process.argv.slice(2);
  if (args.some((arg) => arg !== "--prune-baseline"))
    throw new Error(
      "Usage: node scripts/check-ui-boundaries.mjs [--prune-baseline]",
    );
  const occurrences = scanRenderer();
  let baseline = JSON.parse(fs.readFileSync(baselinePath, "utf8"));
  if (args.includes("--prune-baseline")) {
    baseline = pruneBaseline(occurrences, baseline);
    fs.writeFileSync(baselinePath, `${JSON.stringify(baseline, null, 2)}\n`);
  }
  const { added, stale } = checkBoundaries(occurrences, baseline);
  for (const item of added)
    console.error(
      `src/renderer/${item.file}:${item.line}: [${item.rule}] ${item.signature.slice(0, 180)}`,
    );
  for (const item of stale)
    console.error(
      `src/renderer/${item.file}:${item.line}: [stale-baseline] ${item.rule} allowance no longer fully used; run npm run check:ui-boundaries -- --prune-baseline`,
    );
  if (added.length || stale.length) {
    console.error(
      `UI boundaries failed: ${added.length} new violation(s), ${stale.length} stale allowance(s). New violations must be migrated, not re-baselined.`,
    );
    process.exitCode = 1;
  } else
    console.log(
      `UI boundaries passed: ${baseline.legacy.filter((item) => item.rule === "legacy-css").length} legacy CSS files, ${baseline.legacy.reduce((sum, item) => sum + item.count, 0)} legacy occurrences, ${baseline.visualizations.length} exact data-visualization exception(s).`,
    );
}
if (
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
)
  main();
