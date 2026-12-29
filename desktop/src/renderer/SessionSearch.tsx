import { useEffect, useRef, useState } from "react";
import type { Project, SearchPage } from "../shared";
import { Search } from "lucide-react";
import {
  Button,
  Input,
  Dialog,
  DialogContent,
  DialogTitle,
  DialogDescription,
} from "./ui";
import { useI18n } from "./i18n";

type Match = { project: Project; row: SearchPage["threads"][number] };
export function SessionSearch({
  projects,
  close,
  open,
}: {
  projects: Project[];
  close: () => void;
  open: (project: Project, row: SearchPage["threads"][number]) => void;
}) {
  const t = useI18n();
  const previousFocus = useRef(document.activeElement);
  const [query, setQuery] = useState("");
  const [rows, setRows] = useState<Match[]>([]);
  const [busy, setBusy] = useState(false);
  const [incomplete, setIncomplete] = useState(false);
  const scope = projects.map((p) => p.id).join(":");
  useEffect(() => {
    let cancelled = false;
    setRows([]);
    setIncomplete(false);
    setBusy(true);
    const timer = setTimeout(async () => {
      // This is explicit user lookup, not a background history index. Each
      // request is authorized by main and examines title + original prompt only.
      for (const project of projects) {
        let cursor = 0;
        try {
          do {
            if (cancelled) return;
            const page = await window.clew.searchThreads(
              project.id,
              query,
              cursor,
            );
            if (cancelled) return;
            setRows((old) => [
              ...old,
              ...page.threads.map((row) => ({ project, row })),
            ]);
            if (!page.complete) setIncomplete(true);
            if (page.nextOffset == null) break;
            if (page.nextOffset <= cursor) {
              setIncomplete(true);
              break;
            }
            cursor = page.nextOffset;
          } while (true);
        } catch {
          if (!cancelled) setIncomplete(true);
        }
      }
      if (!cancelled) setBusy(false);
    }, 180);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [scope, query]);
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
        closeLabel={t("关闭", "Close", "關閉")}
      >
        <DialogTitle>
          {t("查找会话", "Find conversations", "尋找對話")}
        </DialogTitle>
        <DialogDescription>
          {t(
            "在已登记的本机项目中按真实标题或最初提问查找，包含归档。不搜索后续正文。",
            "Search registered local projects by saved title or original question, including archives. Later messages are not searched.",
            "在已登記的本機專案中依真實標題或最初提問尋找，包含封存。不搜尋後續正文。",
          )}
        </DialogDescription>
        <div className="grid min-w-0 gap-[9px]" aria-busy={busy}>
          <label className="flex min-h-9 min-w-0 items-center gap-2 rounded-control border border-solid border-control px-2.5 py-1 focus-within:ring-2 focus-within:ring-focus focus-within:ring-offset-1 focus-within:ring-offset-canvas">
            <Search
              aria-hidden="true"
              size={16}
              className="shrink-0 text-muted"
            />
            <Input
              className="h-auto border-0 bg-transparent p-0 focus-visible:ring-0 focus-visible:ring-offset-0"
              autoFocus
              value={query}
              maxLength={256}
              aria-label={t(
                "标题或最初提问",
                "Title or original question",
                "標題或最初提問",
              )}
              placeholder={t(
                "标题或最初提问",
                "Title or original question",
                "標題或最初提問",
              )}
              onChange={(e) => setQuery(e.target.value)}
            />
          </label>
          <ul
            className="session-search-results m-0 grid min-w-0 list-none gap-0.5 p-0"
            data-testid="session-search-results"
          >
            {rows.map(({ project, row }) => (
              <li className="min-w-0" key={project.id + ":" + row.id}>
                <Button
                  variant="ghost"
                  className="grid h-auto min-w-0 w-full justify-stretch gap-0.5 rounded-control px-[9px] py-1.5 text-start whitespace-normal focus-visible:ring-inset"
                  type="button"
                  onClick={() => open(project, row)}
                >
                  <span className="session-search-title min-w-0 text-base font-semibold leading-[19px] wrap-anywhere">
                    {row.title}
                  </span>
                  <small className="session-search-project min-w-0 text-xs leading-4 text-muted wrap-anywhere">
                    {project.name}
                    {row.archived
                      ? t(" · 已归档", " · Archived", " · 已封存")
                      : ""}
                  </small>
                  {row.firstPrompt && (
                    <small className="session-search-prompt col-span-full truncate text-xs text-muted">
                      {row.firstPrompt}
                    </small>
                  )}
                </Button>
              </li>
            ))}
          </ul>
          <p
            role="status"
            className="session-search-status m-0 text-xs leading-normal text-muted"
            data-testid="session-search-status"
          >
            {busy
              ? t(
                  "正在查找本机会话…",
                  "Searching local conversations…",
                  "正在尋找本機對話…",
                )
              : incomplete
                ? t(
                    "部分记录无法完整检查；以上不是完整结果。可重开此窗口重试。",
                    "Some records could not be fully checked; results are incomplete. Reopen to retry.",
                    "部分記錄無法完整檢查；以上不是完整結果。可重開此視窗重試。",
                  )
                : rows.length
                  ? t(
                      "已检查所有已登记项目。",
                      "All registered projects checked.",
                      "已檢查所有已登記專案。",
                    )
                  : t(
                      "没有匹配的会话。",
                      "No matching conversations.",
                      "沒有符合的對話。",
                    )}
          </p>
        </div>
      </DialogContent>
    </Dialog>
  );
}
