import { useI18n } from "./i18n";

const copy: Record<string, [string, string]> = {
  未跟踪: ["Untracked", "未追蹤"],
  冲突: ["Conflict", "衝突"],
  已删除: ["Deleted", "已刪除"],
  新增: ["Added", "新增"],
  修改: ["Modified", "修改"],
  改动审阅: ["Review changes", "改動審閱"],
  更改: ["Changes", "變更"],
  审阅工具: ["Review tools", "審閱工具"],
  刷新更改: ["Refresh changes", "重新整理變更"],
  关闭审阅: ["Close review", "關閉審閱"],
  "整个本地工作树的未提交更改，包括你和 Clew 的改动，不只这一轮。": [
    "Uncommitted changes across the local worktree, including yours and Clew’s, not just this turn.",
    "整個本機工作樹的未提交變更，包括你和 Clew 的改動，不只這一輪。",
  ],
  整个本地工作树: ["Entire local worktree", "整個本機工作樹"],
  未提交: ["Uncommitted", "未提交"],
  文件: ["Files", "檔案"],
  "正在读取更改…": ["Reading changes…", "正在讀取變更…"],
  "当前项目不是 Git 仓库": [
    "This project is not a Git repository",
    "目前專案不是 Git 儲存庫",
  ],
  "打开已有 Git 工作区，即可查看未提交的更改。": [
    "Open an existing Git workspace to review uncommitted changes.",
    "開啟現有 Git 工作區，即可查看未提交的變更。",
  ],
  没有未提交的更改: ["No uncommitted changes", "沒有未提交的變更"],
  "你和 Clew 的本地改动都会显示在这里。": [
    "Local changes by you and Clew appear here.",
    "你和 Clew 的本機改動都會顯示在這裡。",
  ],
  "文件太多，清单仅显示一部分。": [
    "Only part of the file list is shown.",
    "檔案太多，清單僅顯示一部分。",
  ],
  选择文件查看差异: ["Select a file to review its diff", "選擇檔案查看差異"],
  "这里显示完整工作树相对于基线的文本更改。": [
    "Text changes across the worktree relative to its baseline.",
    "這裡顯示完整工作樹相對於基準的文字變更。",
  ],
  当前文件: ["Current file", "目前檔案"],
  仅统计已加载的差异: [
    "Counts include loaded differences only",
    "僅統計已載入的差異",
  ],
  当前文件的新增和删除行数: [
    "Added and removed lines in this file",
    "目前檔案的新增和刪除行數",
  ],
  预览: ["Preview", "預覽"],
  在编辑器打开: ["Open in editor", "在編輯器開啟"],
  已暂存: ["Staged", "已暫存"],
  未暂存: ["Unstaged", "未暫存"],
  "部分内容未加载。": ["Some content has not been loaded.", "部分內容未載入。"],
  预览已截断: ["Truncated preview", "預覽已截斷"],
  长行换行: ["Wrap lines", "長行換行"],
  "正在读取差异…": ["Reading diff…", "正在讀取差異…"],
  二进制文件: ["Binary file", "二進位檔案"],
  "此文件没有可显示的文本差异。": [
    "No displayable text diff for this file.",
    "此檔案沒有可顯示的文字差異。",
  ],
  "没有可显示的文本差异。": [
    "No displayable text differences.",
    "沒有可顯示的文字差異。",
  ],
  文件差异: ["File diff", "檔案差異"],
  "告诉 Clew 这行有什么问题": [
    "Tell Clew what to change on this line",
    "告訴 Clew 這行有什麼問題",
  ],
  取消: ["Cancel", "取消"],
  加入对话草稿: ["Add to conversation draft", "加入對話草稿"],
  差异分页: ["Diff pages", "差異分頁"],
  上页: ["Previous", "上頁"],
  下页: ["Next", "下頁"],
  在当前对话查找: ["Find in this conversation", "在目前對話尋找"],
  查找当前对话: ["Find in this conversation", "尋找目前對話"],
  无匹配: ["No matches", "無符合項目"],
  上一条匹配: ["Previous match", "上一個符合項目"],
  "上一条匹配（Shift + Enter）": [
    "Previous match (Shift + Enter)",
    "上一個符合項目（Shift + Enter）",
  ],
  下一条匹配: ["Next match", "下一個符合項目"],
  "下一条匹配（Enter）": ["Next match (Enter)", "下一個符合項目（Enter）"],
  关闭当前对话查找: ["Close conversation find", "關閉目前對話搜尋"],
  "关闭（Esc）": ["Close (Esc)", "關閉（Esc）"],
  "仅搜当前已显示内容；工具只搜标题。": [
    "Searches displayed content only; tool titles, not payloads.",
    "僅搜尋目前已顯示內容；工具只搜尋標題。",
  ],
  "正在读取…": ["Reading…", "正在讀取…"],
  查更早记录: ["Search earlier history", "查更早記錄"],
  回到最新: ["Jump to latest", "回到最新"],
  宿主权限范围: ["Host permission scope", "宿主權限範圍"],
  "以下是本次申请的权限。此申请尚未批准。": [
    "Permissions requested for this operation. Not yet approved.",
    "以下是本次申請的權限。此申請尚未批准。",
  ],
  请求不受限执行: ["Unrestricted execution requested", "請求不受限執行"],
  请求网络访问: ["Network access requested", "請求網路存取"],
  可读写路径: ["Read/write paths", "可讀寫路徑"],
  "宿主未列出本次申请的额外资源范围，不代表操作已获授权。": [
    "No extra resource scope was reported by the host. This is not authorization.",
    "宿主未列出本次申請的額外資源範圍，不代表操作已獲授權。",
  ],
  待审批的操作: ["Operation awaiting approval", "待核准的操作"],
  "允许这次操作？": ["Allow this operation?", "允許這次操作？"],
  待审批: ["Awaiting approval", "待核准"],
  "工具：": ["Tool: ", "工具："],
  请求的权限: ["Requested permissions", "請求的權限"],
  "原因：": ["Reason: ", "原因："],
  操作详情: ["Operation details", "操作詳情"],
  操作详情正文: ["Operation details content", "操作詳情內文"],
  操作参数: ["Arguments", "操作參數"],
  额外权限: ["Additional permissions", "額外權限"],
  命令策略: ["Command policy", "命令原則"],
  允许一次: ["Allow once", "允許一次"],
  拒绝: ["Deny", "拒絕"],
  结束本轮: ["End turn", "結束本輪"],
};

/** Authored display labels only. Paths, commands and evidence never pass through this table. */
export function useExecutionText() {
  const t = useI18n();
  return (key: string) => {
    const v = copy[key];
    return v ? t(key, v[0], v[1]) : key;
  };
}
