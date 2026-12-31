import { useEffect, useState } from "react";
import {
  GitBranch,
  GitMerge,
  Trash2,
  FileDiff,
  Plus,
  RefreshCw,
} from "lucide-react";
import type {
  DesktopAPI,
  ManagedWorktree,
  WorktreeReply,
  WorktreeRequest,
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
import { errText } from "./review";

export function Worktrees({
  api,
  projectId,
  threadId,
  close,
  opened,
}: {
  api: Pick<DesktopAPI, "worktree" | "forkChoices">;
  projectId: string;
  threadId?: string;
  close: () => void;
  opened: (result: WorktreeReply) => void;
}) {
  const [records, setRecords] = useState<ManagedWorktree[]>([]),
    [selected, setSelected] = useState("");
  const [preview, setPreview] = useState<WorktreeReply>(),
    [busy, setBusy] = useState(false),
    [error, setError] = useState("");
  const [discardIgnored, setDiscardIgnored] = useState(false);
  const [notice, setNotice] = useState(""),
    [confirm, setConfirm] = useState<"merge" | "cleanup">();
  const [points, setPoints] = useState<{ sequence: number; label: string }[]>(
      [],
    ),
    [cutoff, setCutoff] = useState("");
  const call = async (request: WorktreeRequest) => {
    if (!api.worktree)
      throw Error("当前核心不支持隔离工作区，请使用匹配版本。");
    return api.worktree(projectId, request);
  };
  const refresh = async () => {
    const result = await call({ action: "list" });
    setRecords(result.worktrees || []);
    setSelected(
      (old) => old || result.current?.id || result.worktrees?.[0]?.id || "",
    );
  };
  useEffect(() => {
    void refresh().catch((e) => setError(errText(e)));
    if (threadId)
      void api
        .forkChoices(projectId, threadId)
        .then((r) => {
          setPoints(r.points);
          setCutoff(String(r.points.at(-1)?.sequence || ""));
        })
        .catch((e) => setError(errText(e)));
  }, [projectId, threadId]);
  const run = async (request: WorktreeRequest) => {
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const result = await call(request);
      if (request.action === "create" || request.action === "fork") {
        opened(result);
        return;
      }
      if (request.action === "diff") setPreview(result);
      else {
        setConfirm(undefined);
        setPreview(undefined);
        setNotice(
          result.merged === false
            ? `合并冲突，双方均保留：${result.conflicts?.join("、")}`
            : result.cleanupError
              ? `已合入；工作区保留：${result.cleanupError}`
              : "操作完成，原工作区 HEAD、暂存区与 stash 未改变。",
        );
        await refresh();
      }
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  };
  const prepare = async (action: "merge" | "cleanup", discard = false) => {
    setDiscardIgnored(discard);
    setBusy(true);
    setError("");
    try {
      setPreview(await call({ action: "diff", id: selected }));
      setConfirm(action);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close();
      }}
    >
      <DialogContent aria-describedby={undefined} className="max-w-3xl">
        <DialogTitle>隔离工作区</DialogTitle>
        <p className="text-sm text-muted">
          仅管理 Clew 创建的工作区。保留真实改动；合并冲突不会修改原工作区。
        </p>
        <div className="grid gap-3">
          <div className="flex flex-wrap items-center gap-2">
            <Button
              disabled={busy}
              onClick={() => void run({ action: "create" })}
            >
              <Plus size={16} />
              新建隔离会话
            </Button>
            {threadId && (
              <Button
                disabled={busy || !cutoff}
                onClick={() =>
                  void run({
                    action: "fork",
                    thread: threadId,
                    cutoff: Number(cutoff),
                  })
                }
              >
                <GitBranch size={16} />
                分叉到隔离会话
              </Button>
            )}
            <Button
              disabled={busy}
              onClick={() => void refresh().catch((e) => setError(errText(e)))}
              aria-label="刷新"
            >
              <RefreshCw size={16} />
            </Button>
          </div>
          {threadId && points.length > 0 && (
            <Select value={cutoff} onValueChange={setCutoff}>
              <SelectTrigger aria-label="分叉回合">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {points.map((p) => (
                  <SelectItem key={p.sequence} value={String(p.sequence)}>
                    {p.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          )}
          {records.length > 0 ? (
            <Select
              value={selected}
              onValueChange={(id) => {
                setSelected(id);
                setPreview(undefined);
                setConfirm(undefined);
              }}
            >
              <SelectTrigger aria-label="受管工作区">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {records.map((w) => (
                  <SelectItem value={w.id} key={w.id}>
                    {w.branch} · {w.state}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          ) : (
            <p className="text-sm text-muted">
              尚无受管工作区。普通会话和未指定隔离的子 Agent 不受影响。
            </p>
          )}
          {selected && (
            <>
              <p className="break-all text-xs text-muted">
                {records.find((w) => w.id === selected)?.path}
              </p>
              <div className="flex gap-2">
                <Button
                  disabled={busy}
                  onClick={() => void run({ action: "diff", id: selected })}
                >
                  <FileDiff size={16} />
                  查看差异
                </Button>
                <Button disabled={busy} onClick={() => void prepare("merge")}>
                  <GitMerge size={16} />
                  合入原工作区
                </Button>
                <Button disabled={busy} onClick={() => void prepare("cleanup")}>
                  <Trash2 size={16} />
                  安全清理
                </Button>
                <Button
                  disabled={busy}
                  onClick={() => void prepare("cleanup", true)}
                >
                  包含忽略文件清理
                </Button>
              </div>
            </>
          )}
          {preview && (
            <div className="max-h-80 overflow-auto rounded-md border border-line p-3">
              <p className="text-sm">{preview.summary}</p>
              <pre className="whitespace-pre-wrap break-all text-xs">
                {preview.diff || "无代码差异"}
                {preview.ignoredFiles?.length
                  ? `\n忽略文件（target/node_modules 默认视为构建缓存）：\n${preview.ignoredFiles.join("\n")}`
                  : ""}
              </pre>
            </div>
          )}
          {confirm && (
            <div className="flex items-center gap-2">
              <p className="text-sm">
                {confirm === "merge"
                  ? "确认将以上差异合入原工作区？"
                  : discardIgnored
                    ? "确认删除上面列出的所有忽略文件并清理？Git 改动仍受保护。"
                    : "仅清理无改动工作区与构建缓存，其他忽略文件保留。"}
              </p>
              <Button
                variant="primary"
                disabled={busy}
                onClick={() =>
                  void run({ action: confirm, id: selected, discardIgnored })
                }
              >
                确认
              </Button>
              <Button disabled={busy} onClick={() => setConfirm(undefined)}>
                取消
              </Button>
            </div>
          )}
          {notice && (
            <p role="status" className="text-sm text-muted">
              {notice}
            </p>
          )}
          {error && (
            <p role="alert" className="text-sm text-danger">
              {error}
            </p>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}
