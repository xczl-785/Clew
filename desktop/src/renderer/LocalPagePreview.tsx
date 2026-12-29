import { useLayoutEffect, useRef, useState } from "react";
import type { LocalPagePreviewState } from "../shared";
import { useI18n } from "./i18n";
import { useNativeWorkspaceViewport } from "./native-workspace-viewport";

export type LocalPageTab = {
  id: string;
  project: string;
  scope: string;
  state: LocalPagePreviewState;
};

export function closeLocalPage(page: LocalPageTab) {
  return window.clew
    .localPageClose(page.project, page.scope, page.id)
    .then((closed) => {
      if (!closed) throw Error("local_page_close_failed");
    });
}

export function LocalPagePreview({
  page,
  active,
  onState,
}: {
  page: LocalPageTab;
  active: boolean;
  onState: (state: LocalPagePreviewState) => void;
}) {
  const t = useI18n();
  const viewport = useRef<HTMLDivElement>(null);
  const update = useRef(onState);
  update.current = onState;
  const [bridgeProblem, setBridgeProblem] = useState(false);
  const { id, project, scope, state } = page;
  useLayoutEffect(() => {
    let live = true,
      seen = false;
    const off = window.clew.onLocalPage((event) => {
      if (event.id !== id) return;
      seen = true;
      update.current(event.state);
    });
    void window.clew
      .localPageState(project, scope, id)
      .then((now) => {
        if (live && now && !seen) update.current(now);
      })
      .catch(() => {});
    return () => {
      live = false;
      off();
    };
  }, [id, project, scope]);
  useNativeWorkspaceViewport(
    viewport,
    active,
    id,
    (bounds) => window.clew.localPagePresent(project, scope, id, bounds),
    () => setBridgeProblem(true),
  );
  const notices = {
    outside: t(
      "未打开外部链接。",
      "External link not opened.",
      "未開啟外部連結。",
    ),
    other_page: t(
      "本机预览没有跳到其他文件。",
      "The preview did not open another file.",
      "本機預覽沒有跳到其他檔案。",
    ),
    popup: t("未打开新窗口。", "New window not opened.", "未開啟新視窗。"),
    load: t(
      "无法载入本机网页。",
      "Could not load the local page.",
      "無法載入本機網頁。",
    ),
  };
  return (
    <div
      className="browser-preview flex h-full min-h-0 min-w-0 flex-col"
      data-testid="local-page"
    >
      <div className="browser-preview-tools local-page-label flex min-h-8 shrink-0 items-center justify-between gap-2.5 border-b border-solid border-workbench-rule px-2 py-[5px] text-xs text-workbench-muted">
        <bdi
          title={state.title}
          className="min-w-0 truncate text-workbench-text"
        >
          {state.title}
        </bdi>
        <span className="shrink-0">
          {t("本机页面", "Local page", "本機頁面")}
        </span>
      </div>
      {(state.notice ||
        bridgeProblem ||
        Object.values(state.omissions).some(Boolean)) && (
        <div
          className="browser-preview-status shrink-0 bg-workbench-hover px-2.5 py-[7px] text-xs text-workbench-muted"
          role="status"
        >
          {bridgeProblem
            ? notices.load
            : state.notice
              ? notices[state.notice]
              : t(
                  "部分页面资源未载入。",
                  "Some page resources were not loaded.",
                  "部分頁面資源未載入。",
                )}
        </div>
      )}
      <div
        ref={viewport}
        className="browser-preview-viewport min-h-0 flex-1 overflow-auto"
        data-testid="local-page-viewport"
      >
        {state.content === "loading" && (
          <p>
            {t(
              "正在载入本机网页…",
              "Loading the local page…",
              "正在載入本機網頁…",
            )}
          </p>
        )}
        {state.content === "failed" && <p>{notices.load}</p>}
      </div>
    </div>
  );
}
