import {
  Fragment,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { Patch, Project, Review, WorkspaceContentState } from "../shared";
import {
  ArrowUpRight,
  Check,
  ChevronDown,
  ChevronRight,
  Diff,
  File,
  GitBranch,
  Plus,
  RefreshCw,
} from "lucide-react";
import { Button, IconButton, Textarea } from "./ui";
import { useExecutionText } from "./execution-copy";
import { useI18n } from "./i18n";

export const errText = (e: unknown) =>
  String(e instanceof Error ? e.message : e).replace(
    /^Error invoking remote method '[^']+': (?:Error: )?/,
    "",
  );

const PAGE_SIZE = 150;
type DiffLine = {
  i: number;
  text: string;
  kind: "chunk" | "meta" | "add" | "del" | "context";
  old: string;
  now: string;
};

/** Parse only the existing unified patch. Hunk counts distinguish metadata from
 * actual edited lines beginning with "++ " or "-- ". */
export function diffLines(patch: string): DiffLine[] {
  if (!patch) return [];
  let old = 0,
    now = 0,
    oldLeft = 0,
    newLeft = 0;
  const rows = patch.split("\n");
  if (rows.at(-1) === "") rows.pop();
  return rows.map((text, i) => {
    const h = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/.exec(text);
    if (h) {
      old = Number(h[1]);
      oldLeft = h[2] === undefined ? 1 : Number(h[2]);
      now = Number(h[3]);
      newLeft = h[4] === undefined ? 1 : Number(h[4]);
      return { i, text, kind: "chunk", old: "", now: "" };
    }
    if (text.startsWith("+") && newLeft > 0) {
      newLeft--;
      return { i, text, kind: "add", old: "", now: String(now++) };
    }
    if (text.startsWith("-") && oldLeft > 0) {
      oldLeft--;
      return { i, text, kind: "del", old: String(old++), now: "" };
    }
    if (text.startsWith(" ") && oldLeft > 0 && newLeft > 0) {
      oldLeft--;
      newLeft--;
      return {
        i,
        text,
        kind: "context",
        old: String(old++),
        now: String(now++),
      };
    }
    return { i, text, kind: "meta", old: "", now: "" };
  });
}

/** For text hunks, omit redundant transport headers before the first hunk.
 * Without hunks those records are the only evidence of metadata-only changes. */
export function visibleDiffLines(patch: string): DiffLine[] {
  const rows = diffLines(patch);
  const firstHunk = rows.findIndex((l) => l.kind === "chunk");
  if (firstHunk < 0) return rows;
  return rows.filter(
    (l, i) =>
      i >= firstHunk ||
      l.kind !== "meta" ||
      !/^(diff --git |index |--- |\+\+\+ )/.test(l.text),
  );
}

type ChangedFile = Review["files"][number];
function statusLabel(f: ChangedFile) {
  if (f.status === "??") return "未跟踪";
  if (f.status.includes("U") || /^(AA|DD)$/.test(f.status)) return "冲突";
  if (f.status[1] === "D" || (f.status[0] === "D" && !f.unstaged))
    return "已删除";
  if (f.status.includes("A")) return "新增";
  return "修改";
}
const pathParts = (file: string) => {
  const index = file.lastIndexOf("/");
  return {
    name: file.slice(index + 1),
    parent: index < 0 ? "" : file.slice(0, index),
  };
};

function ReviewEmpty({
  icon,
  title,
  description,
}: {
  icon: "branch" | "check" | "diff" | "file";
  title: string;
  description: string;
}) {
  return (
    <div className="review-empty grid justify-items-start gap-[5px] px-[13px] py-[19px] text-sm [&>svg]:text-muted [&>p]:m-0 [&>p]:text-xs [&>p]:text-muted">
      {icon === "branch" ? (
        <GitBranch size={20} />
      ) : icon === "check" ? (
        <Check size={20} />
      ) : icon === "diff" ? (
        <Diff size={20} />
      ) : (
        <File size={20} />
      )}
      <strong>{title}</strong>
      <p>{description}</p>
    </div>
  );
}
type LineNote = { row: number; line: string; body: string; file: string };
export type ReviewPosition = {
  file?: string | null;
  range?: number;
  wrap?: boolean;
  showFiles?: boolean;
  codeTop?: number;
  codeLeft?: number;
  bodyTop?: number;
  note?: LineNote | null;
};

