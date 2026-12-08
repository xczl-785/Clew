import {
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type Ref,
} from "react";
import type {
  Project,
  WorkspaceFileList,
  WorkspaceFilePreview,
  WorkspaceFileSnapshot,
  WorkspaceContentState,
  WorkspaceLineStatus,
} from "../shared";
import { useI18n, translate } from "./i18n";
import { IB, Icon } from "./parts";
import { Rich, CopyText } from "./rich";
import "./workspace-files.css";

export const fileName = (path: string) => path.split("/").at(-1) ?? path;
export const parentFolder = (path: string) =>
  path.slice(0, Math.max(0, path.lastIndexOf("/")));

const limitedMessage = () =>
  translate(
    "只显示部分结果。可缩小范围，或直接浏览目录。",
    "Partial results. Refine the search or browse the folders.",
    "只顯示部分結果。可縮小範圍，或直接瀏覽資料夾。",
  );
const problem = (error: unknown) => {
  const m = (error as Error)?.message ?? "";
  if (m.includes("workspace_files_missing"))
    return translate(
      "文件或文件夹已不存在。",
      "This file or folder no longer exists.",
      "檔案或資料夾已不存在。",
    );
  if (m.includes("workspace_files_blocked"))
    return translate(
      "此路径不在可读取范围内。",
      "This path is outside the readable workspace.",
      "此路徑不在可讀取範圍內。",
    );
  return translate(
    "无法读取。请检查权限后重试。",
    "Cannot read this item. Check permissions and retry.",
    "無法讀取。請檢查權限後重試。",
  );
};

export function useWorkspaceFileSearch(project: string, input: string) {
  const query = input.trim();
  const [state, set] = useState<{
    project: string;
    query: string;
    list?: WorkspaceFileList;
    error?: unknown;
  }>();
  useEffect(() => {
    if (!project || !query) return;
    let valid = true;
    const timer = setTimeout(() => {
      void window.clew.workspaceFilesSearch(project, query).then(
        (list) => valid && set({ project, query, list }),
        (error: unknown) => valid && set({ project, query, error }),
      );
    }, 130);
    return () => {
      valid = false;
      clearTimeout(timer);
    };
  }, [project, query]);
  return query && state?.query === query && state.project === project
    ? state
    : null;
}

export function FileResult({
  path,
  open,
  picked,
  line,
}: {
  path: string;
  open: (path: string) => void;
  picked?: boolean;
  line?: number;
}) {
  return (
    <button
      type="button"
      className="file-result"
      data-file-result={path}
      data-picked={picked || undefined}
      title={line === undefined ? path : `${path}:${line}`}
      onClick={() => open(path)}
    >
      <Icon n="file" size={16} />
      <span>
        <bdi>{fileName(path)}</bdi>
        <small>
          <bdi>{path}</bdi>
          {line !== undefined && <span>:{line}</span>}
        </small>
      </span>
    </button>
  );
}
type TreeProps = {
  project: Project;
  expanded: string[];
  toggleFolder: (path: string) => void;
  openFile: (path: string) => void;
  selected?: string;
  focusSearch?: number;
};

