import assert from "node:assert/strict";
import test from "node:test";
import { builtinPluginSkillDescription } from "../src/renderer/builtin-plugin-skill-copy.ts";

test("settings translate the exact built-in owner and skill, not manual skills with the same name", () => {
  for (const [owner, name, hans, hant] of [
    [
      "github",
      "github-workflow",
      "处理 GitHub 仓库、议题和拉取请求。",
      "處理 GitHub 儲存庫、議題和提取要求。",
    ],
    [
      "notion",
      "notion-workspace",
      "搜索并阅读 Notion 工作区内容，也可在用户批准后更新。",
      "搜尋並閱讀 Notion 工作區內容，也可在使用者核准後更新。",
    ],
    [
      "context7",
      "context7-documentation",
      "修改前参照对应版本的文档，核对库的 API、框架行为和代码示例。",
      "修改前參閱對應版本的文件，核對程式庫的 API、框架行為和程式碼範例。",
    ],
  ]) {
    const skill = { name, description: "Original catalog description." };
    assert.equal(builtinPluginSkillDescription(skill, owner, "zh-Hans"), hans);
    assert.equal(builtinPluginSkillDescription(skill, owner, "zh-Hant"), hant);
    assert.equal(
      builtinPluginSkillDescription(skill, owner, "en"),
      skill.description,
    );
    assert.equal(
      builtinPluginSkillDescription(skill, undefined, "zh-Hans"),
      skill.description,
    );
    assert.equal(
      builtinPluginSkillDescription(skill, "other", "zh-Hans"),
      skill.description,
    );
  }
});
