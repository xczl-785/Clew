import assert from "node:assert/strict";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";

const compiled = await build({
  entryPoints: [
    fileURLToPath(
      new URL("../src/renderer/settings-search.ts", import.meta.url),
    ),
  ],
  bundle: true,
  write: false,
  platform: "node",
  format: "esm",
});
const { filterArchiveTitles, filterSettingsShortcuts, settingsShortcuts } =
  await import(
    "data:text/javascript;base64," +
      Buffer.from(compiled.outputFiles[0].text).toString("base64")
  );
const shortcutNames = (query, mac = true, mode = "enter") =>
  filterSettingsShortcuts(settingsShortcuts(mac, mode), query).map(
    (row) => row.command,
  );

test("looks up action names, displayed keys, and written platform aliases", () => {
  assert.deepEqual(shortcutNames("  已加载会话 "), ["查找已加载会话"]);
  for (const variant of ["⌘+F", "Cmd+F", "Command F", "Ｍｅｔａ＋Ｆ", "⌘f"])
    assert.deepEqual(shortcutNames(variant), ["在当前会话查找"]);
  assert.deepEqual(shortcutNames("cmd+comma"), ["打开设置"]);
  assert.deepEqual(shortcutNames("Escape"), ["关闭当前面板"]);
  assert.deepEqual(shortcutNames("Ctrl + B", false), ["显示或隐藏侧栏"]);
  assert.deepEqual(shortcutNames("ControlK", false), ["查找已加载会话"]);
  assert.deepEqual(shortcutNames("Cmd+F", false), []);
  assert.deepEqual(shortcutNames("没有此命令"), []);
  assert.equal(shortcutNames("  ").length, 7);
});

test("recognizes the actual composer binding in each current send mode", () => {
  for (const mode of ["enter", "multiline_modifier", "modifier"]) {
    assert.deepEqual(shortcutNames("⌘+Return", true, mode), ["提交消息"]);
    assert.deepEqual(shortcutNames("Ctrl+Return", false, mode), ["提交消息"]);
    assert.deepEqual(shortcutNames("⇧ Enter", true, mode), ["输入框换行"]);
  }
  assert.deepEqual(shortcutNames("Enter", true, "enter"), ["提交消息"]);
  assert.deepEqual(shortcutNames("Enter", true, "multiline_modifier"), [
    "提交消息",
    "输入框换行",
  ]);
  assert.deepEqual(shortcutNames("Enter", true, "modifier"), ["输入框换行"]);
});

test("archive search matches loaded titles only, retaining their identity and order", () => {
  const loaded = [
    { id: "1", title: "更新 README" },
    { id: "secret-needle", title: "" },
    { id: "2", title: "README 归档" },
  ];
  assert.strictEqual(filterArchiveTitles(loaded, " "), loaded);
  const matched = filterArchiveTitles(loaded, " ｒｅａｄＭＥ ");
  assert.deepEqual(matched, [loaded[0], loaded[2]]);
  assert.strictEqual(matched[1], loaded[2]);
  assert.deepEqual(filterArchiveTitles(loaded, "secret-needle"), []);
  assert.deepEqual(filterArchiveTitles([loaded[0]], "归档"), []);
  assert.deepEqual(filterArchiveTitles(loaded, "归档"), [loaded[2]]);
});
