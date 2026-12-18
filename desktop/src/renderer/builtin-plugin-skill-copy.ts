import type { LanguageState } from "../desktop-language";

const copies = {
  "context7/context7-documentation": {
    "zh-Hans": "修改前参照对应版本的文档，核对库的 API、框架行为和代码示例。",
    "zh-Hant":
      "修改前參閱對應版本的文件，核對程式庫的 API、框架行為和程式碼範例。",
  },
  "google-workspace/google-workspace-read": {
    "zh-Hans":
      "使用已启用的只读工具，查找和阅读 Google Drive 文档与 Gmail 会话。",
    "zh-Hant":
      "使用已啟用的唯讀工具，尋找及閱讀 Google Drive 文件與 Gmail 對話。",
  },
  "github/github-workflow": {
    "zh-Hans": "查看仓库、排查 Issue 和处理 PR。",
    "zh-Hant": "查看儲存庫、排查 Issue 和處理 PR。",
  },
  "notion/notion-workspace": {
    "zh-Hans": "搜索并阅读 Notion 工作区内容，也可在用户批准后更新。",
    "zh-Hant": "搜尋並閱讀 Notion 工作區內容，也可在使用者核准後更新。",
  },
} satisfies Record<string, Record<"zh-Hans" | "zh-Hant", string>>;

/** Localize authored Settings descriptions, never a similarly named user skill. */
export function builtinPluginSkillDescription(
  skill: { name: string; description: string },
  pluginId: string | undefined,
  locale: LanguageState["locale"],
): string {
  if (!pluginId || locale === "en") return skill.description;
  const key = pluginId + "/" + skill.name;
  return Object.hasOwn(copies, key)
    ? copies[key as keyof typeof copies][locale]
    : skill.description;
}
