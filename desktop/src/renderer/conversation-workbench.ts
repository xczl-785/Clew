import { composerCopy } from "./composer-copy";
import { tr, translate } from "./i18n";
import type { History, DraftPermission, WorkingModel } from "../shared";
import { errText } from "./review";
import { live } from "./session";
import { type DraftRange, type DraftSkill } from "../draft-skills";

export const api = window.clew;

export type DraftChange = {
  range?: DraftRange;
  caret?: number;
  skill?: DraftSkill;
};
export type View = {
  key: string;
  pid: string;
  tid?: string;
  sid?: string;
  label?: string;
  base?: History;
  archiveState?: "active" | "archived" | "unavailable";
  writerConflict?: boolean;
  forkSourceUnavailable?: boolean;
  editHistoryBefore?: number;
  editReadbackProblem?: string;
  /** Accepted selection of this active writer; not persisted by the desktop. */
  workingModel?: WorkingModel;
  draftPermission?: DraftPermission;
  permissionRevision?: number;
  busy?: boolean;
  modelSetupFailure?: boolean;
  error?: string;
};
export type ArchiveFailure = {
  projectId: string;
  threadId: string;
  writer: boolean;
  text: string;
};
export const isWriterConflict = (code: string) =>
  /\bthread_(?:already_)?active\b/.test(code);
export const missingModelSetup = (value: string) =>
  /\b(?:model_unavailable|model_credentials_unavailable|model_settings_unavailable|settings_unavailable|config_unavailable)\b/.test(
    value,
  );
export const apiError = (e: unknown) => {
  const s = errText(e);
  if (/\bpolicy_default_rules_invalid\b/.test(s))
    return translate(
      "default.rules 语法或编码有误，规则未保存、操作未获准。请打开权限设置查看文件位置及解析错误，修复后重试。",
      "default.rules has invalid syntax or encoding. Nothing was saved or approved. Open permission settings for the file location and parse error, repair it, and retry.",
      "default.rules 語法或編碼有誤，規則未儲存、操作未獲准。請開啟權限設定查看檔案位置與解析錯誤，修復後重試。",
    );
  if (/\bpolicy_command_forbidden\b/.test(s))
    return translate(
      "当前规则禁止此命令。即使已保存允许规则，也不能覆盖禁令。请在权限设置中检查命令规则后重试。",
      "A current rule forbids this command. Any saved allow rule cannot override it. Review the command rules in permission settings before retrying.",
      "目前規則禁止此命令。即使已儲存允許規則，也不能覆蓋禁令。請在權限設定中檢查命令規則後重試。",
    );
  if (/\bpolicy_save_failed\b/.test(s))
    return translate(
      "规则未保存，操作尚未获准。请在权限设置中刷新规则，并检查规则目录的写入权限或等待其他保存结束后重试。",
      "The rule was not saved and this action is not approved. Refresh command rules in settings, check write access or wait for another save to finish, and retry.",
      "規則未儲存，操作尚未獲准。請在權限設定中重新整理規則，並檢查規則目錄的寫入權限或等待其他儲存結束後重試。",
    );
  if (
    /model_images_unsupported|user_images_unsupported|user_image_model_unsupported|image_capability/.test(
      s,
    )
  )
    return translate(
      "此模型尚未支持用户图片。请切换模型，或移除图片后发送文字。",
      "User images are not supported by this model. Switch models, or remove images to send text.",
      "此模型尚未支援使用者圖片。請切換模型，或移除圖片後傳送文字。",
    );
  if (s === "turn_image_budget_exceeded")
    return translate(
      "本轮图片已达到上限（4 张 / 2 MiB）。这条消息已保留，可排到下一轮发送。",
      "This turn has reached its image limit (4 images / 2 MiB). Your message is preserved and can be queued for the next turn.",
      "本輪圖片已達上限（4 張 / 2 MiB）。這則訊息已保留，可排到下一輪傳送。",
    );
  if (s === "pending_input_capacity")
    return composerCopy("此会话有过多尚未确认的输入，请等待回执。");
  if (/\bmodel_unavailable\b/.test(s))
    return composerCopy(
      "未能为这次会话准备可用模型。草稿仍在，请在输入栏选择模型，或核对接入。",
    );
  if (missingModelSetup(s))
    return composerCopy(
      "未能为这次会话准备可用模型。草稿仍在，请核对模型和接入。",
    );
  if (/thread_archived/.test(s)) return "此会话已归档。恢复后才能继续。";
  if (/invalid_archive_state/.test(s))
    return "无法验证归档状态，已保留会话为只读。";
  if (/project_has_running_terminals/.test(s))
    return translate(
      "此项目仍有运行中的终端。请先从相关会话关闭终端，再移除项目。",
      "Close the project's running terminals before removing the project.",
      "此專案仍有執行中的終端機。請先關閉相關終端機，再移除專案。",
    );
  if (/project_has_open_sessions?/.test(s))
    return "该项目有已打开或正在连接的会话。请先切回相关会话，在左侧该会话的「…」菜单释放后再移除。";
  if (/project_removal_in_progress/.test(s)) return "正在移除项目，请稍候。";
  if (/\b(?:skill_selection_unavailable|invalid_skill_selection)\b/.test(s))
    return composerCopy("所选技能已不可用。草稿仍在，请删除原引用后重新选择。");
  if (/\bskill_catalog_unavailable\b/.test(s))
    return composerCopy("暂时无法校验所选技能。草稿仍在，请稍后重试。");
  if (/\b(?:invalid_model_profile|model_profile_unavailable)\b/.test(s))
    return "选择的模型配置已无法打开。草稿仍在，请在「模型配置」里重新选择或使用共享默认。";
  if (isWriterConflict(s))
    return "无法执行：该会话正在其他地方使用中。若在本应用内打开，可在左侧「…」菜单中释放；若在其他窗口或终端中打开，请先关闭后重试。";
  return s;
};
export function sessionReleaseState(
  view: View | undefined,
  status = live(view?.sid || "").status,
) {
  if (!view?.sid || status === "closed") return;
  return view.busy || status === "running" || status === "finishing"
    ? "busy"
    : "ready";
}
export const byThread = (p: string, t: string) => p + ":" + t;

export function sidebarThreadTitle(threadId: string, title: string) {
  return /^thread-peer-[0-9a-f]+$/.test(threadId) &&
    (!title || title === threadId)
    ? tr("协作会话") + " · #" + threadId.slice(-8)
    : title;
}

export function conversationTitle(view: View | undefined, liveTitle: string) {
  return (
    sidebarThreadTitle(view?.tid || "", view?.label || liveTitle) ||
    (view?.tid ? tr("已保存的会话") : tr("新对话"))
  );
}