export function ReviewPane({
  project,
  active,
  position,
  onNote,
  onContent,
}: {
  project: Project;
  active: boolean;
  position: ReviewPosition;
  onNote?: (s: string) => boolean;
  onContent?: (state: WorkspaceContentState, problem?: string) => void;
}) {
  const tx = useExecutionText();
  const t = useI18n();
  const [refresh, tick] = useState(0);
  const [review, rev] = useState<Review | null>(null);
  const [file, pick] = useState<string | null>(position.file ?? null);
  const [patch, setPatch] = useState<Patch | null>(null);
  const [listProblem, failList] = useState("");
  const [patchProblem, failPatch] = useState("");
  const [editorProblem, failEditor] = useState("");
  const [editorPending, setEditorPending] = useState(false);
  const [range, setRange] = useState(position.range ?? 0);
  const [note, noteAt] = useState<LineNote | null>(position.note ?? null);
  const [showFiles, show] = useState(position.showFiles ?? true);
  const [wrap, setWrap] = useState(position.wrap ?? false);
  const body = useRef<HTMLDivElement>(null);
  const code = useRef<HTMLDivElement>(null);
  const noteAnchor = useRef<HTMLButtonElement | null>(null);
  const noteInput = useRef<HTMLTextAreaElement | null>(null);
  const editorSequence = useRef(0);

  useEffect(() => {
    onContent?.(
      listProblem || patchProblem
        ? "failed"
        : !review || (file && !patch)
          ? "loading"
          : "ready",
      listProblem || patchProblem ? "review_failed" : undefined,
    );
  }, [review, file, patch, listProblem, patchProblem, onContent]);
  useEffect(() => {
    let ok = true;
    void window.clew
      .reviewFiles(project.id)
      .then((r) => {
        if (!ok) return;
        rev(r);
        pick((p) => (r.files.some((f) => f.path === p) ? p : null));
      })
      .catch((e) => {
        if (ok) failList(errText(e));
      });
    return () => {
      ok = false;
    };
  }, [project.id, refresh]);

  useEffect(() => {
    let ok = true;
    if (file)
      void window.clew
        .reviewPatch(project.id, file)
        .then((p) => {
          if (ok && p.path === file) setPatch(p);
        })
        .catch((e) => {
          if (ok) failPatch(errText(e));
        });
    return () => {
      ok = false;
    };
  }, [project.id, file, refresh]);

  useEffect(() => {
    Object.assign(position, { file, range, note, showFiles, wrap });
  }, [position, file, range, note, showFiles, wrap]);

  function keepDraft() {
    if (!note?.body.trim()) return false;
    noteInput.current?.focus();
    return true;
  }
  function select(next: string) {
    if (next === file || keepDraft()) return;
    Object.assign(position, { codeTop: 0, codeLeft: 0, bodyTop: 0 });
    noteAt(null);
    pick(next);
    setPatch(null);
    setRange(0);
    failPatch("");
    failEditor("");
    setEditorPending(false);
    editorSequence.current++;
  }
  function refreshNow() {
    if (keepDraft()) return;
    rev(null);
    setPatch(null);
    setRange(0);
    noteAt(null);
    failList("");
    failPatch("");
    failEditor("");
    setEditorPending(false);
    editorSequence.current++;
    tick((x) => x + 1);
  }
  function page(next: number) {
    if (keepDraft()) return;
    setRange(next);
    code.current?.scrollTo({ top: 0, left: 0 });
  }
  function dismissNote() {
    noteAt(null);
    noteAnchor.current?.focus();
  }
  const selected = review?.files.find((f) => f.path === file);
  const displayedPatch = patch?.path === selected?.path ? patch : null;
  useLayoutEffect(() => {
    if (!active || !displayedPatch) return;
    code.current?.scrollTo({
      top: position.codeTop ?? 0,
      left: position.codeLeft ?? 0,
    });
    body.current?.scrollTo({ top: position.bodyTop ?? 0 });
  }, [active, displayedPatch, position]);
  const lines = useMemo(
    () => visibleDiffLines(displayedPatch?.patch || ""),
    [displayedPatch],
  );
  const added = useMemo(
    () => lines.filter((l) => l.kind === "add").length,
    [lines],
  );
  const removed = useMemo(
    () => lines.filter((l) => l.kind === "del").length,
    [lines],
  );
  const path = selected ? pathParts(selected.path) : null;
  const editable =
    !!selected &&
    statusLabel(selected) !== "已删除" &&
    !!displayedPatch &&
    !displayedPatch.binary &&
    !displayedPatch?.patch.startsWith("(untracked symbolic link");

  async function openEditor() {
    if (!selected || !editable || editorPending) return;
    failEditor("");
    setEditorPending(true);
    const visit = ++editorSequence.current;
    try {
      await window.clew.openReviewFile(project.id, selected.path);
    } catch (e) {
      if (visit === editorSequence.current) failEditor(errText(e));
    } finally {
      if (visit === editorSequence.current) setEditorPending(false);
    }
  }

  return (
    <aside
      className="review-panel review-polish @container/review static flex size-full min-h-0 min-w-0 flex-col border-0 bg-workbench-review text-workbench-text shadow-none"
      aria-label={tx("改动审阅")}
    >
      <header className="pane-head review-bar flex h-[31px] shrink-0 items-center justify-between gap-1 border-b border-workbench-rule px-3">
        <h2 className="review-tab m-0 flex items-center gap-2 text-xs font-medium leading-5 text-workbench-muted [&>svg]:text-muted">
          <Diff size={16} />
          {tx("更改")}
        </h2>
        <div
          className="review-actions flex shrink-0 items-center gap-1"
          role="group"
          aria-label={tx("审阅工具")}
        >
          <IconButton
            className="ib size-control-sm text-workbench-icon hover:bg-workbench-hover"
            aria-label={tx("刷新更改")}
            title={tx("刷新更改")}
            onClick={refreshNow}
          >
            <RefreshCw size={16} />
          </IconButton>
        </div>
      </header>
      <div
        className="review-body review-flow flex min-h-0 flex-1 flex-col overflow-auto overscroll-contain p-0"
        ref={body}
        onScroll={(e) => {
          if (active) position.bodyTop = e.currentTarget.scrollTop;
        }}
      >
        <div className="review-scope flex min-h-8 shrink-0 items-center justify-between gap-2 ps-3 pe-2 py-0.5 text-xs leading-[18px] text-muted [@media(max-width:750px)]:min-h-7 [@media(max-width:750px)]:py-0 @max-[285px]/review:gap-1 @max-[285px]/review:px-2">
          <span
            className="review-scope-label flex min-w-0 items-center gap-2 [&>svg]:shrink-0 @max-[285px]/review:gap-1 @max-[285px]/review:[&>svg]:hidden"
            title={tx(
              "整个本地工作树的未提交更改，包括你和 Clew 的改动，不只这一轮。",
            )}
          >
            <GitBranch size={16} />
            <span>{tx("整个本地工作树")}</span>
            <span className="review-scope-kind whitespace-nowrap before:me-1 before:content-['·']">
              {tx("未提交")}
            </span>
          </span>
          {!!review?.files.length && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              className="review-files-toggle gap-1 px-2 text-xs text-primary tabular-nums"
              aria-expanded={showFiles}
              aria-controls="review-file-list"
              onClick={() => show((v) => !v)}
            >
              {tx("文件")}
              <span>
                {review.files.length}
                {review.truncated ? "+" : ""}
              </span>
              {showFiles ? (
                <ChevronDown size={13} />
              ) : (
                <ChevronRight size={13} />
              )}
            </Button>
          )}
        </div>
        {listProblem && (
          <p
            className="review-alert m-0 wrap-anywhere bg-diff-del px-3 py-2 text-xs text-danger"
            role="alert"
          >
            {listProblem}
          </p>
        )}
        {!review && !listProblem && (
          <p
            className="review-helper m-0 px-3 py-2 text-xs text-muted"
            role="status"
          >
            {tx("正在读取更改…")}
          </p>
        )}
        {review?.kind === "not-repo" && (
          <ReviewEmpty
            icon="branch"
            title={tx("当前项目不是 Git 仓库")}
            description={tx("打开已有 Git 工作区，即可查看未提交的更改。")}
          />
        )}
        {review?.kind === "git" && review.files.length === 0 && (
          <ReviewEmpty
            icon="check"
            title={tx("没有未提交的更改")}
            description={tx("你和 Clew 的本地改动都会显示在这里。")}
          />
        )}
        {!!review?.files.length && (
          <div
            className="review-files group/files shrink-0"
            data-selected={Boolean(selected)}
          >
            <div
              className="review-file-list max-h-[min(24vh,168px)] overflow-auto overscroll-contain px-2 pb-1 [scrollbar-gutter:stable] [&[hidden]]:hidden max-[720px]:max-h-[min(65px,10vh)] [@media(max-width:750px)]:group-data-[selected=true]/files:max-h-[min(52px,10vh)]"
              id="review-file-list"
              hidden={!showFiles}
            >
              {review.files.map((f) => {
                const display = pathParts(f.path),
                  label = statusLabel(f);
                return (
                  <Button
                    type="button"
                    data-testid="review-file"
                    aria-pressed={file === f.path}
                    variant="ghost"
                    size="sm"
                    className="review-file-option h-auto min-h-7 w-full justify-start gap-2 rounded-[6px] px-2 py-1 text-start font-normal leading-[18px] aria-pressed:bg-workbench-selected [@media(max-width:750px)]:group-data-[selected=true]/files:min-h-6 [@media(max-width:750px)]:group-data-[selected=true]/files:py-0.5"
                    onClick={() => select(f.path)}
                    key={f.path}
                    title={f.path}
                  >
                    <File size={14} className="shrink-0 text-muted" />
                    <span className="review-file-path flex min-w-0 flex-1 items-baseline gap-2 text-sm [&>bdi]:flex-[0_1_auto] [&>bdi]:truncate [&>small]:min-w-0 [&>small]:flex-[1_1_18px] [&>small]:truncate [&>small]:text-xs [&>small]:text-muted @max-[285px]/review:[&>small]:hidden">
                      <bdi>{display.name}</bdi>
                      {display.parent && (
                        <small dir="auto">{display.parent}</small>
                      )}
                    </span>
                    <small
                      className="review-file-status shrink-0 text-xs leading-[18px] text-muted data-[status=新增]:text-positive data-[status=未跟踪]:text-positive data-[status=已删除]:text-danger data-[status=冲突]:text-warn"
                      data-status={label}
                    >
                      {tx(label)}
                    </small>
                  </Button>
                );
              })}
            </div>
            {showFiles && review.truncated && (
              <p className="review-helper m-0 px-3 py-2 text-xs text-muted">
                {tx("文件太多，清单仅显示一部分。")}
              </p>
            )}
          </div>
        )}
        {review?.files.length && !selected ? (
          <ReviewEmpty
            icon="diff"
            title={tx("选择文件查看差异")}
            description={tx("这里显示完整工作树相对于基线的文本更改。")}
          />
        ) : null}
        {selected && path && (
          <section
            className="review-diff flex min-h-[145px] flex-1 flex-col border-t border-workbench-rule max-[720px]:min-h-[123px]"
            aria-label={tx("当前文件")}
          >
            <header className="review-diff-header shrink-0 border-b border-workbench-rule bg-workbench-review ps-3 pe-2 @min-[460px]/review:flex @min-[460px]/review:items-center @min-[460px]/review:gap-3 @max-[285px]/review:px-2">
              <div className="review-diff-identity flex min-h-[31px] min-w-0 items-center gap-2 @min-[460px]/review:flex-1">
                <div className="review-file-heading flex min-w-0 flex-1 items-baseline gap-[7px] [&>h3]:m-0 [&>h3]:flex-[0_1_auto] [&>h3]:truncate [&>h3]:text-sm [&>h3]:font-semibold [&>h3]:leading-[18px] [&>span]:flex-[1_1_24px] [&>span]:truncate [&>span]:text-xs [&>span]:text-muted @max-[285px]/review:[&>span]:hidden">
                  <h3 title={selected.path}>
                    <bdi>{path.name}</bdi>
                  </h3>
                  {path.parent && <span dir="auto">{path.parent}</span>}
                </div>
                {!!(added || removed) && (
                  <span
                    className="review-summary inline-flex gap-[5px] whitespace-nowrap text-xs tabular-nums"
                    title={
                      displayedPatch?.truncated
                        ? tx("仅统计已加载的差异")
                        : tx("当前文件的新增和删除行数")
                    }
                  >
                    {displayedPatch?.truncated && (
                      <span className="review-count-label text-muted">
                        {tx("预览")}
                      </span>
                    )}
                    {added > 0 && (
                      <span className="addition text-positive">+{added}</span>
                    )}
                    {removed > 0 && (
                      <span className="deletion text-danger">−{removed}</span>
                    )}
                  </span>
                )}
                {editable && (
                  <IconButton
                    className="ib size-control-sm text-workbench-icon hover:bg-workbench-hover"
                    aria-label={tx("在编辑器打开")}
                    title={tx("在编辑器打开")}
                    data-testid="review-open-editor"
                    disabled={editorPending}
                    onClick={() => void openEditor()}
                  >
                    <ArrowUpRight size={16} />
                  </IconButton>
                )}
              </div>
              <div className="review-diff-meta flex min-h-7 flex-wrap items-center gap-x-2 text-xs leading-[18px] text-muted @min-[460px]/review:shrink-0">
                <span>
                  {selected.status === "??"
                    ? tx("未跟踪")
                    : [
                        selected.staged && tx("已暂存"),
                        selected.unstaged && tx("未暂存"),
                      ]
                        .filter(Boolean)
                        .join(" · ")}
                </span>
                {displayedPatch?.truncated && (
                  <span
                    className="review-limit text-warn"
                    title={tx("部分内容未加载。")}
                  >
                    {tx("预览已截断")}
                  </span>
                )}
                {lines.length > 0 && !displayedPatch?.binary && (
                  <Button
                    type="button"
                    aria-pressed={wrap}
                    variant="ghost"
                    size="sm"
                    className="review-wrap ms-auto px-2 text-xs font-normal text-muted aria-pressed:bg-active aria-pressed:text-primary"
                    onClick={() => setWrap((v) => !v)}
                  >
                    {tx("长行换行")}
                  </Button>
                )}
              </div>
            </header>
            {patchProblem && (
              <p
                className="review-alert m-0 wrap-anywhere bg-diff-del px-3 py-2 text-xs text-danger"
                role="alert"
              >
                {patchProblem}
              </p>
            )}
            {editorProblem && (
              <p
                className="review-alert m-0 wrap-anywhere bg-diff-del px-3 py-2 text-xs text-danger"
                role="alert"
              >
                {editorProblem}
              </p>
            )}
            {!displayedPatch && !patchProblem && (
              <p
                className="review-helper m-0 px-3 py-2 text-xs text-muted"
                role="status"
              >
                {tx("正在读取差异…")}
              </p>
            )}
            {displayedPatch?.binary && (
              <ReviewEmpty
                icon="file"
                title={tx("二进制文件")}
                description={tx("此文件没有可显示的文本差异。")}
              />
            )}
            {displayedPatch && !displayedPatch.binary && lines.length === 0 && (
              <p className="review-helper m-0 px-3 py-2 text-xs text-muted">
                {tx("没有可显示的文本差异。")}
              </p>
            )}
            {displayedPatch && !displayedPatch.binary && lines.length > 0 && (
              <>
                <div
                  ref={code}
                  className="review-code group/code min-h-16 flex-1 overflow-auto overscroll-contain bg-canvas [tab-size:4]"
                  data-wrap={wrap}
                  tabIndex={0}
                  aria-label={tx("文件差异")}
                  onScroll={(e) => {
                    if (active) {
                      position.codeTop = e.currentTarget.scrollTop;
                      position.codeLeft = e.currentTarget.scrollLeft;
                    }
                  }}
                >
                  {lines.slice(range, range + PAGE_SIZE).map((l) => {
                    const line = l.now || l.old,
                      active = note?.row === l.i && note.file === selected.path;
                    return (
                      <Fragment key={l.i}>
                        <div
                          className={
                            "code-line review-line group/line grid w-max min-w-full grid-cols-[3em_3em_18px_minmax(max-content,1fr)] items-baseline font-mono text-xs leading-[1.6] group-data-[wrap=true]/code:w-full group-data-[wrap=true]/code:grid-cols-[3em_3em_18px_minmax(0,1fr)] " +
                            l.kind +
                            (l.kind === "add"
                              ? " bg-diff-add"
                              : l.kind === "del"
                                ? " bg-diff-del"
                                : l.kind === "meta"
                                  ? " text-muted"
                                  : l.kind === "chunk"
                                    ? " bg-active text-accent"
                                    : "")
                          }
                        >
                          <span
                            className="review-line-col select-none pe-1 text-end text-xs text-muted tabular-nums"
                            aria-hidden="true"
                          >
                            {l.old}
                          </span>
                          <span
                            className="review-line-col select-none pe-1 text-end text-xs text-muted tabular-nums"
                            aria-hidden="true"
                          >
                            {l.now}
                          </span>
                          {line && onNote ? (
                            <IconButton
                              variant="ghost"
                              type="button"
                              className="review-line-action h-4 w-[17px] translate-y-px select-none rounded text-accent opacity-0 group-hover/line:bg-canvas group-hover/line:opacity-100 focus-visible:bg-canvas focus-visible:opacity-100 aria-expanded:bg-canvas aria-expanded:opacity-100 [@media(hover:none)]:opacity-100"
                              aria-expanded={active}
                              aria-label={t(
                                `给第 ${line} 行写反馈${l.now ? "（新）" : "（旧）"}`,
                                `Comment on ${l.now ? "new" : "old"} line ${line}`,
                                `為第 ${line} 行寫回饋${l.now ? "（新）" : "（舊）"}`,
                              )}
                              title={t(
                                `针对这一行写反馈（${l.now ? "新 " : "旧 "}${line}）`,
                                `Comment on ${l.now ? "new" : "old"} line ${line}`,
                                `針對這一行寫回饋（${l.now ? "新 " : "舊 "}${line}）`,
                              )}
                              onClick={(e) => {
                                if (active) {
                                  dismissNote();
                                  return;
                                }
                                if (keepDraft()) return;
                                noteAnchor.current = e.currentTarget;
                                noteAt({
                                  row: l.i,
                                  line: (l.now ? "新 " : "旧 ") + line,
                                  body: "",
                                  file: selected.path,
                                });
                              }}
                            >
                              <Plus size={12} />
                            </IconButton>
                          ) : (
                            <span />
                          )}
                          <code
                            dir="ltr"
                            className="whitespace-pre pe-2.5 group-data-[wrap=true]/code:whitespace-pre-wrap group-data-[wrap=true]/code:wrap-anywhere"
                          >
                            {l.text.slice(0, 4096)}
                            {l.text.length > 4096 ? " …" : ""}
                          </code>
                        </div>
                        {active && note && onNote && (
                          <form
                            className="review-note m-0 border-y border-subtle bg-raised py-2 ps-[26px] pe-3 pb-[9px] text-xs [&>label]:block [&>label]:font-medium"
                            onSubmit={(e) => {
                              e.preventDefault();
                              if (!note.body.trim()) return;
                              if (
                                onNote(
                                  selected.path +
                                    "（" +
                                    note.line +
                                    " 行）：" +
                                    note.body.trim(),
                                )
                              )
                                noteAt(null);
                            }}
                          >
                            <label htmlFor="review-note-input">
                              {t(
                                `对 ${note.line} 行的反馈`,
                                `Feedback on ${note.line.startsWith("新 ") ? "new" : "old"} line ${note.line.slice(2)}`,
                                `對 ${note.line.replace("旧 ", "舊 ")} 行的回饋`,
                              )}
                            </label>
                            <Textarea
                              className="my-[5px] block min-h-[55px] resize-y rounded-[6px] px-[7px] py-[5px] text-xs"
                              id="review-note-input"
                              ref={noteInput}
                              aria-label={t(
                                `对 ${note.line} 行的反馈`,
                                `Feedback on ${note.line.startsWith("新 ") ? "new" : "old"} line ${note.line.slice(2)}`,
                                `對 ${note.line.replace("旧 ", "舊 ")} 行的回饋`,
                              )}
                              maxLength={8000}
                              autoFocus
                              value={note.body}
                              placeholder={tx("告诉 Clew 这行有什么问题")}
                              onChange={(e) =>
                                noteAt({ ...note, body: e.target.value })
                              }
                              onKeyDown={(e) => {
                                if (
                                  e.key === "Escape" &&
                                  !e.nativeEvent.isComposing
                                ) {
                                  e.preventDefault();
                                  e.stopPropagation();
                                  dismissNote();
                                }
                              }}
                            />
                            <div className="review-note-actions flex flex-wrap justify-end gap-1.5">
                              <Button
                                type="button"
                                size="sm"
                                variant="ghost"
                                onClick={dismissNote}
                              >
                                {tx("取消")}
                              </Button>
                              <Button
                                type="submit"
                                size="sm"
                                variant="primary"
                                className="primary"
                                disabled={!note.body.trim()}
                              >
                                {tx("加入对话草稿")}
                              </Button>
                            </div>
                          </form>
                        )}
                      </Fragment>
                    );
                  })}
                </div>
                {lines.length > PAGE_SIZE && (
                  <div
                    className="pager review-pager flex min-h-[30px] shrink-0 items-center justify-between border-t border-subtle bg-raised px-[9px] py-[3px] [&>small]:text-muted"
                    aria-label={tx("差异分页")}
                  >
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      disabled={range === 0}
                      onClick={() => page(range - PAGE_SIZE)}
                    >
                      {tx("上页")}
                    </Button>
                    <small>
                      {range + 1}–{Math.min(lines.length, range + PAGE_SIZE)} /{" "}
                      {lines.length}
                    </small>
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      disabled={range + PAGE_SIZE >= lines.length}
                      onClick={() => page(range + PAGE_SIZE)}
                    >
                      {tx("下页")}
                    </Button>
                  </div>
                )}
              </>
            )}
          </section>
        )}
      </div>
    </aside>
  );
}