export function WorkspaceTree({
  project,
  expanded,
  toggleFolder,
  openFile,
  selected,
  focusSearch,
}: TreeProps) {
  const t = useI18n();
  const [filter, update] = useState("");
  const [choice, choose] = useState(0);
  const [epoch, refresh] = useState(0);
  const field = useRef<HTMLInputElement>(null);
  const selectedEntry = useRef<HTMLButtonElement>(null);
  const search = useWorkspaceFileSearch(project.id, filter);
  const results = search?.list?.items ?? [];
  useLayoutEffect(() => {
    if (focusSearch) field.current?.focus({ preventScroll: true });
  }, [focusSearch]);
  useEffect(() => {
    selectedEntry.current?.scrollIntoView({ block: "nearest" });
  }, [selected]);
  const keyboard = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (e.key === "Escape" && filter) {
      e.preventDefault();
      e.stopPropagation();
      update("");
    } else if (
      results.length &&
      (e.key === "ArrowDown" || e.key === "ArrowUp")
    ) {
      e.preventDefault();
      choose(
        (n) =>
          (Math.min(n, results.length - 1) +
            (e.key === "ArrowDown" ? 1 : results.length - 1)) %
          results.length,
      );
    } else if (e.key === "Enter" && results.length) {
      e.preventDefault();
      openFile(results[Math.min(choice, results.length - 1)].path);
    }
  };
  const label = t("筛选文件", "Find files", "篩選檔案");
  return (
    <section
      className="workspace-tree"
      data-testid="workspace-tree"
      aria-label={t("文件目录", "File tree", "檔案目錄")}
    >
      <header className="workspace-tree-heading">
        <Icon n="folder-open" size={16} />
        <bdi title={project.name}>{project.name}</bdi>
        <IB
          n="refresh"
          label={t("刷新目录", "Refresh folders", "重新整理資料夾")}
          onClick={() => refresh((e) => e + 1)}
        />
      </header>
      <label className="workspace-tree-filter">
        <Icon n="search" size={14} />
        <input
          ref={field}
          type="search"
          placeholder={label}
          aria-label={label}
          value={filter}
          maxLength={256}
          autoComplete="off"
          spellCheck={false}
          onKeyDown={keyboard}
          onChange={(e) => {
            update(e.target.value);
            choose(0);
          }}
        />
      </label>
      <div className="workspace-tree-scroll">
        {filter.trim() ? (
          <>
            {results.map((item, i) => (
              <FileResult
                key={item.path}
                path={item.path}
                open={openFile}
                picked={i === Math.min(choice, results.length - 1)}
              />
            ))}
            {search?.error ? (
              <p role="status">{problem(search.error)}</p>
            ) : !search ? (
              <p role="status">
                {t("正在查找文件…", "Finding files…", "正在尋找檔案…")}
              </p>
            ) : (
              !results.length && (
                <p role="status">
                  {t("没有匹配的文件", "No matching files", "沒有符合的檔案")}
                </p>
              )
            )}
            {search?.list?.limited && <p role="status">{limitedMessage()}</p>}
          </>
        ) : (
          <Directory
            key={epoch}
            {...{
              project,
              expanded,
              toggleFolder,
              openFile,
              selected,
              selectedEntry,
            }}
            dir=""
          />
        )}
      </div>
    </section>
  );
}

function Directory({
  dir,
  project,
  expanded,
  toggleFolder,
  openFile,
  selected,
  selectedEntry,
}: TreeProps & {
  dir: string;
  selectedEntry: React.RefObject<HTMLButtonElement | null>;
}) {
  const t = useI18n();
  const [list, load] = useState<WorkspaceFileList>();
  const [issue, setIssue] = useState<unknown>();
  const [retry, refresh] = useState(0);
  useEffect(() => {
    let valid = true;
    void window.clew.workspaceFilesList(project.id, dir).then(
      (entries) => valid && load(entries),
      (error: unknown) => valid && setIssue(error),
    );
    return () => {
      valid = false;
    };
  }, [project.id, dir, retry]);
  if (issue)
    return (
      <div className="workspace-files-status" role="status">
        <span>{problem(issue)}</span>
        <button
          type="button"
          className="link"
          onClick={() => {
            setIssue(undefined);
            refresh((n) => n + 1);
          }}
        >
          {t("重试", "Retry", "重試")}
        </button>
      </div>
    );
  if (!list)
    return (
      <p className="workspace-files-status" role="status">
        {t("正在读取目录…", "Loading folder…", "正在讀取資料夾…")}
      </p>
    );
  return (
    <>
      {!!list.items.length ? (
        <ul
          className="workspace-directory"
          aria-label={dir ? fileName(dir) : project.name}
          role="list"
        >
          {list.items.map((row) => {
            const open = expanded.includes(row.path);
            const folder = row.kind === "directory";
            return (
              <li key={row.path}>
                <button
                  type="button"
                  data-tree-path={row.path}
                  ref={selected === row.path ? selectedEntry : undefined}
                  aria-current={selected === row.path ? "true" : undefined}
                  aria-expanded={folder ? open : undefined}
                  title={row.path}
                  onClick={() =>
                    folder ? toggleFolder(row.path) : openFile(row.path)
                  }
                >
                  <span className="file-tree-disclosure">
                    {folder && <Icon n={open ? "down" : "right"} size={13} />}
                  </span>
                  <Icon
                    n={folder ? (open ? "folder-open" : "folder") : "file"}
                    size={16}
                  />
                  <bdi>{fileName(row.path)}</bdi>
                </button>
                {folder && open && (
                  <Directory
                    dir={row.path}
                    {...{
                      project,
                      expanded,
                      toggleFolder,
                      openFile,
                      selected,
                      selectedEntry,
                    }}
                  />
                )}
              </li>
            );
          })}
        </ul>
      ) : (
        !list.limited && (
          <p className="workspace-files-status" role="status">
            {t("此文件夹为空", "This folder is empty", "此資料夾是空的")}
          </p>
        )
      )}
      {list.limited && (
        <p className="workspace-files-status" role="status">
          {t(
            "此目录只显示部分条目，可用文件名查找。",
            "This folder shows only some entries. Find a file by name.",
            "此資料夾只顯示部分項目，可用檔名尋找。",
          )}
        </p>
      )}
    </>
  );
}

