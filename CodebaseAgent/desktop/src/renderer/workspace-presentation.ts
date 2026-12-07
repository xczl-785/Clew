import type {
  DesktopAPI,
  DesktopDisplayNotice,
  Project,
  WorkbenchWindowPresentation,
  WorkspaceReceipt,
} from "../shared";
import { adoptBrowser, closeBrowser, watchBrowsers } from "./BrowserPreview";
import { closeLocalPage } from "./LocalPagePreview";
import type { useRightWorkspace } from "./RightWorkspace";
import type { useWorkbenchDisplay } from "./workbench-display";
import {
  lineRange,
  readSourceLineStatus,
  sourceJumpVisible,
  type SourcePreview,
} from "./WorkspaceFiles";
import { live } from "./session";

export type WorkspacePresentationReply =
  { workspace: WorkspaceReceipt } | "client_unavailable" | null;

type PresentationOwner = {
  api: Pick<
    DesktopAPI,
    | "desktopDisplayOpenWeb"
    | "desktopDisplayOpenLocalPage"
    | "workspaceFilesPreview"
  >;
  workspace: ReturnType<typeof useRightWorkspace>;
  display: ReturnType<typeof useWorkbenchDisplay>;
  showWorkspace: (passive: boolean) => void;
  findSource: (
    notice: DesktopDisplayNotice,
  ) => { project: Project; viewKey: string } | undefined;
};

