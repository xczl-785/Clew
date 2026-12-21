import assert from "node:assert/strict";
import test from "node:test";
import { settingsCatalog } from "../src/renderer/settings-locales.ts";

test("the GitHub detail separates PAT, terminal fallback, and write settings in all three languages", () => {
  for (const [key, en, hant] of [
    ["GitHub 远程工具", /remote tools/, /遠端工具/],
    ["登录 GitHub", /Sign in to GitHub/, /登入 GitHub/],
    ["切换到 GitHub 登录", /Switch to GitHub sign-in/, /切換至 GitHub 登入/],
    ["在 GitHub 创建 PAT", /Create a PAT on GitHub/, /建立 PAT/],
    ["尚未添加 PAT", /No PAT added/, /尚未新增 PAT/],
    ["备选方式：本机 gh 命令行", /Alternative: local gh CLI/, /本機 gh 命令列/],
    ["只读模式", /Read-only mode/, /唯讀模式/],
    [
      "允许 Agent 创建或编辑 Issue 和 PR；仅限选中的类别，且 PAT 须有写入权限。",
      /create or edit issues and PRs.*PAT has write access/,
      /建立或編輯 Issue 和 PR.*PAT 須有寫入權限/,
    ],
    ["技术信息", /Technical details/, /技術資訊/],
  ]) {
    assert.ok(Object.hasOwn(settingsCatalog, key), key);
    assert.match(settingsCatalog[key][0], en);
    assert.match(settingsCatalog[key][1], hant);
  }
  assert.equal(
    Object.keys(settingsCatalog).some((key) =>
      key.includes("permissions.network"),
    ),
    false,
  );
});
