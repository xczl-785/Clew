import { useI18n } from "./i18n";
const copy: Record<string, [string, string]> = {
  创建中: ["Creating", "建立中"],
  运行中: ["Running", "執行中"],
  空闲: ["Idle", "閒置"],
  运行失败: ["Failed", "執行失敗"],
  正在关闭: ["Closing", "正在關閉"],
  "未加载 · 已保存": ["Unloaded · saved", "未載入 · 已儲存"],
  已关闭: ["Closed", "已關閉"],
  "旧记录 · 状态未知": ["Legacy · state unknown", "舊記錄 · 狀態未知"],
  记录不可用: ["Record unavailable", "記錄無法使用"],
  "无法读取子代理记录。": [
    "Could not read subagent records.",
    "無法讀取子代理記錄。",
  ],
  "正在读取…": ["Reading…", "正在讀取…"],
  "列出的是上次成功读取的记录。": [
    "Showing the last successful read.",
    "列出的是上次成功讀取的記錄。",
  ],
  重试: ["Retry", "重試"],
  刷新: ["Refresh", "重新整理"],
  返回列表: ["Back to list", "返回清單"],
  "来自当前父会话，只显示已提交活动，不代表业务已完成。": [
    "Current parent session; only committed activity, not proof of task completion.",
    "來自目前父工作階段，只顯示已提交活動，不代表工作已完成。",
  ],
  "已保存的只读快照，不代表子代理正在运行。": [
    "Saved read-only snapshot; not evidence the subagent is running.",
    "已儲存的唯讀快照，不代表子代理正在執行。",
  ],
  "诊断：": ["Diagnostic: ", "診斷："],
  初始任务: ["Initial task", "初始任務"],
  "没有已保存的消息。": ["No saved messages.", "沒有已儲存的訊息。"],
  "已跳过部分新版或损坏的历史记录，原始记录仍保留。": ["Some newer or damaged historical records were skipped. Original records are preserved.", "已略過部分新版或損壞的歷史記錄，原始記錄仍保留。"],
  "末尾有未完成记录，未将其显示为完成。": [
    "The incomplete tail is not shown as completed.",
    "末尾有未完成記錄，未將其顯示為完成。",
  ],
  较早记录: ["Earlier records", "較早記錄"],
  较新记录: ["Newer records", "較新記錄"],
  子代理: ["Subagents", "子代理"],
  "仅查看当前父会话的直接子代理；查看不会启动或恢复执行。": [
    "Only direct children of the current parent. Viewing never starts or resumes execution.",
    "僅查看目前父工作階段的直接子代理；查看不會啟動或恢復執行。",
  ],
  查找子代理: ["Find subagent", "尋找子代理"],
  "查找名称、任务或 ID": ["Find name, task or ID", "尋找名稱、任務或 ID"],
  当前父会话的驻留状态与已保存记录: [
    "Resident state and saved records of this parent session",
    "目前父工作階段的駐留狀態與已儲存記錄",
  ],
  "已保存的只读记录，未连接运行态": [
    "Saved read-only records; no runtime connection",
    "已儲存的唯讀記錄，未連接執行態",
  ],
  "仅显示前 256 条记录。": [
    "Only the first 256 records are shown.",
    "僅顯示前 256 條記錄。",
  ],
  "记录 ": ["Record ", "記錄 "],
  "记录诊断：": ["Record diagnostic: ", "記錄診斷："],
  "没有匹配的子代理。": ["No matching subagents.", "沒有相符的子代理。"],
  "此会话没有保存子代理记录。": [
    "No saved subagents in this conversation.",
    "此對話沒有儲存子代理記錄。",
  ],
  宿主策略允许: ["Allowed by host policy", "宿主策略允許"],
  宿主策略禁止: ["Blocked by host policy", "宿主策略禁止"],
  完全访问策略: ["Full-access policy", "完全存取策略"],
  用户决定: ["User decision", "使用者決定"],
  自动审查: ["Automatic review", "自動審查"],
  当前会话已批同一动作: [
    "Same action approved in this session",
    "目前工作階段已批准同一動作",
  ],
  未记录来源: ["Source not recorded", "未記錄來源"],
  允许一次: ["Allow once", "允許一次"],
  当前会话允许: ["Allow for this session", "目前工作階段允許"],
  拒绝: ["Denied", "拒絕"],
  终止: ["Aborted", "終止"],
  超时: ["Timed out", "逾時"],
  审查失败: ["Review failed", "審查失敗"],
  转人工确认: ["User confirmation required", "轉人工確認"],
  调用参数: ["Arguments", "呼叫參數"],
  审批结果: ["Approval result", "核准結果"],
  来源: ["Source", "來源"],
  决定: ["Decision", "決定"],
  未记录决定: ["No recorded decision", "未記錄決定"],
  已接纳启动: ["Start admitted", "已接納啟動"],
  是: ["Yes", "是"],
  否: ["No", "否"],
  权限版本: ["Permission version", "權限版本"],
  风险: ["Risk", "風險"],
  授权依据: ["Authorization", "授權依據"],
  失败原因: ["Failure reason", "失敗原因"],
  "审批记录不代表工具执行成功，也不是新的授权。": [
    "Approval receipts are not execution success or new authorization.",
    "核准記錄不代表工具執行成功，也不是新的授權。",
  ],
  本轮改动: ["Turn changes", "本輪改動"],
  补丁改动: ["Patch changes", "修補改動"],
  请求修改的路径: ["Requested paths", "請求修改的路徑"],
  本轮净差异: ["Turn net diff", "本輪淨差異"],
  这次补丁: ["This patch", "這次修補"],
  "部分差异不完整，不能据此证明整个工作树状态。": [
    "Some differences are incomplete; this is not proof of the entire worktree state.",
    "部分差異不完整，不能據此證明整個工作樹狀態。",
  ],
  "只表示这次调用或本轮已有回执，不替代右侧工作树审阅。": [
    "This call or turn only. It does not replace worktree review on the right.",
    "只表示這次呼叫或本輪已有回執，不取代右側工作樹審閱。",
  ],
  工具输出: ["Tool output", "工具輸出"],
  尚无输出: ["No output yet", "尚無輸出"],
  "参数或输出已截断，仅显示保留部分。": [
    "Arguments or output are truncated; only the retained portion is shown.",
    "參數或輸出已截斷，僅顯示保留部分。",
  ],
  没有净文本差异: ["No net text differences", "沒有淨文字差異"],
  差异不可用: ["Diff unavailable", "差異無法使用"],
};
/** Keys are authored UI copy only, never transcript or tool payloads. */
export function useActivityText() {
  const t = useI18n();
  return (key: string) => {
    const v = copy[key];
    return v ? t(key, v[0], v[1]) : key;
  };
}
