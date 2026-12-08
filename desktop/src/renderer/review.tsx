import {
  Fragment,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { Patch, Project, Review, WorkspaceContentState } from "../shared";
import { Icon, IB } from "./parts";
import "./review-polish.css";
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
    <div className="review-empty">
      <Icon n={icon} size={20} />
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
    <aside className="review-panel review-polish" aria-label={tx("改动审阅")}>
      <header className="pane-head review-bar">
        <h2 className="review-tab">
          <Icon n="diff" size={16} />
          {tx("更改")}
        </h2>
        <div
          className="review-actions"
          role="group"
          aria-label={tx("审阅工具")}
        >
          <IB n="refresh" label={tx("刷新更改")} onClick={refreshNow} />
        </div>
      </header>
      <div
        className="review-body review-flow"
        ref={body}
        onScroll={(e) => {
          if (active) position.bodyTop = e.currentTarget.scrollTop;
        }}
      >
        <div className="review-scope">
          <span
            className="review-scope-label"
            title={tx(
              "整个本地工作树的未提交更改，包括你和 Clew 的改动，不只这一轮。",
            )}
          >
            <Icon n="branch" size={16} />
            <span>{tx("整个本地工作树")}</span>
            <span className="review-scope-kind">{tx("未提交")}</span>
          </span>
          {!!review?.files.length && (
            <button
              type="button"
              className="review-files-toggle"
              aria-expanded={showFiles}
              aria-controls="review-file-list"
              onClick={() => show((v) => !v)}
            >
              {tx("文件")}
              <span>
                {review.files.length}
                {review.truncated ? "+" : ""}
              </span>
              <Icon n={showFiles ? "down" : "right"} size={13} />
            </button>
          )}
        </div>
        {listProblem && (
          <p className="review-alert" role="alert">
            {listProblem}
          </p>
        )}
        {!review && !listProblem && (
          <p className="review-helper" role="status">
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
          <div className="review-files" data-selected={Boolean(selected)}>
            <div
              className="review-file-list"
              id="review-file-list"
              hidden={!showFiles}
            >
              {review.files.map((f) => {
                const display = pathParts(f.path),
                  label = statusLabel(f);
                return (
                  <button
                    type="button"
                    data-testid="review-file"
                    aria-pressed={file === f.path}
                    className="review-file-option"
                    onClick={() => select(f.path)}
                    key={f.path}
                    title={f.path}
                  >
                    <Icon n="file" size={14} />
                    <span className="review-file-path">
                      <bdi>{display.name}</bdi>
                      {display.parent && (
                        <small dir="auto">{display.parent}</small>
                      )}
                    </span>
                    <small className="review-file-status" data-status={label}>
                      {tx(label)}
                    </small>
                  </button>
                );
              })}
            </div>
            {showFiles && review.truncated && (
              <p className="review-helper">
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
          <section className="review-diff" aria-label={tx("当前文件")}>
            <header className="review-diff-header">
              <div className="review-diff-identity">
                <div className="review-file-heading">
                  <h3 title={selected.path}>
                    <bdi>{path.name}</bdi>
                  </h3>
                  {path.parent && <span dir="auto">{path.parent}</span>}
                </div>
                {!!(added || removed) && (
                  <span
                    className="review-summary"
                    title={
                      displayedPatch?.truncated
                        ? tx("仅统计已加载的差异")
                        : tx("当前文件的新增和删除行数")
                    }
                  >
                    {displayedPatch?.truncated && (
                      <span className="review-count-label">{tx("预览")}</span>
                    )}
                    {added > 0 && <span className="addition">+{added}</span>}
                    {removed > 0 && (
                      <span className="deletion">−{removed}</span>
                    )}
                  </span>
                )}
                {editable && (
                  <IB
                    n="arrow"
                    label={tx("在编辑器打开")}
                    test="review-open-editor"
                    disabled={editorPending}
                    onClick={() => void openEditor()}
                  />
                )}
              </div>
              <div className="review-diff-meta">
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
                  <span className="review-limit" title={tx("部分内容未加载。")}>
                    {tx("预览已截断")}
                  </span>
                )}
                {lines.length > 0 && !displayedPatch?.binary && (
                  <button
                    type="button"
                    aria-pressed={wrap}
                    className="review-wrap"
                    onClick={() => setWrap((v) => !v)}
                  >
                    {tx("长行换行")}
                  </button>
                )}
              </div>
            </header>
            {patchProblem && (
              <p className="review-alert" role="alert">
                {patchProblem}
              </p>
            )}
            {editorProblem && (
              <p className="review-alert" role="alert">
                {editorProblem}
              </p>
            )}
            {!displayedPatch && !patchProblem && (
              <p className="review-helper" role="status">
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
              <p className="review-helper">{tx("没有可显示的文本差异。")}</p>
            )}
            {displayedPatch && !displayedPatch.binary && lines.length > 0 && (
              <>
                <div
                  ref={code}
                  className="review-code"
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
                        <div className={"code-line review-line " + l.kind}>
                          <span className="review-line-col" aria-hidden="true">
                            {l.old}
                          </span>
                          <span className="review-line-col" aria-hidden="true">
                            {l.now}
                          </span>
                          {line && onNote ? (
                            <button
                              type="button"
                              className="review-line-action"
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
                              +
                            </button>
                          ) : (
                            <span />
                          )}
                          <code dir="ltr">
                            {l.text.slice(0, 4096)}
                            {l.text.length > 4096 ? " …" : ""}
                          </code>
                        </div>
                        {active && note && onNote && (
                          <form
                            className="review-note"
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
                            <textarea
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
                                  e.stopPropagation();
                                  dismissNote();
                                }
                              }}
                            />
                            <div className="review-note-actions">
                              <button type="button" onClick={dismissNote}>
                                {tx("取消")}
                              </button>
                              <button
                                className="primary"
                                disabled={!note.body.trim()}
                              >
                                {tx("加入对话草稿")}
                              </button>
                            </div>
                          </form>
                        )}
                      </Fragment>
                    );
                  })}
                </div>
                {lines.length > PAGE_SIZE && (
                  <div
                    className="pager review-pager"
                    aria-label={tx("差异分页")}
                  >
                    <button
                      type="button"
                      disabled={range === 0}
                      onClick={() => page(range - PAGE_SIZE)}
                    >
                      {tx("上页")}
                    </button>
                    <small>
                      {range + 1}–{Math.min(lines.length, range + PAGE_SIZE)} /{" "}
                      {lines.length}
                    </small>
                    <button
                      type="button"
                      disabled={range + PAGE_SIZE >= lines.length}
                      onClick={() => page(range + PAGE_SIZE)}
                    >
                      {tx("下页")}
                    </button>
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