/** Route one claimed notice. Tab and visibility state remain in their existing owners. */
export async function presentWorkspaceRequest(
  notice: DesktopDisplayNotice,
  { api, workspace, display, showWorkspace, findSource }: PresentationOwner,
): Promise<WorkspacePresentationReply> {
  const taskCurrent = () => {
    const running = live(notice.connection);
    const observed = running.observedModel;
    return (
      Date.now() < notice.expiresAt &&
      !running.stopping &&
      running.status === "running" &&
      observed?.thread === notice.thread &&
      observed.session === notice.session &&
      observed.turn === notice.turn
    );
  };
  if (!taskCurrent()) return "client_unavailable";
  const source = findSource(notice);
  if (!source) return "client_unavailable";
  const { project } = source;
  const { target } = notice;
  const owner = JSON.stringify([project.id, project.path, source.viewKey]);
  if (notice.workspaceScope !== owner) return "client_unavailable";
  const wantsShow =
    target.kind === "workspace"
      ? target.action.action === "activate"
      : target.presentation === "show";
  const interaction = display.revision();
  let obstruction: string | undefined;
  let minimizedPending = false;
  let nativePresentation: WorkbenchWindowPresentation = notice.windowVisible
    ? "visible"
    : "hidden";
  const mayPresent = async () => {
    if (!wantsShow) return false;
    nativePresentation = await display.appearance(notice);
    obstruction = display.obstruction(
      owner,
      notice.connection,
      nativePresentation,
    );
    minimizedPending =
      nativePresentation === "minimized" &&
      interaction === display.revision() &&
      display.canDefer(owner, notice.connection);
    return !obstruction;
  };
  let status: WorkspaceReceipt["status"] = "opened";
  let tab_id: string | undefined;
  let reused: boolean | undefined;
  let snapshotPreserved: true | undefined;
  let preparedSource: SourcePreview | undefined;
  let sourceRequest: number | undefined;
  let directSourceRequest: number | undefined;
  if (target.kind === "workspace") {
    const action = target.action;
    status = "queried";
    if (action.action !== "query") {
      tab_id = action.tab_id;
      const page = workspace.getPage(owner, tab_id);
      if (!page) {
        status = "unknown_tab";
        tab_id = undefined; // Untrusted identifiers are not workspace metadata.
      } else if (!workspace.canManage(page)) status = "unsupported_tab";
      else if (action.action === "activate") {
        if (
          action.line !== undefined &&
          page.kind !== "file" &&
          !workspace.canActivateSnapshotLine(page, action.line)
        )
          status = "line_unavailable";
        else if (!(await mayPresent()) && !minimizedPending)
          status = "not_presented";
        else {
          if (page.kind === "file" && action.line !== undefined) {
            const preview = await api
              .workspaceFilesPreview(project.id, page.path)
              .catch(() => undefined);
            if (!taskCurrent()) return "client_unavailable";
            const current = workspace.getPage(owner, tab_id);
            if (!current) {
              status = "unknown_tab";
              tab_id = undefined;
            } else if (current.kind !== "file" || current.path !== page.path) {
              return "client_unavailable";
            } else if (!(await mayPresent()) && !minimizedPending)
              status = "not_presented";
            else if (
              preview &&
              "text" in preview &&
              lineRange(preview.text, action.line)
            )
              preparedSource = preview;
            else status = "line_unavailable";
          }
          if (status === "queried" && minimizedPending)
            status = "not_presented";
          if (status === "queried") {
            const jump = workspace.activate(
              owner,
              action.tab_id,
              action.line,
              preparedSource ? () => preparedSource : undefined,
            );
            status = "activated";
            if (preparedSource && typeof jump === "object")
              sourceRequest = jump.request;
          }
        }
      } else {
        try {
          if (page.kind === "browser") await closeBrowser(page.browser);
          if (page.kind === "local_page") await closeLocalPage(page.localPage);
          workspace.closePage(page.id, owner, true);
          status = "closed";
        } catch {
          status = "close_failed";
        }
      }
    }
  } else if (target.kind === "web") {
    watchBrowsers();
    const browser = await api.desktopDisplayOpenWeb(
      notice.connection,
      notice.id,
    );
    if (!browser) return null; // Host reports failed dispatch; no fabricated tab.
    workspace.openAgentBrowser(
      owner,
      adoptBrowser(project.id, browser),
      await mayPresent(),
    );
    tab_id = browser.id;
    reused = browser.reused;
  } else if (target.kind === "local_page") {
    const prepared = await api.desktopDisplayOpenLocalPage(
      notice.connection,
      notice.id,
      await mayPresent(),
    );
    if (!prepared) return null; // Main process reported the failed dispatch.
    workspace.openAgentLocalPage(
      owner,
      project.id,
      prepared,
      await mayPresent(),
    );
    ({ id: tab_id, reused } = prepared);
    if (prepared.snapshotPreserved) snapshotPreserved = true;
  } else if (target.kind === "external_file") {
    const opened = workspace.openAgentExternal(
      owner,
      target,
      await mayPresent(),
    );
    if (!opened) status = "snapshot_limit";
    else ({ tab_id, reused, snapshot_preserved: snapshotPreserved } = opened);
  } else {
    const opened = workspace.openDisplay(
      owner,
      target,
      notice,
      await mayPresent(),
    );
    tab_id = opened.tab_id;
    reused = opened.reused;
    directSourceRequest = opened.sourceRequest;
  }
  const pendingPresentation =
    !!tab_id &&
    minimizedPending &&
    (status === "opened" || status === "not_presented") &&
    interaction === display.revision() &&
    taskCurrent() &&
    display.canDefer(owner, notice.connection);
  if (pendingPresentation && tab_id) {
    display.defer({
      owner,
      connection: notice.connection,
      tabId: tab_id,
      line:
        target.kind === "workspace" && target.action.action === "activate"
          ? target.action.line
          : target.kind === "file"
            ? target.line
            : undefined,
    });
  } else if (
    wantsShow &&
    (status === "opened" || status === "activated") &&
    !obstruction
  ) {
    display.cancel();
    if (!display.visible(owner)) showWorkspace(true);
  }
  const lineRequest = sourceRequest;
  const directLineRequest = directSourceRequest;
  const receipt = await display.readback({
    owner,
    notice,
    status,
    wantsShow,
    blocked: obstruction,
    nativePresentation,
    pendingPresentation,
    tabId: tab_id,
    reused,
    snapshotPreserved,
    sourceLine:
      directLineRequest === undefined
        ? undefined
        : () => readSourceLineStatus(directLineRequest),
    contentProblem:
      lineRequest === undefined
        ? undefined
        : () =>
            sourceJumpVisible(lineRequest)
              ? undefined
              : "source_line_not_presented",
  });
  // The rendered file view owns the checked preview after presentation;
  // the tab's one-off jump must not retain another copy.
  preparedSource = undefined;
  // Restore might have arrived before the async page acquisition finished.
  if (pendingPresentation) void display.resume();
  return receipt;
}
