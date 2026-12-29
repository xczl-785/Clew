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
import {
  ArrowLeft,
  ChevronDown,
  ChevronRight,
  File,
  Folder,
  FolderOpen,
  RefreshCw,
  Search,
  ListTree,
} from "lucide-react";
import { Button, IconButton, Input } from "./ui";
import { Rich, CopyText } from "./rich";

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
    <Button
      type="button"
      variant="ghost"
      className="file-result h-auto min-h-[30px] w-full justify-start gap-[7px] rounded-[5px] px-2 py-[5px] text-start font-normal leading-[1.37] text-workbench-text hover:bg-workbench-hover data-[picked=true]:bg-workbench-hover"
      data-file-result={path}
      data-picked={picked || undefined}
      title={line === undefined ? path : `${path}:${line}`}
      onClick={() => open(path)}
    >
      <File size={16} className="shrink-0 text-workbench-muted" />
      <span className="block min-w-0 flex-1 overflow-hidden">
        <bdi className="block truncate">{fileName(path)}</bdi>
        <small className="block truncate text-workbench-muted">
          <bdi>{path}</bdi>
          {line !== undefined && <span>:{line}</span>}
        </small>
      </span>
    </Button>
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
      className="workspace-tree flex size-full min-h-0 min-w-0 flex-col text-sm text-workbench-text"
      data-testid="workspace-tree"
      aria-label={t("文件目录", "File tree", "檔案目錄")}
    >
      <header className="workspace-tree-heading flex h-10 min-w-0 shrink-0 items-center gap-2 border-b border-workbench-rule px-3">
        <FolderOpen size={16} className="shrink-0" />
        <bdi
          title={project.name}
          className="min-w-0 flex-1 truncate font-medium"
        >
          {project.name}
        </bdi>
        <IconButton
          className="ib size-control-sm text-workbench-icon hover:bg-workbench-hover"
          aria-label={t("刷新目录", "Refresh folders", "重新整理資料夾")}
          title={t("刷新目录", "Refresh folders", "重新整理資料夾")}
          onClick={() => refresh((e) => e + 1)}
        >
          <RefreshCw size={16} />
        </IconButton>
      </header>
      <label className="workspace-tree-filter m-2 flex min-h-8 items-center gap-[7px] rounded-[6px] border border-solid border-workbench-rule px-2 text-workbench-muted focus-within:border-workbench-focus">
        <Search size={14} className="shrink-0" />
        <Input
          className="h-auto min-w-0 flex-1 rounded-none border-0 bg-transparent p-0 text-sm text-workbench-text focus-visible:ring-0 focus-visible:ring-offset-0"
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
      <div className="workspace-tree-scroll min-h-0 min-w-0 flex-1 overflow-auto px-2 pb-2.5 [&>p]:block [&>p]:p-[7px] [&>p]:text-xs [&>p]:text-workbench-muted">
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
      <div
        className="workspace-files-status block p-[7px] text-xs text-workbench-muted"
        role="status"
      >
        <span>{problem(issue)}</span>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="link h-auto px-1 py-0.5 text-accent"
          onClick={() => {
            setIssue(undefined);
            refresh((n) => n + 1);
          }}
        >
          {t("重试", "Retry", "重試")}
        </Button>
      </div>
    );
  if (!list)
    return (
      <p
        className="workspace-files-status block p-[7px] text-xs text-workbench-muted"
        role="status"
      >
        {t("正在读取目录…", "Loading folder…", "正在讀取資料夾…")}
      </p>
    );
  return (
    <>
      {!!list.items.length ? (
        <ul
          className={
            "workspace-directory m-0 list-none p-0 " + (dir ? "ps-[13px]" : "")
          }
          aria-label={dir ? fileName(dir) : project.name}
          role="list"
        >
          {list.items.map((row) => {
            const open = expanded.includes(row.path);
            const folder = row.kind === "directory";
            return (
              <li key={row.path}>
                <Button
                  type="button"
                  variant="ghost"
                  className="h-auto min-h-[30px] w-full justify-start gap-[7px] rounded-[5px] px-2 py-[3px] text-start font-normal text-workbench-text hover:bg-workbench-hover aria-[current=true]:bg-workbench-hover aria-[current=true]:font-semibold"
                  data-tree-path={row.path}
                  ref={selected === row.path ? selectedEntry : undefined}
                  aria-current={selected === row.path ? "true" : undefined}
                  aria-expanded={folder ? open : undefined}
                  title={row.path}
                  onClick={() =>
                    folder ? toggleFolder(row.path) : openFile(row.path)
                  }
                >
                  <span className="file-tree-disclosure grid w-[13px] shrink-0 place-items-center text-workbench-muted">
                    {folder &&
                      (open ? (
                        <ChevronDown size={13} />
                      ) : (
                        <ChevronRight size={13} />
                      ))}
                  </span>
                  {folder ? (
                    open ? (
                      <FolderOpen
                        size={16}
                        className="shrink-0 text-workbench-muted"
                      />
                    ) : (
                      <Folder
                        size={16}
                        className="shrink-0 text-workbench-muted"
                      />
                    )
                  ) : (
                    <File size={16} className="shrink-0 text-workbench-muted" />
                  )}
                  <bdi className="block min-w-0 truncate">
                    {fileName(row.path)}
                  </bdi>
                </Button>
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
          <p
            className="workspace-files-status block p-[7px] text-xs text-workbench-muted"
            role="status"
          >
            {t("此文件夹为空", "This folder is empty", "此資料夾是空的")}
          </p>
        )
      )}
      {list.limited && (
        <p
          className="workspace-files-status block p-[7px] text-xs text-workbench-muted"
          role="status"
        >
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
      className="workspace-file-source-text m-0 select-text whitespace-pre-wrap wrap-anywhere px-[17px] py-4 font-mono text-sm leading-[1.65] [tab-size:4]"
      data-testid="workspace-file-source"
    >
      {line && range ? (
        <>
          {text.slice(0, range.start)}
          <span
            ref={marker}
            className="rounded-[2px] bg-workbench-selected outline outline-1 outline-workbench-focus [box-decoration-break:clone] empty:before:content-['\00a0']"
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
      className="workspace-file-view flex size-full min-h-0 min-w-0 flex-col text-sm text-workbench-text"
      data-testid="workspace-external-file-view"
    >
      <header className="workspace-file-toolbar flex h-10 min-w-0 shrink-0 items-center gap-2 border-b border-workbench-rule px-3">
        <span className="workspace-file-identity flex min-w-0 flex-1 items-center gap-1 truncate font-medium [&>svg]:shrink-0 [&>bdi]:min-w-0 [&>bdi]:truncate [&>bdi:not(:last-child)]:text-workbench-muted">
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
      <div
        ref={viewport}
        className="workspace-file-scroll min-h-0 min-w-0 flex-1 overflow-auto"
      >
        {text !== undefined ? (
          <>
            {jump && !range && (
              <p
                className="workspace-file-line-status sticky top-0 m-0 bg-workbench-review px-4 py-[9px] text-xs text-workbench-muted"
                role="status"
              >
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
            className="workspace-file-image mx-auto my-4 block max-h-[calc(100%-32px)] max-w-[calc(100%-32px)] object-contain"
            src={preview.data}
            alt={name}
            onLoad={() => setImageState("ready")}
            onError={() => setImageState("failed")}
          />
        ) : (
          <div
            className="workspace-file-empty flex h-[min(65%,410px)] min-h-[180px] min-w-0 flex-col items-center justify-center gap-2 wrap-anywhere p-3 text-center text-workbench-muted [&>strong]:text-workbench-text"
            role="status"
          >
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
      className="workspace-file-view flex size-full min-h-0 min-w-0 flex-col text-sm text-workbench-text"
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
      <header className="workspace-file-toolbar flex h-10 min-w-0 shrink-0 items-center gap-2 border-b border-workbench-rule px-3">
        <span
          className="workspace-file-identity flex min-w-0 flex-1 items-center gap-1 truncate font-medium [&>svg]:shrink-0 [&>bdi]:min-w-0 [&>bdi]:truncate [&>bdi:not(:last-child)]:text-workbench-muted"
          title={path}
        >
          <bdi>{project.name}</bdi>
          {parentFolder(path) && (
            <>
              <ChevronRight size={12} />
              <bdi>{parentFolder(path)}</bdi>
            </>
          )}
          <ChevronRight size={12} />
          <bdi>{fileName(path)}</bdi>
        </span>
        {!inFolder && (
          <div className="workspace-file-actions inline-flex shrink-0 items-center gap-[3px]">
            {entry?.kind === "markdown" && (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                className="workspace-file-source h-auto rounded-[6px] px-2 py-1 text-workbench-text hover:bg-workbench-hover"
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
              </Button>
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
        <IconButton
          type="button"
          ref={treeButton}
          className={
            "ib size-control-sm text-workbench-icon hover:bg-workbench-hover" +
            (!compact && showTree ? " active bg-workbench-selected" : "")
          }
          title={title}
          aria-label={title}
          aria-expanded={showTree}
          aria-controls={showTree ? id : undefined}
          onClick={toggle}
        >
          {inFolder ? <ArrowLeft size={16} /> : <ListTree size={16} />}
        </IconButton>
      </header>
      <div
        className={
          "workspace-file-body flex min-h-0 flex-1" +
          (showTree && !compact ? " with-tree" : "")
        }
      >
        {!inFolder && (
          <div
            className="workspace-file-scroll min-h-0 min-w-0 flex-1 overflow-auto"
            ref={scroll}
            onScroll={(e) => {
              priorScroll.current = e.currentTarget.scrollTop;
            }}
          >
            {jump && entry && !issue && !target && (
              <p
                className="workspace-file-line-status sticky top-0 m-0 bg-workbench-review px-4 py-[9px] text-xs text-workbench-muted"
                role="status"
              >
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
              <div
                className="workspace-file-empty flex h-[min(65%,410px)] min-h-[180px] min-w-0 flex-col items-center justify-center gap-2 wrap-anywhere p-3 text-center text-workbench-muted [&>strong]:text-workbench-text"
                role="status"
              >
                <File size={28} />
                <span>{problem(issue)}</span>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  className="link h-auto px-1 py-0.5 text-accent"
                  onClick={retry}
                >
                  {t("重试", "Retry", "重試")}
                </Button>
              </div>
            ) : !entry ? (
              <p
                className="workspace-files-status block p-[7px] text-xs text-workbench-muted"
                role="status"
              >
                {t("正在读取文件…", "Loading file…", "正在讀取檔案…")}
              </p>
            ) : entry.kind === "image" && !badImage ? (
              <img
                className="workspace-file-image mx-auto my-4 block max-h-[calc(100%-32px)] max-w-[calc(100%-32px)] object-contain"
                src={entry.data}
                alt={fileName(path)}
                onError={() => setBadImage(true)}
              />
            ) : entry.kind === "text" || entry.kind === "markdown" ? (
              entry.kind === "markdown" && !sourceVisible ? (
                <article className="workspace-file-markdown m-0 px-[17px] py-4 text-sm leading-[1.65]">
                  <Rich
                    text={text}
                    onLocalLink={(href, children) => {
                      const target = workspaceMarkdownTarget(path, href);
                      return target ? (
                        <Button
                          type="button"
                          variant="ghost"
                          className="markdown-link inline h-auto whitespace-normal rounded-none border-0 bg-transparent p-0 text-accent underline underline-offset-2 [font:inherit] hover:bg-transparent"
                          title={target}
                          onClick={() => openFile(target)}
                        >
                          {children}
                        </Button>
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
              <div className="workspace-file-empty flex h-[min(65%,410px)] min-h-[180px] min-w-0 flex-col items-center justify-center gap-2 wrap-anywhere p-3 text-center text-workbench-muted [&>strong]:text-workbench-text">
                <File size={30} />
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
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  className="workspace-file-reveal h-auto rounded-[6px] bg-workbench-hover px-2 py-1 text-workbench-text hover:bg-workbench-selected"
                  onClick={reveal}
                >
                  {t(
                    "在文件管理器中显示",
                    "Show in file manager",
                    "在檔案管理員中顯示",
                  )}
                </Button>
                {revealProblem && <span role="alert">{revealProblem}</span>}
              </div>
            )}
          </div>
        )}
        {active && showTree && (
          <div
            className={
              "workspace-file-tree-slot min-h-0 min-w-0 flex-1 [&_.workspace-tree-heading]:border-b-0" +
              (!compact && showTree
                ? " basis-[min(38%,270px)] grow-0 shrink-0 border-s border-workbench-rule"
                : "")
            }
            id={id}
          >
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