/** Relative Markdown links may open a file, never a network URL. The host
 * rechecks the resulting path just like a folder or search click. */
export function workspaceMarkdownTarget(
  from: string,
  href: string | undefined,
) {
  if (!href || /^[\s/#?\\]|^[a-z][\w+.-]*:/i.test(href)) return undefined;
  const components = from.split("/").slice(0, -1);
  const urlPath = href.split(/[?#]/, 1)[0];
  try {
    for (const raw of urlPath.split("/")) {
      const part = decodeURIComponent(raw);
      if (/[/:\\\p{Cc}]/u.test(part)) return undefined;
      if (part === "..") {
        if (!components.length) return undefined;
        components.pop();
      } else if (part && part !== ".") components.push(part);
    }
  } catch {
    return undefined;
  }
  return components.join("/") || undefined;
}

export type SourcePreview = Extract<WorkspaceFilePreview, { text: string }>;
export type FileLineJump = {
  line: number;
  request: number;
  preparedPreview?: () => SourcePreview | undefined;
};

export function lineRange(text: string, line: number) {
  let start = 0;
  let current = 1;
  for (const eol of text.matchAll(/\r\n|[\r\n]/g)) {
    if (current === line) return { start, end: eol.index };
    start = eol.index + eol[0].length;
    current++;
  }
  if (current === line) return { start, end: text.length };
}

function sourceLineScroll(viewport: HTMLDivElement, marker: HTMLSpanElement) {
  const line = marker.getBoundingClientRect();
  const frame = viewport.getBoundingClientRect();
  viewport.scrollTop +=
    line.top - frame.top - Math.max(0, (frame.height - line.height) / 2);
}

export function sourceJumpVisible(request: number) {
  const marker = document.querySelector(
    `[data-testid="right-workspace"][open] [data-source-line-request="${request}"]`,
  );
  const viewport = marker?.closest(".workspace-file-scroll");
  if (!marker || !viewport) return false;
  const line = marker.getBoundingClientRect();
  const frame = viewport.getBoundingClientRect();
  return line.height > 0 && line.top < frame.bottom && line.bottom > frame.top;
}

export function readSourceLineStatus(
  request: number,
): WorkspaceLineStatus | "loading" {
  const view = document.querySelector(
    `[data-testid="right-workspace"][open] [data-workspace-source-request="${request}"]`,
  );
  switch (view?.getAttribute("data-workspace-source-state")) {
    case "line_unavailable":
      return "line_unavailable";
    case "ready":
      return sourceJumpVisible(request) ? "presented" : "not_presented";
    default:
      return "loading";
  }
}

function WorkspaceSourceText({
  text,
  line,
  range,
  marker,
  request,
}: {
  text: string;
  line?: number;
  range?: ReturnType<typeof lineRange>;
  marker: Ref<HTMLSpanElement>;
  request?: number;
}) {
  return (
    <pre
      className="workspace-file-source-text"
      data-testid="workspace-file-source"
    >
      {line && range ? (
        <>
          {text.slice(0, range.start)}
          <span
            ref={marker}
            data-source-line={line}
            data-source-line-request={request}
          >
            {text.slice(range.start, range.end)}
          </span>
          {text.slice(range.end)}
        </>
      ) : (
        text
      )}
    </pre>
  );
}

export function WorkspaceExternalFileView({
  snapshot,
  jump,
  active,
  onContent,
}: {
  snapshot: WorkspaceFileSnapshot;
  jump?: FileLineJump;
  active: boolean;
  onContent: (state: WorkspaceContentState, problem?: string) => void;
}) {
  const t = useI18n();
  const { name, preview } = snapshot;
  const viewport = useRef<HTMLDivElement>(null);
  const marker = useRef<HTMLSpanElement>(null);
  const handled = useRef<number | undefined>(undefined);
  const [imageState, setImageState] =
    useState<WorkspaceContentState>("loading");
  const text = "text" in preview ? preview.text : undefined;
  const range = useMemo(
    () => (jump && text !== undefined ? lineRange(text, jump.line) : undefined),
    [jump, text],
  );
  useLayoutEffect(() => {
    if (
      !active ||
      !jump ||
      jump.request === handled.current ||
      !viewport.current ||
      !marker.current
    )
      return;
    handled.current = jump.request;
    sourceLineScroll(viewport.current, marker.current);
  }, [active, jump]);
  useEffect(() => {
    if (preview.kind === "image")
      onContent(
        imageState,
        imageState === "failed" ? "image_failed" : undefined,
      );
  }, [imageState, onContent, preview.kind]);
  return (
    <div
      className="workspace-file-view"
      data-testid="workspace-external-file-view"
    >
      <header className="workspace-file-toolbar">
        <span className="workspace-file-identity">
          <bdi>{name}</bdi>
        </span>
        <small>
          {t(
            "外部文件 · 只读快照",
            "External file · Read-only snapshot",
            "外部檔案 · 唯讀快照",
          )}
        </small>
      </header>
      <div ref={viewport} className="workspace-file-scroll">
        {text !== undefined ? (
          <>
            {jump && !range && (
              <p className="workspace-file-line-status" role="status">
                {t(
                  `文件没有第 ${jump.line} 行。`,
                  `This file has no line ${jump.line}.`,
                  `檔案沒有第 ${jump.line} 行。`,
                )}
              </p>
            )}
            <WorkspaceSourceText
              text={text}
              line={jump?.line}
              range={range}
              marker={marker}
            />
          </>
        ) : preview.kind === "image" && imageState !== "failed" ? (
          <img
            className="workspace-file-image"
            src={preview.data}
            alt={name}
            onLoad={() => setImageState("ready")}
            onError={() => setImageState("failed")}
          />
        ) : (
          <div className="workspace-file-empty" role="status">
            {preview.kind === "large"
              ? t(
                  "文件过大，无法预览。",
                  "This file is too large to preview.",
                  "檔案過大，無法預覽。",
                )
              : preview.kind === "image"
                ? t(
                    "无法解码此图片。",
                    "This image could not be decoded.",
                    "無法解碼此圖片。",
                  )
                : t(
                    "不支持预览此文件。",
                    "This file cannot be previewed.",
                    "不支援預覽此檔案。",
                  )}
          </div>
        )}
      </div>
    </div>
  );
}

export function WorkspaceFileView({
  onContent,
  path,
  jump,
  active,
  wideTree,
  toggleWideTree,
  ...tree
}: Omit<TreeProps, "selected" | "focusSearch"> & {
  path: string;
  onContent?: (state: WorkspaceContentState, problem?: string) => void;
  jump?: FileLineJump;
  active: boolean;
  wideTree: boolean;
  toggleWideTree: () => void;
}) {
  const t = useI18n();
  const id = useId();
  const { project, openFile } = tree;
  const [loadedEntry, setEntry] = useState<WorkspaceFilePreview>();
  const [loadIssue, setIssue] = useState<unknown>();
  const [revealProblem, setRevealProblem] = useState("");
  const [epoch, refresh] = useState(0);
  // A verified tool jump carries the very preview it checked, not a second
  // read of a file that may have changed in between. The request releases
  // its reference after receipt; the active file owns the displayed copy.
  const prepared = useMemo(
    () => (active ? jump?.preparedPreview?.() : undefined),
    [active, jump, epoch],
  );
  const entry = prepared ?? loadedEntry;
  const issue = prepared ? undefined : loadIssue;
  const [source, setSource] = useState(false);
  const [compact, setCompact] = useState(true);
  const [folderOnly, setFolderOnly] = useState(false);
  const [focusSearch, requestFocus] = useState(0);
  const [badImage, setBadImage] = useState(false);
  const area = useRef<HTMLDivElement>(null);
  const scroll = useRef<HTMLDivElement>(null);
  const priorScroll = useRef(0);
  const treeButton = useRef<HTMLButtonElement>(null);
  const lineMarker = useRef<HTMLSpanElement>(null);
  const handledJump = useRef<number | undefined>(undefined);
  const pendingJump = jump && handledJump.current !== jump.request;
  const sourceVisible = source || !!pendingJump;
  const inFolder = compact && folderOnly && !pendingJump;
  const showTree = compact ? inFolder : wideTree;
  useEffect(() => {
    onContent?.(
      !active
        ? "unloaded"
        : issue || badImage
          ? "failed"
          : !entry
            ? "loading"
            : entry.kind === "unsupported" || entry.kind === "large"
              ? "unsupported"
              : "ready",
      issue ? "preview_failed" : badImage ? "image_failed" : undefined,
    );
  }, [active, issue, badImage, entry, onContent]);
  useLayoutEffect(() => {
    if (!active || !area.current) return;
    const fit = () => {
      const w = area.current?.clientWidth;
      if (w) setCompact(w < 680);
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(area.current);
    return () => observer.disconnect();
  }, [active]);

  useEffect(() => {
    if (!active) {
      setEntry(undefined);
      setIssue(undefined);
      return;
    }
    if (prepared) {
      setEntry(prepared);
      setIssue(undefined);
      setBadImage(false);
      return;
    }
    let valid = true;
    void window.clew.workspaceFilesPreview(project.id, path).then(
      (value) => {
        if (!valid) return;
        setBadImage(false);
        setEntry(value);
      },
      (error: unknown) => valid && setIssue(error),
    );
    return () => {
      valid = false;
    };
  }, [active, project.id, path, epoch, prepared]);
  useLayoutEffect(() => {
    if (entry && scroll.current) scroll.current.scrollTop = priorScroll.current;
  }, [entry, inFolder]);
  const text = entry && "text" in entry ? entry.text : "";
  const target = useMemo(
    () =>
      jump && entry && "text" in entry ? lineRange(text, jump.line) : undefined,
    [entry, jump, text],
  );
  useLayoutEffect(() => {
    if (
      !active ||
      !jump ||
      handledJump.current === jump.request ||
      (!entry && !issue)
    )
      return;
    handledJump.current = jump.request;
    setFolderOnly(false);
    if (entry?.kind === "markdown") setSource(true);
    const marker = lineMarker.current;
    const viewport = scroll.current;
    if (!marker || !viewport) return;
    sourceLineScroll(viewport, marker);
    priorScroll.current = viewport.scrollTop;
  }, [active, entry, issue, jump]);
  const toggle = () => {
    if (compact) setFolderOnly(!folderOnly);
    else toggleWideTree();
    if (!showTree) requestFocus((n) => n + 1);
    else treeButton.current?.focus({ preventScroll: true });
  };
  const title = inFolder
    ? t("返回预览", "Back to preview", "返回預覽")
    : showTree
      ? t("隐藏文件目录", "Hide file tree", "隱藏檔案目錄")
      : t("显示文件目录", "Show file tree", "顯示檔案目錄");
  const retry = () => {
    handledJump.current = undefined;
    setIssue(undefined);
    setEntry(undefined);
    setBadImage(false);
    refresh((n) => n + 1);
  };
  const reveal = () => {
    setRevealProblem("");
    void window.clew
      .workspaceFilesReveal(project.id, path)
      .catch((error: unknown) => setRevealProblem(problem(error)));
  };
  return (
    <div
      className="workspace-file-view"
      data-testid="workspace-file-view"
      data-workspace-source-request={active ? jump?.request : undefined}
      data-workspace-source-state={
        active && jump
          ? issue || (entry && !target)
            ? "line_unavailable"
            : target
              ? "ready"
              : "loading"
          : undefined
      }
      ref={area}
      onKeyDown={(e) => {
        if (
          e.key === "Escape" &&
          compact &&
          folderOnly &&
          !e.defaultPrevented &&
          !e.nativeEvent.isComposing &&
          e.keyCode !== 229
        ) {
          e.preventDefault();
          e.stopPropagation();
          toggle();
        }
      }}
    >
      <header className="workspace-file-toolbar">
        <span className="workspace-file-identity" title={path}>
          <bdi>{project.name}</bdi>
          {parentFolder(path) && (
            <>
              <Icon n="right" size={12} />
              <bdi>{parentFolder(path)}</bdi>
            </>
          )}
          <Icon n="right" size={12} />
          <bdi>{fileName(path)}</bdi>
        </span>
        {!inFolder && (
          <div className="workspace-file-actions">
            {entry?.kind === "markdown" && (
              <button
                type="button"
                className="workspace-file-source"
                aria-pressed={sourceVisible}
                onClick={() => {
                  priorScroll.current = 0;
                  if (scroll.current) scroll.current.scrollTop = 0;
                  setSource((x) => !x);
                }}
              >
                {sourceVisible
                  ? t("渲染预览", "Preview", "渲染預覽")
                  : t("源码", "Source", "原始碼")}
              </button>
            )}
            {entry &&
              "text" in entry &&
              (sourceVisible || entry.kind === "text") && (
                <CopyText
                  text={text}
                  label={t(
                    "复制文件内容",
                    "Copy file contents",
                    "複製檔案內容",
                  )}
                  compact
                />
              )}
            <CopyText
              text={path}
              label={t("复制路径", "Copy path", "複製路徑")}
            />
          </div>
        )}
        <button
          type="button"
          ref={treeButton}
          className={!compact && showTree ? "ib active" : "ib"}
          title={title}
          aria-label={title}
          aria-expanded={showTree}
          aria-controls={showTree ? id : undefined}
          onClick={toggle}
        >
          <Icon n={inFolder ? "back" : "file-tree"} size={16} />
        </button>
      </header>
      <div
        className={
          "workspace-file-body" + (showTree && !compact ? " with-tree" : "")
        }
      >
        {!inFolder && (
          <div
            className="workspace-file-scroll"
            ref={scroll}
            onScroll={(e) => {
              priorScroll.current = e.currentTarget.scrollTop;
            }}
          >
            {jump && entry && !issue && !target && (
              <p className="workspace-file-line-status" role="status">
                {"text" in entry
                  ? t(
                      `文件没有第 ${jump.line} 行。`,
                      `This file has no line ${jump.line}.`,
                      `檔案沒有第 ${jump.line} 行。`,
                    )
                  : t(
                      "此文件无法定位到指定行。",
                      "Cannot go to a line in this file.",
                      "此檔案無法定位到指定行。",
                    )}
              </p>
            )}
            {issue ? (
              <div className="workspace-file-empty" role="status">
                <Icon n="file" size={28} />
                <span>{problem(issue)}</span>
                <button type="button" className="link" onClick={retry}>
                  {t("重试", "Retry", "重試")}
                </button>
              </div>
            ) : !entry ? (
              <p className="workspace-files-status" role="status">
                {t("正在读取文件…", "Loading file…", "正在讀取檔案…")}
              </p>
            ) : entry.kind === "image" && !badImage ? (
              <img
                className="workspace-file-image"
                src={entry.data}
                alt={fileName(path)}
                onError={() => setBadImage(true)}
              />
            ) : entry.kind === "text" || entry.kind === "markdown" ? (
              entry.kind === "markdown" && !sourceVisible ? (
                <article className="workspace-file-markdown">
                  <Rich
                    text={text}
                    onLocalLink={(href, children) => {
                      const target = workspaceMarkdownTarget(path, href);
                      return target ? (
                        <button
                          type="button"
                          className="markdown-link"
                          title={target}
                          onClick={() => openFile(target)}
                        >
                          {children}
                        </button>
                      ) : (
                        <span>{children}</span>
                      );
                    }}
                  />
                </article>
              ) : (
                <WorkspaceSourceText
                  text={text}
                  line={jump?.line}
                  range={target}
                  marker={lineMarker}
                  request={jump?.request}
                />
              )
            ) : (
              <div className="workspace-file-empty">
                <Icon n="file" size={30} />
                <strong>{fileName(path)}</strong>
                <span>
                  {entry.kind === "large"
                    ? t(
                        "文件太大，未加载预览",
                        "File is too large to preview",
                        "檔案太大，未載入預覽",
                      )
                    : t(
                        "此文件无法在此预览",
                        "This file cannot be previewed here",
                        "此檔案無法在此預覽",
                      )}
                </span>
                <small>{new Intl.NumberFormat().format(entry.size)} B</small>
                <button
                  type="button"
                  className="workspace-file-reveal"
                  onClick={reveal}
                >
                  {t(
                    "在文件管理器中显示",
                    "Show in file manager",
                    "在檔案管理員中顯示",
                  )}
                </button>
                {revealProblem && <span role="alert">{revealProblem}</span>}
              </div>
            )}
          </div>
        )}
        {active && showTree && (
          <div className="workspace-file-tree-slot" id={id}>
            <WorkspaceTree
              {...tree}
              selected={path}
              focusSearch={focusSearch}
              openFile={(next) => {
                if (compact) setFolderOnly(false);
                openFile(next);
              }}
            />
          </div>
        )}
      </div>
    </div>
  );
}
