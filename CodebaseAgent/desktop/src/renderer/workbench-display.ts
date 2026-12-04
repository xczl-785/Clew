import { useRef } from "react";
import type {
  DesktopDisplayNotice,
  WorkspaceLineStatus,
  WorkspaceReceipt,
} from "../shared";

const panelSelector = '[data-testid="right-workspace"][open]';

function selectedDomTab() {
  return document
    .querySelector(panelSelector + ' [role="tab"][aria-selected="true"]')
    ?.getAttribute("data-workspace-tab-id");
}

function waitForSourceState(settled: () => boolean) {
  const panel = document.querySelector(panelSelector);
  if (!panel || settled()) return;
  return new Promise<void>((done) => {
    const finish = () => {
      observer.disconnect();
      clearTimeout(timeout);
      done();
    };
    const observer = new MutationObserver(() => {
      if (settled()) finish();
    });
    // A slow preview keeps its ordinary loading state. It does not hold the
    // tool reply or acquire a preview that the user cannot currently see.
    const timeout = setTimeout(finish, 160);
    observer.observe(panel, {
      childList: true,
      subtree: true,
      attributeFilter: [
        "data-workspace-source-state",
        "data-workspace-source-request",
      ],
    });
  });
}

type Projection = {
  scope: string;
  open: boolean;
  covered: boolean;
  expanded: boolean;
  narrow: () => boolean;
  hasApproval: (connection: string) => boolean;
  query: (
    owner: string,
    panelVisible: boolean,
  ) => Pick<
    WorkspaceReceipt,
    "panel_visible" | "selected_tab_id" | "tabs" | "truncated"
  >;
};

/** Read the current rendered workbench, including after a native Guest opens. */
export function useWorkbenchDisplay(projection: Projection) {
  const latest = useRef(projection);
  latest.current = projection;
  const visible = (owner: string) => {
    const layout = latest.current;
    return (
      owner === layout.scope &&
      layout.open &&
      !layout.covered &&
      document.visibilityState === "visible" &&
      !!document.querySelector(panelSelector)
    );
  };
  const obstruction = (owner: string, notice: DesktopDisplayNotice) => {
    const layout = latest.current;
    if (owner !== layout.scope) return "background_conversation";
    if (!notice.windowVisible || document.visibilityState !== "visible")
      return "window_not_visible";
    if (layout.covered || layout.hasApproval(notice.connection))
      return "workbench_obscured";
    // Existing overlays may switch contents. Display requests may not open
    // an occluding narrow/expanded container that is not already visible.
    if (!visible(owner)) {
      if (layout.narrow()) return "narrow_window";
      if (layout.expanded) return "workbench_obscured";
    }
    return undefined;
  };
  return {
    visible,
    obstruction,
    async readback({
      owner,
      notice,
      status,
      wantsShow,
      blocked,
      tabId,
      reused,
      snapshotPreserved,
      contentProblem,
      sourceLine,
    }: {
      owner: string;
      notice: DesktopDisplayNotice;
      status: WorkspaceReceipt["status"];
      wantsShow: boolean;
      blocked?: string;
      tabId?: string;
      reused?: boolean;
      snapshotPreserved?: true;
      // Only consulted once the intended tab really occupies this panel.
      contentProblem?: () => string | undefined;
      /** Only a direct worktree-file open with a line; no read here. */
      sourceLine?: () => WorkspaceLineStatus | "loading";
    }): Promise<{ workspace: WorkspaceReceipt }> {
      // Let the existing UI owner commit selection/presentation before reading
      // its real state. Hidden workbenches still have a bounded receipt.
      await new Promise<void>((done) => {
        const fallback = setTimeout(done, 80);
        requestAnimationFrame(() => {
          clearTimeout(fallback);
          done();
        });
      });
      const requestedPresentation =
        wantsShow &&
        (status === "opened" ||
          status === "activated" ||
          status === "not_presented");
      if (sourceLine && requestedPresentation && !blocked) {
        await waitForSourceState(
          () =>
            !visible(owner) ||
            !!obstruction(owner, notice) ||
            selectedDomTab() !== tabId ||
            sourceLine() !== "loading",
        );
      }
      const snapshot = latest.current.query(owner, visible(owner));
      const presented =
        snapshot.panel_visible &&
        snapshot.selected_tab_id === tabId &&
        selectedDomTab() === tabId;
      const reason = requestedPresentation
        ? (blocked ??
          obstruction(owner, notice) ??
          (presented ? contentProblem?.() : "workbench_not_presented"))
        : undefined;
      const lineStatus =
        sourceLine && requestedPresentation && !reason && presented
          ? sourceLine()
          : "not_presented";
      return {
        workspace: {
          status: status === "activated" && reason ? "not_presented" : status,
          ...(reason ? { presentation_reason: reason } : {}),
          ...(tabId ? { tab_id: tabId } : {}),
          ...(reused === undefined ? {} : { reused }),
          ...(snapshotPreserved ? { snapshot_preserved: true } : {}),
          ...(sourceLine
            ? {
                line_status:
                  lineStatus === "loading" ? "not_presented" : lineStatus,
              }
            : {}),
          ...snapshot,
        },
      };
    },
  };
}
