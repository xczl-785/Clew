import { useEffect, useLayoutEffect, useRef } from "react";
import type {
  DesktopDisplayNotice,
  WorkspaceLineStatus,
  WorkspaceReceipt,
  WorkbenchWindowPresentation,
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

type PendingPresentation = {
  owner: string;
  connection: string;
  tabId: string;
  line?: number;
  selected: string | null;
};

type Projection = {
  scope: string;
  open: boolean;
  covered: boolean;
  expanded: boolean;
  narrow: () => boolean;
  hasApproval: (connection: string) => boolean;
  reveal: (target: PendingPresentation) => void;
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
  // One current workbench intent, not a task queue. Page lifetime and
  // tool authority do not transfer to this visual-only completion.
  const pending = useRef<PendingPresentation | undefined>(undefined);
  const revision = useRef(0);
  const appearance = async (
    notice?: DesktopDisplayNotice,
  ): Promise<WorkbenchWindowPresentation> =>
    window.clew.workbenchWindowPresentation
      ? window.clew.workbenchWindowPresentation().catch(() => "hidden")
      : notice?.windowVisible
        ? "visible"
        : "hidden";
  const cancel = (connection?: string) => {
    if (connection && pending.current?.connection !== connection) return;
    ++revision.current;
    pending.current = undefined;
  };
  useLayoutEffect(() => {
    if (pending.current && pending.current.owner !== projection.scope) cancel();
  }, [projection.scope]);

  const scopedBlocker = (owner: string, connection: string) => {
    const layout = latest.current;
    if (owner !== layout.scope) return "background_conversation";
    if (layout.covered || layout.hasApproval(connection))
      return "workbench_obscured";
    return undefined;
  };
  const obstruction = (
    owner: string,
    connection: string,
    window: WorkbenchWindowPresentation,
  ) => {
    const layout = latest.current;
    const blocked = scopedBlocker(owner, connection);
    if (blocked) return blocked;
    if (window !== "visible" || document.visibilityState !== "visible")
      return "window_not_visible";
    // Existing overlays can switch contents; don't open a new obscuring
    // overlay merely because a host window was restored.
    if (!visible(owner)) {
      if (layout.narrow()) return "narrow_window";
      if (layout.expanded) return "workbench_obscured";
    }
    return undefined;
  };
  const resume = async () => {
    const intent = pending.current;
    if (!intent || document.visibilityState !== "visible") return;
    const window = await appearance();
    if (pending.current !== intent || window === "minimized") return;
    if (window === "visible" && document.visibilityState !== "visible") return;
    pending.current = undefined;
    if (obstruction(intent.owner, intent.connection, window)) return;
    const selected = latest.current.query(intent.owner, false).selected_tab_id;
    if (selected !== intent.selected && selected !== intent.tabId) return;
    latest.current.reveal(intent);
  };
  useEffect(() => {
    // Native restore is authoritative even when document.visibilityState
    // does not change. A later visible document can finish that handoff.
    const attempt = () => void resume();
    const off = window.clew.onWorkbenchRestored?.(attempt);
    document.addEventListener("visibilitychange", attempt);
    return () => {
      off?.();
      document.removeEventListener("visibilitychange", attempt);
    };
  }, []);
  return {
    visible,
    appearance,
    obstruction,
    cancel,
    revision: () => revision.current,
    canDefer: (owner: string, connection: string) =>
      !scopedBlocker(owner, connection),
    defer(target: Omit<PendingPresentation, "selected">) {
      pending.current = {
        ...target,
        selected: latest.current.query(target.owner, false).selected_tab_id,
      };
    },
    resume,
    async readback({
      owner,
      notice,
      status,
      wantsShow,
      blocked,
      pendingPresentation,
      nativePresentation,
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
      pendingPresentation: boolean;
      nativePresentation: WorkbenchWindowPresentation;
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
            !!obstruction(owner, notice.connection, nativePresentation) ||
            selectedDomTab() !== tabId ||
            sourceLine() !== "loading",
        );
      }
      const snapshot = latest.current.query(
        owner,
        !pendingPresentation && visible(owner),
      );
      const presented =
        snapshot.panel_visible &&
        snapshot.selected_tab_id === tabId &&
        selectedDomTab() === tabId;
      const reason = requestedPresentation
        ? (blocked ??
          obstruction(owner, notice.connection, nativePresentation) ??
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
          ...(pendingPresentation ? { presentation_pending: true } : {}),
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
