import { useEffect, useRef, useState } from "react";
import type { GlobalRuleFile } from "../shared";
import { useI18n } from "./i18n";
import { MarkdownRulesEditor } from "./MarkdownRulesEditor";
import { copyFromGesture } from "./rich";
import { formatDisplayPath } from "./SettingsWorkspaces";
import "./global-rules-settings.css";

export function GlobalRulesSettings() {
  const t = useI18n();
  const [file, setFile] = useState<GlobalRuleFile>();
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [needsReload, setNeedsReload] = useState(false);
  const [notice, setNotice] = useState<"saved" | "changed" | "reloaded">();
  const [otherSource, setOtherSource] = useState<GlobalRuleFile>();
  const [mode, setMode] = useState<"preview" | "source">("preview");
  const [copied, setCopied] = useState(false);
  const copyTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const dirty = file !== undefined && file.content !== draft;
  const inputId = "cba-global-rules-text";

  useEffect(() => () => clearTimeout(copyTimer.current), []);

  async function copyPath(path: string) {
    try {
      await copyFromGesture(path);
      setCopied(true);
      clearTimeout(copyTimer.current);
      copyTimer.current = setTimeout(() => setCopied(false), 2000);
    } catch {
      setCopied(false);
    }
  }

  function report(error: unknown) {
    const message = error instanceof Error ? error.message : "";
    const code =
      /(?:^|[^a-z_])(version_conflict|busy|global_rules_[a-z_]+)$/.exec(
        message,
      )?.[1] ?? "global_rules_unavailable";
    if (code === "version_conflict" || code === "global_rules_saved_reload") {
      setNeedsReload(true);
    }
    setProblem(code);
  }

  function useFile(value: GlobalRuleFile) {
    setNeedsReload(false);
    setFile(value);
    setDraft(value.content);
    setOtherSource(undefined);
    setProblem("");
  }

  async function reload() {
    setBusy(true);
    setProblem("");
    setNotice(undefined);
    try {
      const latest = await window.clew.globalRules();
      if (dirty && latest.path !== file.path) {
        // An old draft must never be attached to a different effective source.
        setOtherSource(latest);
        setProblem("source_changed");
      } else if (dirty) {
        setNeedsReload(false);
        setOtherSource(undefined);
        setFile(latest);
        setNotice("reloaded");
      } else useFile(latest);
    } catch (error) {
      report(error);
    } finally {
      setBusy(false);
    }
  }

  useEffect(() => {
    void reload();
  }, []);

  async function save() {
    if (!file || !dirty || busy || needsReload || otherSource) return;
    setBusy(true);
    setProblem("");
    setNotice(undefined);
    try {
      const saved = await window.clew.saveGlobalRules(file.version, draft);
      useFile(saved);
      setNotice(file.path === saved.path ? "saved" : "changed");
    } catch (error) {
      report(error);
    } finally {
      setBusy(false);
    }
  }

  const errorText = () => {
    switch (problem) {
      case "version_conflict":
        return t(
          "文件或生效来源在外部变更了。草稿仍在，请先重新读取。",
          "The file or effective source changed elsewhere. Your draft is kept. Reload before saving.",
          "檔案或生效來源已在外部變更。草稿仍在，請先重新讀取。",
        );
      case "source_changed":
        return t(
          "生效文件已切换。可先复制草稿，再载入当前文件。",
          "A different file is now effective. Copy your draft before loading it.",
          "生效檔案已切換。可先複製草稿，再載入目前檔案。",
        );
      case "global_rules_saved_reload":
        return t(
          "已写入文件，但未能确认当前生效来源，请重新读取。",
          "The file was saved, but the effective source could not be confirmed. Reload it.",
          "已寫入檔案，但無法確認目前生效來源，請重新讀取。",
        );
      case "global_rules_invalid":
        return t(
          "规则必须是 UTF-8 纯文本，不含空字符，最多 32 KiB。",
          "Rules must be UTF-8 text without NUL, at most 32 KiB.",
          "規則必須是 UTF-8 純文字，不含空字元，最多 32 KiB。",
        );
      case "global_rules_protected":
        return t(
          "此处只能编辑 Clew 用户目录中的普通规则文件，不能编辑链接或目录。",
          "Only regular rule files in the Clew user directory can be edited here, not links or directories.",
          "此處只能編輯 Clew 使用者目錄中的一般規則檔案，不能編輯連結或目錄。",
        );
      case "global_rules_write_failed":
      case "busy":
        return t(
          "未能保存。草稿仍在，请检查文件是否可写后重试。",
          "Could not save. Your draft is kept. Check that the file is writable and retry.",
          "無法儲存。草稿仍在，請檢查檔案是否可寫後再試。",
        );
      default:
        return t(
          "未能读取全局规则，请检查文件或权限后重试。",
          "Could not read global rules. Check the file or its permissions and retry.",
          "無法讀取全域規則，請檢查檔案或權限後再試。",
        );
    }
  };
  const valid =
    new TextEncoder().encode(draft).byteLength <= 32 * 1024 &&
    !draft.includes("\0");

  function cancel() {
    if (!file || busy) return;
    setDraft(file.content);
    setProblem("");
    setNotice(undefined);
    setNeedsReload(false);
    setOtherSource(undefined);
  }

  const displayPath = file ? formatDisplayPath(file.path) : "";
  const showFooter = busy || dirty || Boolean(notice) || needsReload || !file;

  return (
    <section
      className="cba-settings-area cba-global-rules"
      aria-labelledby="cba-global-rules-title"
      aria-busy={busy || undefined}
    >
      <div className="cba-settings-group-head">
        <p id="cba-global-rules-title">
          {t(
            "对本机所有项目生效，保存后自下一轮对话起生效。",
            "Applies to all projects on this computer, starting from the next turn.",
            "對本機所有專案生效，儲存後自下一輪對話起生效。",
          )}
        </p>
      </div>
      <div className="cba-settings-card cba-global-rules-editor">
        {file && (
          <>
            <label htmlFor={inputId} className="cba-settings-sr">
              {t("全局规则正文", "Global rule text", "全域規則正文")}
            </label>
            <div className="cba-global-rules-meta">
              <span
                className="cba-global-rules-badge"
                data-active={file.active ? "true" : "false"}
              >
                {file.active
                  ? t("已生效", "Active", "已生效")
                  : file.exists
                    ? t("内容为空", "Empty", "內容為空")
                    : t("保存时新建", "Created on save", "儲存時建立")}
              </span>
              <code className="cba-settings-path" title={displayPath}>
                {displayPath}
              </code>
              <div className="cba-global-rules-meta-actions">
                <button
                  type="button"
                  className="cba-global-rules-icon-btn"
                  data-testid="settings-copy-global-rules"
                  data-copied={copied ? "true" : "false"}
                  data-tooltip={
                    copied
                      ? t("已复制", "Copied", "已複製")
                      : t("复制路径", "Copy path", "複製路徑")
                  }
                  aria-label={t(
                    "复制全局 AGENTS.md 路径",
                    "Copy global AGENTS.md path",
                    "複製全域 AGENTS.md 路徑",
                  )}
                  onClick={() => void copyPath(displayPath)}
                >
                  {copied ? (
                    <svg
                      width="15"
                      height="15"
                      viewBox="0 0 24 24"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="2"
                      strokeLinecap="round"
                      strokeLinejoin="round"
                      aria-hidden="true"
                    >
                      <path d="M20 6 9 17l-5-5" />
                    </svg>
                  ) : (
                    <svg
                      width="15"
                      height="15"
                      viewBox="0 0 24 24"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="1.75"
                      strokeLinecap="round"
                      strokeLinejoin="round"
                      aria-hidden="true"
                    >
                      <rect x="9" y="9" width="13" height="13" rx="2" />
                      <path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" />
                    </svg>
                  )}
                </button>
                <button
                  type="button"
                  className="cba-global-rules-icon-btn"
                  data-testid="global-rules-mode-toggle"
                  aria-pressed={mode === "preview"}
                  data-tooltip={
                    mode === "preview"
                      ? t("切换为源代码", "View source", "切換為原始碼")
                      : t("切换为实时预览", "Live preview", "切換為即時預覽")
                  }
                  aria-label={
                    mode === "preview"
                      ? t("切换为源代码", "View source", "切換為原始碼")
                      : t("切换为实时预览", "Live preview", "切換為即時預覽")
                  }
                  onClick={() =>
                    setMode((prev) =>
                      prev === "preview" ? "source" : "preview",
                    )
                  }
                >
                  {mode === "preview" ? (
                    <svg
                      width="15"
                      height="15"
                      viewBox="0 0 24 24"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="1.75"
                      strokeLinecap="round"
                      strokeLinejoin="round"
                      aria-hidden="true"
                    >
                      <path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Z" />
                      <circle cx="12" cy="12" r="3" />
                    </svg>
                  ) : (
                    <svg
                      width="15"
                      height="15"
                      viewBox="0 0 24 24"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="1.75"
                      strokeLinecap="round"
                      strokeLinejoin="round"
                      aria-hidden="true"
                    >
                      <path d="M9.88 9.88a3 3 0 1 0 4.24 4.24" />
                      <path d="M10.73 5.08A10.43 10.43 0 0 1 12 5c6.5 0 10 7 10 7a13.16 13.16 0 0 1-1.67 2.68" />
                      <path d="M6.61 6.61A13.53 13.53 0 0 0 2 12s3.5 7 10 7a9.74 9.74 0 0 0 5.39-1.61" />
                      <line x1="2" y1="2" x2="22" y2="22" />
                    </svg>
                  )}
                </button>
              </div>
            </div>
            <MarkdownRulesEditor
              id={inputId}
              ariaLabel={t("全局规则正文", "Global rule text", "全域規則正文")}
              placeholder={t(
                "在这里写下希望 Clew 在所有项目中遵守的习惯、约束或工作方式…",
                "Add instructions you want Clew to follow across all projects…",
                "在這裡寫下希望 Clew 在所有專案中遵守的習慣、約束或工作方式…",
              )}
              disabled={busy}
              mode={mode}
              value={draft}
              onChange={(next) => {
                setDraft(next);
                if (notice !== "reloaded") setNotice(undefined);
              }}
              onSave={() => void save()}
            />
          </>
        )}
        {showFooter && (
          <div className="cba-global-rules-footer">
            <p role="status" className="cba-global-rules-status">
              {busy
                ? t("正在处理…", "Working…", "處理中…")
                : dirty
                  ? t("有未保存的修改", "Unsaved changes", "有未儲存的變更")
                  : notice === "saved"
                    ? t(
                        "已保存，下轮生效。",
                        "Saved. Takes effect on the next turn.",
                        "已儲存，下一輪生效。",
                      )
                    : notice === "changed"
                      ? t(
                          "已保存，下轮按当前文件读取。",
                          "Saved. Next turn will read the current file.",
                          "已儲存，下一輪依目前檔案讀取。",
                        )
                      : null}
            </p>
            <div className="cba-global-rules-actions">
              {(needsReload || !file) && (
                <button
                  type="button"
                  className="cba-settings-secondary"
                  disabled={busy}
                  onClick={() => void reload()}
                >
                  {dirty
                    ? t(
                        "重新读取（保留草稿）",
                        "Reload, keep draft",
                        "重新讀取（保留草稿）",
                      )
                    : t("重新读取", "Reload", "重新讀取")}
                </button>
              )}
              {file && dirty && (
                <>
                  <button
                    type="button"
                    className="cba-settings-secondary"
                    disabled={busy}
                    onClick={cancel}
                  >
                    {t("取消", "Cancel", "取消")}
                  </button>
                  <button
                    type="button"
                    className="cba-settings-secondary cba-global-rules-save"
                    disabled={
                      busy || !valid || needsReload || Boolean(otherSource)
                    }
                    onClick={() => void save()}
                  >
                    {t("保存", "Save", "儲存")}
                  </button>
                </>
              )}
            </div>
          </div>
        )}
        {(!valid || problem || (notice === "reloaded" && dirty)) && (
          <div className="cba-global-rules-feedback">
            {!valid && (
              <p className="cba-settings-error" role="alert">
                {t(
                  "最多 32 KiB，不含空字符。",
                  "Maximum 32 KiB, without NUL.",
                  "最多 32 KiB，不含空字元。",
                )}
              </p>
            )}
            {problem && (
              <p className="cba-settings-error" role="alert">
                {errorText()}
              </p>
            )}
            {otherSource && (
              <button
                type="button"
                className="cba-settings-secondary"
                disabled={busy}
                onClick={() => useFile(otherSource)}
              >
                {t(
                  "丢弃草稿并载入当前文件",
                  "Discard draft and load current file",
                  "捨棄草稿並載入目前檔案",
                )}
              </button>
            )}
            {notice === "reloaded" && dirty && file && (
              <details>
                <summary>
                  {t(
                    "查看磁盘上的最新版",
                    "View the latest saved text",
                    "檢視磁碟上的最新版本",
                  )}
                </summary>
                <pre>{file.content}</pre>
              </details>
            )}
          </div>
        )}
      </div>
    </section>
  );
}
