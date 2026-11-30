import React, { useEffect, useState } from "react";
import type { Patch, Project, Review } from "../shared";
import { Icon, IB } from "./parts";
export const errText = (e: unknown) =>
  String(e instanceof Error ? e.message : e).replace(
    /^Error invoking remote method '[^']+': (?:Error: )?/,
    "",
  );
export function diffLines(patch: string) {
  let old = 0,
    now = 0;
  return patch.split("\n").map((text, i) => {
    const h = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(text);
    if (h) {
      old = Number(h[1]);
      now = Number(h[2]);
      return { i, text, kind: "chunk", old: "", now: "" };
    }
    if (
      (!old && !now) ||
      /^(?:diff --git|index |--- |\+\+\+ |\\ No newline|new file mode|deleted file mode)/.test(
        text,
      )
    )
      return { i, text, kind: "meta", old: "", now: "" };
    if (text.startsWith("+"))
      return { i, text, kind: "add", old: "", now: String(now++) };
    if (text.startsWith("-"))
      return { i, text, kind: "del", old: String(old++), now: "" };
    if (text.startsWith(" "))
      return {
        i,
        text,
        kind: "context",
        old: String(old++),
        now: String(now++),
      };
    return { i, text, kind: "meta", old: "", now: "" };
  });
}
export function ReviewPane({
  project,
  close,
  onNote,
}: {
  project: Project;
  close: () => void;
  onNote: (s: string) => void;
}) {
  const [refresh, tick] = useState(0),
    [review, rev] = useState<Review | null>(null),
    [file, pick] = useState<string | null>(null),
    [patch, setPatch] = useState<Patch | null>(null),
    [problem, fail] = useState(""),
    [range, setRange] = useState(0),
    [note, noteAt] = useState<{ line: string; body: string } | null>(null);
  useEffect(() => {
    let ok = true;
    rev(null);
    fail("");
    void window.cba
      .reviewFiles(project.id)
      .then((r) => {
        if (ok) {
          rev(r);
          pick((p) => (r.files.some((f) => f.path === p) ? p : null));
        }
      })
      .catch((e) => {
        if (ok) fail(errText(e));
      });
    return () => {
      ok = false;
    };
  }, [project.id, refresh]);
  useEffect(() => {
    let ok = true;
    setPatch(null);
    setRange(0);
    noteAt(null);
    if (file)
      void window.cba
        .reviewPatch(project.id, file)
        .then((p) => {
          if (ok) setPatch(p);
        })
        .catch((e) => {
          if (ok) fail(errText(e));
        });
    return () => {
      ok = false;
    };
  }, [project.id, file, refresh]);
  const lines = React.useMemo(() => diffLines(patch?.patch || ""), [patch]);
  const selected = review?.files.find((f) => f.path === file);
  return (
    <aside className="review-panel" aria-label="改动审阅">
      <header className="pane-head">
        <h2>
          <Icon n="diff" />
          更改
        </h2>
        <span className="grow" />
        <IB n="refresh" label="刷新更改" onClick={() => tick((x) => x + 1)} />
        <IB n="close" label="关闭审阅" onClick={close} />
      </header>
      <div className="review-body">
        <div className="section-caption">
          本地工作树
          {review?.kind === "git" && (
            <span>
              {review.files.length}
              {review.truncated ? "+" : ""} 个文件
            </span>
          )}
        </div>
        {problem && (
          <p className="inline-error" role="alert">
            {problem}
          </p>
        )}
        {!review && !problem && <p className="muted">正在读取更改…</p>}
        {review?.kind === "not-repo" && (
          <div className="pane-empty">
            <Icon n="branch" size={25} />
            <b>当前项目不是 Git 仓库</b>
            <p>可在已有 Git 项目中审阅更改。</p>
          </div>
        )}
        {review?.kind === "git" && review.files.length === 0 && (
          <div className="pane-empty">
            <Icon n="check" size={25} />
            <b>工作树干净</b>
            <p>有未提交的更改时，文件会出现在这里。</p>
          </div>
        )}
        {!!review?.files.length && (
          <>
            <p className="minor">包括你和 Agent 的未提交更改。</p>
            <div className="file-list">
              {review.files.map((f) => (
                <button
                  data-testid="review-file"
                  className={"file-row" + (file === f.path ? " selected" : "")}
                  onClick={() => {
                    pick(f.path);
                    fail("");
                  }}
                  key={f.path}
                  title={f.path}
                >
                  <Icon n="file" size={15} />
                  <span dir="auto">{f.path}</span>
                  <small
                    className={f.status.includes("D") ? "deletion" : "addition"}
                  >
                    {f.status.trim() || "M"}
                  </small>
                </button>
              ))}
            </div>
            {review.truncated && (
              <p className="minor">文件太多，清单仅显示前一部分。</p>
            )}
          </>
        )}
        {file && (
          <section className="patch">
            <div className="patch-title">
              <h3 title={file}>{file}</h3>
              <IB
                n="arrow"
                label="在编辑器打开"
                test="review-open-editor"
                onClick={() =>
                  void window.cba
                    .openReviewFile(project.id, file)
                    .catch((e) => fail(errText(e)))
                }
              />
            </div>
            {selected && (
              <p className="minor">
                {[
                  selected.staged ? "已暂存" : "",
                  selected.unstaged ? "未暂存" : "",
                ]
                  .filter(Boolean)
                  .join(" · ")}
              </p>
            )}
            {!patch && !problem && <p className="minor">正在读取差异…</p>}
            {patch?.binary && <p>二进制文件，无文本预览。</p>}
            {patch && !patch.binary && (
              <>
                {patch.patch ? (
                  <>
                    <div
                      className="patch-code"
                      tabIndex={0}
                      aria-label="文件差异"
                    >
                      {lines.slice(range, range + 150).map((l) => (
                        <div key={l.i} className={"code-line " + l.kind}>
                          {l.now || l.old ? (
                            <button
                              className="line-number"
                              title="针对这一行写反馈"
                              aria-label={
                                "给第 " + (l.now || l.old) + " 行写反馈"
                              }
                              onClick={() =>
                                noteAt({
                                  line:
                                    (l.now ? "新" : "旧") +
                                    " " +
                                    (l.now || l.old),
                                  body: "",
                                })
                              }
                            >
                              {l.now || l.old}
                            </button>
                          ) : (
                            <span className="line-number" />
                          )}
                          <code>
                            {l.text.slice(0, 4096)}
                            {l.text.length > 4096 ? " …" : ""}
                          </code>
                        </div>
                      ))}
                    </div>
                    {lines.length > 150 && (
                      <div className="pager">
                        <button
                          disabled={range === 0}
                          onClick={() => setRange((v) => Math.max(0, v - 150))}
                        >
                          上页
                        </button>
                        <small>
                          {range + 1}–{Math.min(lines.length, range + 150)} /{" "}
                          {lines.length}
                        </small>
                        <button
                          disabled={range + 150 >= lines.length}
                          onClick={() => setRange((v) => v + 150)}
                        >
                          下页
                        </button>
                      </div>
                    )}
                  </>
                ) : (
                  <p className="minor">没有可显示的文本差异。</p>
                )}
              </>
            )}
            {patch?.truncated && (
              <p className="minor">预览已截断，请在编辑器中查看完整文件。</p>
            )}
            {note && (
              <form
                className="line-note"
                onSubmit={(e) => {
                  e.preventDefault();
                  if (!note.body.trim()) return;
                  onNote(
                    file + "（" + note.line + " 行）：" + note.body.trim(),
                  );
                  noteAt(null);
                }}
              >
                <label>
                  对 {note.line} 行的反馈
                  <textarea
                    autoFocus
                    value={note.body}
                    onChange={(e) => noteAt({ ...note, body: e.target.value })}
                  />
                </label>
                <button className="primary" disabled={!note.body.trim()}>
                  加入对话草稿
                </button>
                <button
                  type="button"
                  className="plain"
                  onClick={() => noteAt(null)}
                >
                  取消
                </button>
              </form>
            )}
          </section>
        )}
      </div>
    </aside>
  );
}
