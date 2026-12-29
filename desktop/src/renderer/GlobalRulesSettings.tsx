import { useEffect, useRef, useState } from "react";
import type { GlobalRuleFile } from "../shared";
import { useI18n } from "./i18n";
import { MarkdownRulesEditor } from "./MarkdownRulesEditor";
import { copyFromGesture } from "./rich";
import { formatDisplayPath } from "./SettingsWorkspaces";
import { Check, Copy, Eye, EyeOff } from "lucide-react";
import {
  Badge,
  Button,
  Card,
  Disclosure,
  DisclosureContent,
  DisclosureTrigger,
  IconButton,
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "./ui";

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
  const copyTimer = useRef<ReturnType<typeof setTimeout> | undefined>(
    undefined,
  );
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

  return (
    <section
      className="cba-settings-area cba-global-rules grid min-h-0 min-w-0 grid-rows-[auto_minmax(14rem,1fr)_auto] gap-[9px]"
      aria-labelledby="cba-global-rules-title"
      aria-busy={busy || undefined}
    >
      <div className="cba-settings-group-head">
        <p
          id="cba-global-rules-title"
          className="mt-[3px] mb-0 text-sm text-muted"
        >
          {t(
            "对本机所有项目生效，保存后自下一轮对话起生效。",
            "Applies to all projects on this computer, starting from the next turn.",
            "對本機所有專案生效，儲存後自下一輪對話起生效。",
          )}
        </p>
      </div>
      <Card className="cba-settings-card cba-global-rules-editor grid min-h-0 min-w-0 grid-cols-[minmax(0,1fr)] grid-rows-[auto_minmax(0,1fr)] gap-2.5 rounded-[11px] bg-canvas px-4 py-3.5 [.cba-settings-page_&.cba-global-rules-editor]:gap-2.5 [.cba-settings-page_&.cba-global-rules-editor]:py-3.5">
        {file && (
          <>
            <label htmlFor={inputId} className="cba-settings-sr sr-only">
              {t("全局规则正文", "Global rule text", "全域規則正文")}
            </label>
            <div className="cba-global-rules-meta flex min-w-0 items-center gap-2">
              <Badge
                className="cba-global-rules-badge shrink-0 border-subtle bg-surface px-[7px] py-0.5 text-[11px] font-medium text-muted data-[active=true]:text-primary"
                role="status"
                data-active={!dirty && file.active ? "true" : "false"}
              >
                {dirty
                  ? t("未保存", "Unsaved", "未儲存")
                  : file.active
                    ? t("已生效", "Active", "已生效")
                    : file.exists
                      ? t("内容为空", "Empty", "內容為空")
                      : t("保存时新建", "Created on save", "儲存時建立")}
              </Badge>
              <code
                className="cba-settings-path min-w-0 flex-[1_1_auto] truncate text-xs text-muted select-text"
                title={displayPath}
              >
                {displayPath}
              </code>
              <div className="cba-global-rules-meta-actions inline-flex shrink-0 items-center gap-1">
                <TooltipProvider delayDuration={120}>
                  <Tooltip>
                    <TooltipTrigger asChild>
                      <IconButton
                        size="sm"
                        type="button"
                        className="cba-global-rules-icon-btn size-7 rounded-[6px] border-0 text-muted hover:text-primary focus-visible:text-primary data-[copied=true]:text-primary"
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
                          <Check size={15} aria-hidden="true" />
                        ) : (
                          <Copy size={15} aria-hidden="true" />
                        )}
                      </IconButton>
                    </TooltipTrigger>
                    <TooltipContent side="top" align="end">
                      {copied
                        ? t("已复制", "Copied", "已複製")
                        : t("复制路径", "Copy path", "複製路徑")}
                    </TooltipContent>
                  </Tooltip>
                  <Tooltip>
                    <TooltipTrigger asChild>
                      <IconButton
                        size="sm"
                        type="button"
                        className="cba-global-rules-icon-btn size-7 rounded-[6px] border-0 text-muted hover:text-primary focus-visible:text-primary aria-pressed:text-primary"
                        data-testid="global-rules-mode-toggle"
                        aria-pressed={mode === "preview"}
                        data-tooltip={
                          mode === "preview"
                            ? t("切换为源代码", "View source", "切換為原始碼")
                            : t(
                                "切换为实时预览",
                                "Live preview",
                                "切換為即時預覽",
                              )
                        }
                        aria-label={
                          mode === "preview"
                            ? t("切换为源代码", "View source", "切換為原始碼")
                            : t(
                                "切换为实时预览",
                                "Live preview",
                                "切換為即時預覽",
                              )
                        }
                        onClick={() =>
                          setMode((prev) =>
                            prev === "preview" ? "source" : "preview",
                          )
                        }
                      >
                        {mode === "preview" ? (
                          <Eye size={15} aria-hidden="true" />
                        ) : (
                          <EyeOff size={15} aria-hidden="true" />
                        )}
                      </IconButton>
                    </TooltipTrigger>
                    <TooltipContent side="top" align="end">
                      {mode === "preview"
                        ? t("切换为源代码", "View source", "切換為原始碼")
                        : t("切换为实时预览", "Live preview", "切換為即時預覽")}
                    </TooltipContent>
                  </Tooltip>
                </TooltipProvider>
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
      </Card>
      <div className="cba-global-rules-footer flex min-h-8 flex-wrap-reverse items-center justify-between gap-x-3 gap-y-1.5 px-0.5">
        <p
          role="status"
          className="cba-global-rules-status m-0 flex-[1_1_content] text-xs text-muted"
        >
          {busy
            ? t("正在处理…", "Working…", "處理中…")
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
        <div className="cba-global-rules-actions ms-auto flex flex-wrap gap-1.5">
          {(needsReload || !file) && (
            <Button
              type="button"
              variant="secondary"
              className="cba-settings-secondary h-[30px] px-2.5 text-sm"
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
            </Button>
          )}
          {file && dirty && (
            <>
              <Button
                type="button"
                variant="secondary"
                className="cba-settings-secondary h-[30px] px-2.5 text-sm"
                disabled={busy}
                onClick={cancel}
              >
                {t("取消", "Cancel", "取消")}
              </Button>
              <Button
                type="button"
                variant="primary"
                className="cba-settings-secondary cba-global-rules-save h-[30px] px-2.5 text-sm [.cba-settings-page_&.cba-global-rules-save]:bg-action [.cba-settings-page_&.cba-global-rules-save]:text-action-foreground [.cba-settings-page_&.cba-global-rules-save]:hover:bg-action/90"
                disabled={busy || !valid || needsReload || Boolean(otherSource)}
                onClick={() => void save()}
              >
                {t("保存", "Save", "儲存")}
              </Button>
            </>
          )}
        </div>
      </div>
      {(!valid || problem || (notice === "reloaded" && dirty)) && (
        <div className="cba-global-rules-feedback grid justify-items-start gap-1.5 border-0 border-t border-solid border-subtle pt-2 text-sm">
          {!valid && (
            <p className="cba-settings-error m-0 text-danger" role="alert">
              {t(
                "最多 32 KiB，不含空字符。",
                "Maximum 32 KiB, without NUL.",
                "最多 32 KiB，不含空字元。",
              )}
            </p>
          )}
          {problem && (
            <p className="cba-settings-error m-0 text-danger" role="alert">
              {errorText()}
            </p>
          )}
          {otherSource && (
            <Button
              type="button"
              variant="secondary"
              className="cba-settings-secondary h-[30px] px-2.5 text-sm"
              disabled={busy}
              onClick={() => useFile(otherSource)}
            >
              {t(
                "丢弃草稿并载入当前文件",
                "Discard draft and load current file",
                "捨棄草稿並載入目前檔案",
              )}
            </Button>
          )}
          {notice === "reloaded" && dirty && file && (
            <Disclosure className="min-w-0 max-w-full">
              <DisclosureTrigger className="min-h-7 w-fit gap-2 px-1 py-0.5 text-sm font-normal text-primary">
                {t(
                  "查看磁盘上的最新版",
                  "View the latest saved text",
                  "檢視磁碟上的最新版本",
                )}
              </DisclosureTrigger>
              <DisclosureContent className="max-w-full p-0">
                <pre className="max-h-64 max-w-full overflow-auto whitespace-pre-wrap font-mono text-xs leading-[1.6] text-primary [overflow-wrap:anywhere] code-scaled:text-[length:var(--desktop-code-font)]">
                  {file.content}
                </pre>
              </DisclosureContent>
            </Disclosure>
          )}
        </div>
      )}
    </section>
  );
}
