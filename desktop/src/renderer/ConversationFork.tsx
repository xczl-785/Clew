import { useEffect, useId, useRef, useState } from "react";
import type {
  DesktopAPI,
  ForkChoices,
  ForkResult,
  PendingFork,
} from "../shared";
import {
  Button,
  Dialog,
  DialogContent,
  DialogTitle,
  Select,
  SelectTrigger,
  SelectValue,
  SelectContent,
  SelectItem,
} from "./ui";
import { translate, tr } from "./i18n";
import { errText } from "./review";

export function forkFailure(error: unknown, reading = false) {
  const code = errText(error);
  if (/fork_sidecar_unsupported/.test(code))
    return translate(
      "当前运行核心不支持会话分叉，请在方便时使用匹配版本重开；原任务未停止。",
      "The running core does not support conversation forks. Reopen with a matching version when convenient; the source task was not stopped.",
      "目前執行核心不支援對話分叉，請在方便時使用相符版本重開；原任務未停止。",
    );
  if (/fork_source_held/.test(code))
    return translate(
      "此会话由另一客户端占用。请在持有者上分叉，或释放后重试；原会话未停止。",
      "Another client holds this conversation. Fork from that client or retry after release; the source was not stopped.",
      "此對話由另一用戶端佔用。請在持有者上分叉，或釋放後重試；原對話未停止。",
    );
  if (/fork_source_busy/.test(code))
    return translate(
      "来源会话仍在运行。可选择已完成的历史轮；不会停止或释放原会话。",
      "The source is running. Choose a completed turn; the source will not be stopped or released.",
      "來源對話仍在執行。可選擇已完成的歷史輪；不會停止或釋放原對話。",
    );
  if (/fork_no_completed_turn/.test(code))
    return translate(
      "此会话还没有可分叉的完整已结束轮。",
      "This conversation has no complete, committed turn to fork.",
      "此對話還沒有可分叉的完整已結束輪。",
    );
  if (/fork_invalid_cutoff/.test(code))
    return translate(
      "所选历史位置已不可用，请重新读取历史轮。",
      "The selected boundary is unavailable. Reload the completed turns.",
      "所選歷史位置已不可用，請重新讀取歷史輪。",
    );
  if (/fork_source_unavailable|fork_invalid_source/.test(code))
    return translate(
      "来源会话不可读取或不支持分叉，原会话未改变。",
      "The source is unreadable or cannot be forked. It is unchanged.",
      "來源對話無法讀取或不支援分叉，原對話未改變。",
    );
  if (/fork_history_too_large/.test(code))
    return translate(
      "历史超过当前分叉读取上限，未创建分叉。",
      "The history exceeds the current fork read limit. No fork was created.",
      "歷史超過目前分叉讀取上限，未建立分叉。",
    );
  if (/fork_conflicting_operation/.test(code))
    return translate(
      "这次操作的分叉身份与现有记录不一致，未再次创建。",
      "This operation conflicts with an existing fork identity. No additional fork was created.",
      "這次操作的分叉身分與現有記錄不一致，未再次建立。",
    );
  if (reading)
    return (
      translate(
        "历史轮读取未完成。请刷新重试；此请求没有创建会话。",
        "The completed turns could not be read. Refresh to retry; this request did not create a conversation.",
        "歷史輪讀取未完成。請重新整理重試；此請求沒有建立對話。",
      ) + ` (${code})`
    );
  return (
    translate(
      "尚未确认分叉结果。重试会核对同一次操作，不会另建重复会话。",
      "The fork result is not yet confirmed. Retry checks the same operation instead of creating another conversation.",
      "尚未確認分叉結果。重試會核對同一次操作，不會另建重複對話。",
    ) + ` (${code})`
  );
}
export function ForkDialog({
  api,
  source,
  mode,
  fixedCutoff,
  pending,
  prepare,
  settle,
  success,
  close,
}: {
  api: Pick<DesktopAPI, "forkChoices" | "forkThread">;
  source: { projectId: string; threadId: string; title: string };
  mode: "latest" | "history";
  fixedCutoff?: number;
  pending: (cutoff?: number) => PendingFork | undefined;
  prepare: (cutoff?: number) => Promise<PendingFork>;
  settle: (operationId: string) => Promise<void>;
  success: (result: ForkResult) => void;
  close: () => void;
}) {
  const [choosing, setChoosing] = useState(mode === "history"),
    [choices, setChoices] = useState<ForkChoices>(),
    [cutoff, setCutoff] = useState<number>(),
    [busy, setBusy] = useState(false),
    [error, setError] = useState(""),
    [attempted, setAttempted] = useState(false),
    [reload, setReload] = useState(0);
  const previousFocus = useRef(document.activeElement);
  const pointLabel = useId();
  const inFlight = useRef(false),
    started = useRef(false),
    mounted = useRef(true);
  useEffect(
    () => () => {
      mounted.current = false;
    },
    [],
  );
  const submit = async (point?: number) => {
    if (inFlight.current) return;
    inFlight.current = true;
    setBusy(true);
    setError("");
    setAttempted(true);
    let request: PendingFork | undefined;
    try {
      request = await prepare(point);
      const result = await api.forkThread(
        source.projectId,
        source.threadId,
        request.operationId,
        point,
      );
      // A failed local UI save must not turn confirmed creation into a new operation.
      await settle(request.operationId);
      success(result);
    } catch (e) {
      if (
        request &&
        /fork_(source_busy|source_held|source_unavailable|invalid_source|no_completed_turn|invalid_cutoff|history_too_large|sidecar_unsupported)\b/.test(
          errText(e),
        )
      )
        await settle(request.operationId);
      if (mounted.current) setError(forkFailure(e));
    } finally {
      inFlight.current = false;
      if (mounted.current) setBusy(false);
    }
  };
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    if (mode === "latest") void submit(fixedCutoff);
  }, []);
  useEffect(() => {
    if (!choosing) return;
    let current = true;
    setChoices(undefined);
    setError("");
    void api
      .forkChoices(source.projectId, source.threadId)
      .then((result) => {
        if (current) setChoices(result);
      })
      .catch((e) => {
        if (current) setError(forkFailure(e, true));
      });
    return () => {
      current = false;
    };
  }, [choosing, reload]);
  return (
    <Dialog
      open
      onOpenChange={(isOpen) => {
        if (!isOpen) close();
      }}
    >
      <DialogContent
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          if (
            previousFocus.current instanceof HTMLElement &&
            previousFocus.current.isConnected
          )
            previousFocus.current.focus({ preventScroll: true });
        }}
        className="max-w-[640px]"
        aria-describedby={undefined}
        closeLabel={tr("关闭")}
      >
        <DialogTitle>{tr("分叉会话")}</DialogTitle>
        <div
          className="mt-3 grid min-w-0 gap-2.5 text-sm text-primary"
          aria-busy={busy || undefined}
          data-testid="fork-dialog"
        >
          <strong className="min-w-0 wrap-anywhere">{source.title}</strong>
          <p className="m-0 text-xs leading-[1.55] text-muted">
            {translate(
              "创建独立会话，保留原会话。两边共用当前项目文件，不回滚文件，也不自动开始任务。",
              "Create an independent conversation and keep the source. Both use the current project files; files are not rolled back and no task starts automatically.",
              "建立獨立對話，保留原對話。兩邊共用目前專案檔案，不回復檔案，也不自動開始任務。",
            )}
          </p>
          {choosing && (
            <>
              <div className="grid min-w-0 gap-[5px] text-sm font-medium">
                <span id={pointLabel}>
                  {translate(
                    "包含所选已结束轮，不带后续内容",
                    "Include the selected completed turn, excluding everything after it",
                    "包含所選已結束輪，不帶後續內容",
                  )}
                </span>
                <Select
                  value={cutoff === undefined ? "" : String(cutoff)}
                  disabled={busy || attempted}
                  onValueChange={(value) =>
                    setCutoff(value ? Number(value) : undefined)
                  }
                >
                  <SelectTrigger
                    className="fork-point-select w-full [&>span]:truncate"
                    aria-labelledby={pointLabel}
                    data-dialog-focus
                    data-testid="fork-point"
                  >
                    <SelectValue placeholder={tr("选择历史轮")} />
                  </SelectTrigger>
                  <SelectContent className="max-w-[calc(100vw-48px)]">
                    {choices?.points.map((p) => (
                      <SelectItem
                        key={p.sequence}
                        value={String(p.sequence)}
                        data-sequence={p.sequence}
                        className="max-w-[calc(100vw-64px)] [&>span:first-child]:truncate"
                      >
                        #{p.ordinal} · {p.label}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
              {!choices && !error && <p role="status">{tr("正在读取会话…")}</p>}
              {choices?.active && (
                <p className="m-0 text-xs leading-[1.55] text-muted">
                  {translate(
                    "原会话仍在运行。这里只复制已结束的历史，不接管或停止它。",
                    "The source is still running. Only completed history is copied; its task is not taken over or stopped.",
                    "原對話仍在執行。這裡只複製已結束的歷史，不接管或停止它。",
                  )}
                </p>
              )}
              {choices && !choices.points.length && (
                <p role="status">{forkFailure("fork_no_completed_turn")}</p>
              )}
              {choices?.truncated && (
                <p role="status">
                  {translate(
                    "仅列出最近可用的一组已结束轮，更早位置未列出。",
                    "Only the most recent available completed turns are listed; earlier boundaries are not shown.",
                    "僅列出最近可用的一組已結束輪，更早位置未列出。",
                  )}
                </p>
              )}
            </>
          )}
          {busy && <p role="status">{tr("正在创建分叉…")}</p>}
          {error && (
            <p
              className="m-0 rounded-md bg-danger-tint px-2 py-1.5 text-sm text-danger"
              role="alert"
            >
              {error}
            </p>
          )}
          <footer className="nav-meta-actions mt-0.5 flex flex-wrap items-center justify-end gap-2">
            <Button type="button" onClick={close}>
              {tr("关闭")}
            </Button>
            {choosing && !busy && (
              <Button
                type="button"
                onClick={() => {
                  setAttempted(false);
                  setCutoff(undefined);
                  setReload((n) => n + 1);
                }}
              >
                {tr("刷新")}
              </Button>
            )}
            {!choosing && fixedCutoff === undefined && error && (
              <Button
                type="button"
                onClick={() => {
                  setAttempted(false);
                  setChoosing(true);
                }}
              >
                {tr("选择历史轮")}
              </Button>
            )}
            {(choosing || error) && (
              <Button
                type="button"
                variant="primary"
                data-testid="fork-submit"
                disabled={busy || (choosing && cutoff === undefined)}
                onClick={() => void submit(choosing ? cutoff : fixedCutoff)}
              >
                {attempted || pending(choosing ? cutoff : fixedCutoff)
                  ? tr("重试同一次分叉")
                  : tr("从此轮分叉")}
              </Button>
            )}
          </footer>
        </div>
      </DialogContent>
    </Dialog>
  );
}
