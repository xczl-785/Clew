import { useEffect, useState } from "react";
import type { DesktopAPI, RewindPoint, RewindPreview } from "../shared";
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
  Input,
} from "./ui";
import { RotateCcw } from "lucide-react";
import { tr } from "./i18n";
function rewindError(error: unknown) {
  const text = String(error);
  if (/source_busy|source_held/.test(text))
    return tr(
      "会话仍在运行或被另一客户端占用。请先停止或等待结束，文件未还原。",
    );
  if (/preview_changed|external_conflicts/.test(text))
    return tr("文件在预览之后发生了变化，请重新预览后再确认。");
  if (/checkpoint_unavailable/.test(text))
    return tr("此轮的代码快照已不可用，仍可选择仅分叉对话。");
  if (/retention_must_be_positive/.test(text))
    return tr("保留轮数必须是正整数。");
  return text;
}
export function RewindDialog({
  api,
  projectId,
  threadId,
  cutoff,
  close,
  done,
}: {
  api: DesktopAPI;
  projectId: string;
  threadId: string;
  cutoff?: number;
  close: () => void;
  done: (threadId?: string) => void;
}) {
  const [points, setPoints] = useState<RewindPoint[]>([]),
    [id, setId] = useState(""),
    [preview, setPreview] = useState<RewindPreview>(),
    [mode, setMode] = useState<
      "code" | "code_and_conversation" | "conversation"
    >("code"),
    [overwrite, setOverwrite] = useState(false),
    [busy, setBusy] = useState(false),
    [error, setError] = useState(""),
    [coverage, setCoverage] = useState(""),
    [retention, setRetention] = useState("100"),
    [target] = useState(() => `fork-${crypto.randomUUID()}`);
  useEffect(() => {
    let mounted = true;
    api
      .rewind(projectId, threadId, { op: "list" })
      .then((r) => {
        if (!mounted) return;
        setPoints(r.points || []);
        setId(
          (r.points?.find((p) => p.cutoff === cutoff) || r.points?.[0])?.id ||
            "",
        );
        setCoverage(r.coverage || "");
        setRetention(String(r.retention || 100));
      })
      .catch((e) => {
        if (mounted) setError(rewindError(e));
      });
    return () => {
      mounted = false;
    };
  }, [api, projectId, threadId, cutoff]);
  useEffect(() => {
    setPreview(undefined);
    setOverwrite(false);
  }, [id]);
  const run = async (confirm: boolean) => {
    setBusy(true);
    setError("");
    try {
      if (!confirm) {
        const p = await api.rewind(projectId, threadId, { op: "preview", id });
        setPreview(p as RewindPreview);
        if (p.coverage === "conversation_only") setMode("conversation");
      } else if (preview) {
        const r = await api.rewind(projectId, threadId, {
          op: "confirm",
          id,
          token: preview.token,
          mode,
          overwrite,
          target_id: target,
        });
        done(r.fork?.threadId);
      }
    } catch (e) {
      setError(rewindError(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      onOpenChange={(v) => {
        if (!v && !busy) close();
      }}
    >
      <DialogContent className="max-w-3xl space-y-3">
        <DialogTitle className="flex items-center gap-2">
          <RotateCcw size={18} />
          {tr("撤销此回合")}
        </DialogTitle>
        <p>{tr("恢复到所选回合开始前。原会话持久记录不会被删除。")}</p>
        <p className="text-muted text-sm">
          {coverage.startsWith("Git")
            ? tr("Git：覆盖已跟踪及未忽略文件，不含构建缓存与子模块内部。")
            : coverage.startsWith("Non-Git")
              ? tr(
                  "普通目录：仅覆盖编辑工具触及文件，不追踪任意命令的全盘副作用。",
                )
              : coverage}
        </p>
        <Select value={id} onValueChange={setId} disabled={busy}>
          <SelectTrigger aria-label={tr("选择回合")}>
            <SelectValue placeholder={tr("选择回合")} />
          </SelectTrigger>
          <SelectContent>
            {points.map((p) => (
              <SelectItem key={p.id} value={p.id}>
                {p.recovery
                  ? tr("恢复中断轮的代码（需确认）")
                  : p.protection
                    ? tr("撤回上次代码恢复")
                    : p.label}{" "}
                · {p.files ?? "?"} {tr("文件")}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Select
          value={mode}
          onValueChange={(v) => {
            setMode(v as typeof mode);
            setOverwrite(false);
          }}
          disabled={busy}
        >
          <SelectTrigger aria-label={tr("恢复模式")}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem
              value="code"
              disabled={preview?.coverage === "conversation_only"}
            >
              {tr("仅恢复代码，保留对话")}
            </SelectItem>
            <SelectItem
              value="code_and_conversation"
              disabled={
                preview?.coverage === "conversation_only" ||
                !!points.find(
                  (p) => p.id === id && (p.protection || p.recovery),
                )
              }
            >
              {tr("恢复代码并分叉到轮前")}
            </SelectItem>
            <SelectItem
              value="conversation"
              disabled={
                !!points.find(
                  (p) => p.id === id && (p.protection || p.recovery),
                )
              }
            >
              {tr("仅分叉对话，代码不动")}
            </SelectItem>
          </SelectContent>
        </Select>
        {preview && (
          <>
            <div className="max-h-32 overflow-auto text-sm">
              {preview.files.map((f) => (
                <div key={f.path}>
                  {f.kind}: {f.path}
                </div>
              ))}
            </div>
            <pre className="max-h-72 overflow-auto whitespace-pre-wrap text-xs rounded-md border border-border p-3">
              {preview.coverage === "conversation_only"
                ? tr("此轮没有保留的工作区代码快照，可仅分叉对话。")
                : preview.diff || tr("没有文件差异")}
            </pre>
            {preview.nextDiffOffset != null && (
              <Button
                variant="secondary"
                disabled={busy}
                onClick={async () => {
                  setBusy(true);
                  try {
                    const next = await api.rewind(projectId, threadId, {
                      op: "preview",
                      id,
                      diff_offset: preview.nextDiffOffset!,
                    });
                    if (next.token !== preview.token) {
                      setPreview(undefined);
                      setError(tr("文件已变化，请重新预览"));
                    } else
                      setPreview({
                        ...preview,
                        diff: preview.diff + (next.diff || ""),
                        nextDiffOffset: next.nextDiffOffset,
                      });
                  } catch (e) {
                    setError(rewindError(e));
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                {tr("继续读取差异")}
              </Button>
            )}
            {preview.conflicts.length > 0 && mode !== "conversation" && (
              <div role="alert">
                <p>{tr("检测到外部修改，以下文件与轮后快照不同：")}</p>
                <pre className="max-h-24 overflow-auto">
                  {preview.conflicts.join("\n")}
                </pre>
                <Button
                  variant={overwrite ? "danger" : "secondary"}
                  onClick={() => setOverwrite(!overwrite)}
                  disabled={busy}
                >
                  {overwrite
                    ? tr("已选择覆盖这些外部修改")
                    : tr("明确选择覆盖还原")}
                </Button>
              </div>
            )}
          </>
        )}
        <div className="flex items-center gap-2 text-sm">
          <span>{tr("保留改动轮数")}</span>
          <Input
            aria-label={tr("保留改动轮数")}
            type="number"
            min={1}
            value={retention}
            onChange={(e) => setRetention(e.target.value)}
            className="w-24"
          />
          <Button
            variant="secondary"
            disabled={busy}
            onClick={() => {
              setBusy(true);
              api
                .rewind(projectId, threadId, {
                  op: "set_retention",
                  turns: Number(retention),
                })
                .catch((e) => setError(rewindError(e)))
                .finally(() => setBusy(false));
            }}
          >
            {tr("保存")}
          </Button>
        </div>
        {error && <p role="alert">{error}</p>}
        <div className="flex justify-end gap-2">
          <Button variant="secondary" disabled={busy} onClick={close}>
            {tr("取消")}
          </Button>
          <Button disabled={busy || !id} onClick={() => void run(false)}>
            {tr("预览文件与差异")}
          </Button>
          <Button
            disabled={
              busy ||
              !preview ||
              (mode !== "conversation" &&
                preview.conflicts.length > 0 &&
                !overwrite)
            }
            onClick={() => void run(true)}
          >
            {busy ? tr("处理中…") : tr("确认恢复")}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
