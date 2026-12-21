import assert from "node:assert/strict";
import test from "node:test";
import { settingsCatalog } from "../src/renderer/settings-locales.ts";

test("the GitHub detail separates device login, terminal CLI, and write settings in all three languages", () => {
  for (const [key, en, hant] of [
    ["GitHub 远程工具", /remote tools/, /遠端工具/],
    [
      "已通过 GitHub App 设备登录（Device Flow）连接，可在此断开。",
      /GitHub App Device Flow/,
      /裝置登入/,
    ],
    ["登录 GitHub", /Sign in to GitHub/, /登入 GitHub/],
    ["记下弹窗中的设备码，前往 GitHub 完成授权。", /device code/, /裝置碼/],
    [
      "gh 与插件独立登录。插件登录或断开不会更改本机 gh 的账号。",
      /signs in separately/,
      /各自登入/,
    ],
    ["备选方式：本机 gh 命令行", /Alternative: local gh CLI/, /本機 gh 命令列/],
    ["只读模式", /Read-only mode/, /唯讀模式/],
    [
      "关闭只读后，Agent 可在所选类别内创建或编辑 Issue 和 PR，仍需 GitHub 授予相应写入权限。",
      /create or edit issues and PRs.*GitHub grants write access/,
      /建立或編輯 Issue 和 PR.*GitHub 授予對應的寫入權限/,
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
