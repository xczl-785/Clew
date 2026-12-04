import { useRef } from "react";
import type { DesktopDisplayNotice, WorkspaceReceipt } from "../shared";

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
      !!document.querySelector('[data-testid="right-workspace"][open]')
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
      const layout = latest.current;
      const snapshot = layout.query(owner, visible(owner));
      const requestedPresentation =
        wantsShow &&
        (status === "opened" ||
          status === "activated" ||
          status === "not_presented");
      const presented =
        snapshot.panel_visible &&
        snapshot.selected_tab_id === tabId &&
        document
          .querySelector(
            '[data-testid="right-workspace"][open] [role="tab"][aria-selected="true"]',
          )
          ?.getAttribute("data-workspace-tab-id") === tabId;
      const reason = requestedPresentation
        ? (blocked ??
          obstruction(owner, notice) ??
          (presented ? contentProblem?.() : "workbench_not_presented"))
        : undefined;
      return {
        workspace: {
          status: status === "activated" && reason ? "not_presented" : status,
          ...(reason ? { presentation_reason: reason } : {}),
          ...(tabId ? { tab_id: tabId } : {}),
          ...(reused === undefined ? {} : { reused }),
          ...(snapshotPreserved ? { snapshot_preserved: true } : {}),
          ...snapshot,
        },
      };
    },
  };
}
