import {
  LocalPagePreview,
  closeLocalPage,
  type LocalPageTab,
} from "./LocalPagePreview";
import {
  type ReactNode,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import type {
  DesktopDisplayTarget,
  LocalPagePreviewState,
  Project,
  WorkspaceReceipt,
  WorkspaceContentState,
  WorkspaceFileSnapshot,
} from "../shared";
import { useI18n } from "./i18n";
import {
  ChevronRight,
  Plus,
  Terminal,
  Globe,
  Folder,
  FileText,
  FileDiff,
  X,
  Maximize,
  Minimize,
  PanelRightClose,
  Search,
} from "lucide-react";
import { Button, IconButton, Input, cn } from "./ui";
import { PersistentDialogSurface } from "./ui/Dialog";
import { ReviewPane, errText, type ReviewPosition } from "./review";
import {
  openTerminal,
  closeTerminal,
  forgetTerminalsForProject,
  TerminalPane,
  type TerminalTab,
} from "./LocalTerminal";
import {
  BrowserPreview,
  closeBrowser,
  forgetBrowsersForProject,
  openBrowser,
  type BrowserTab,
} from "./BrowserPreview";
import type { AnnotationDelivery } from "./BrowserAnnotation";
import { StaticTurnDiff, type TurnReview } from "./TurnReview";
import { workspaceHomeAddress } from "./workspace-home-address";
import {
  FileResult,
  WorkspaceExternalFileView,
  WorkspaceFileView,
  WorkspaceTree,
  type FileLineJump,
  type SourcePreview,
  fileName,
  lineRange,
  useWorkspaceFileSearch,
} from "./WorkspaceFiles";
const tabIcon = {
  home: Plus,
  terminal: Terminal,
  browser: Globe,
  local_page: Globe,
  files: Folder,
  file: FileText,
  external_file: FileText,
  changes: FileDiff,
  turn: FileDiff,
};
const railIcon =
  "ib size-[27px] min-w-[27px] text-workbench-icon hover:bg-workbench-hover [&>svg]:size-[15px]";
const problem =
  "right-workspace-terminal-problem flex items-center justify-between gap-1 bg-danger-tint px-2.5 py-[5px] text-xs text-danger wrap-anywhere";
const launch =
  "grid h-auto min-h-[82px] min-w-0 justify-items-start content-start gap-3.5 whitespace-normal rounded-composer bg-workbench-hover px-[clamp(8px,3vw,18px)] py-4 text-sm text-workbench-text hover:bg-workbench-selected wrap-anywhere";

type Page = (
  | { id: string; kind: "home" }
  | { id: string; kind: "changes" }
  | { id: string; kind: "files" }
  | { id: string; kind: "file"; path: string; jump?: FileLineJump }
  | {
      id: string;
      kind: "external_file";
      snapshot: WorkspaceFileSnapshot;
      agentSnapshotId?: string;
      snapshotRevision?: number;
      jump?: FileLineJump;
    }
  | { id: string; kind: "terminal"; terminal: TerminalTab; number: number }
  | { id: string; kind: "browser"; browser: BrowserTab; number: number }
  | { id: string; kind: "local_page"; localPage: LocalPageTab }
  | TurnReview
) & { tabId?: string };
type Tabs = {
  items: Page[];
  active?: string;
  expanded: boolean;
  activation: number;
  passive?: boolean;
  terminalNumber: number;
  browserNumber: number;
  expandedFolders: string[];
  fileTreeOpen: boolean;
  content?: Record<string, { state: WorkspaceContentState; problem?: string }>;
};
const canManage = (page: Page) =>
  [
    "file",
    "external_file",
    "changes",
    "turn",
    "browser",
    "local_page",
  ].includes(page.kind);
const maxExternalSnapshots = 8;
const home = { id: "home", kind: "home" } as const;
const changes = { id: "changes", kind: "changes" } as const;
const files = { id: "files", kind: "files" } as const;
const initial: Tabs = {
  items: [],
  expanded: false,
  activation: 0,
  terminalNumber: 0,
  browserNumber: 0,
  expandedFolders: [],
  fileTreeOpen: true,
};

export function useRightWorkspace(scope: string) {
  const [all, setAll] = useState<Record<string, Tabs>>({});
  const states = useRef(all);
  const current = all[scope] ?? initial;
  const memories = useRef(new Map<string, ReviewPosition>());
  const lineRequest = useRef(0);
  function update(fn: (old: Tabs) => Tabs, owner = scope) {
    if (!owner) return;
    const old = states.current[owner] ?? initial;
    const next = fn(old);
    if (next === old) return;
    states.current = { ...states.current, [owner]: next };
    setAll(states.current);
  }
  function insert(old: Tabs, page: Page, passive: boolean): Tabs {
    // The same durable receipt can receive a different display row ID when
    // live data is re-read through history. Match only identical scoped facts.
    const same = old.items.find(
      (t) =>
        t.id === page.id ||
        (t.kind === "turn" &&
          page.kind === "turn" &&
          !!page.turnKey &&
          t.turnKey === page.turnKey &&
          t.diff === page.diff &&
          t.truncated === page.truncated &&
          t.paths.length === page.paths.length &&
          t.paths.every((name, i) => name === page.paths[i])),
    );
    const preserve = passive && !!old.active;
    return {
      ...old,
      items: same
        ? old.items
        : [
            ...old.items,
            {
              ...page,
              tabId:
                page.tabId ??
                (page.kind === "browser" ||
                page.kind === "local_page" ||
                page.kind === "terminal"
                  ? page.id
                  : crypto.randomUUID()),
            },
          ],
      active: preserve ? old.active : (same?.id ?? page.id),
      passive: preserve ? old.passive : passive,
      activation: preserve ? old.activation : old.activation + 1,
    };
  }
  const externalCapacity = () =>
    Object.values(states.current).reduce(
      (count, tabs) =>
        count +
        tabs.items.filter((page) => page.kind === "external_file").length,
      0,
    ) < maxExternalSnapshots;
  function open(page: Page) {
    update((old) => insert(old, page, false));
  }
  function filePage(path: string, jump?: FileLineJump) {
    return { id: "file:" + path, kind: "file", path, jump } as const;
  }
  function withFileAncestors(state: Tabs, path: string): Tabs {
    const ancestors = path
      .split("/")
      .slice(0, -1)
      .map((_, i, parts) => parts.slice(0, i + 1).join("/"));
    return {
      ...state,
      expandedFolders: [...new Set([...state.expandedFolders, ...ancestors])],
    };
  }

  function closePage(id: string, owner = scope, passive = false) {
    update((old) => {
      const i = old.items.findIndex((t) => t.id === id);
      const items = old.items.filter((t) => t.id !== id);
      const content = { ...old.content };
      delete content[id];
      if (!items.length)
        return {
          ...initial,
          terminalNumber: old.terminalNumber,
          browserNumber: old.browserNumber,
          expandedFolders: old.expandedFolders,
          fileTreeOpen: old.fileTreeOpen,
        };
      return {
        ...old,
        items,
        content,
        active:
          old.active === id
            ? items[Math.min(i, items.length - 1)].id
            : old.active,
        passive,
      };
    }, owner);
  }
  const memory = scope
    ? (memories.current.get(scope) ??
      (() => {
        const position: ReviewPosition = {};
        memories.current.set(scope, position);
        return position;
      })())
    : undefined;
  return {
    ...current,
    memory,
    getPage: (owner: string, id: string) =>
      states.current[owner]?.items.find((p) => (p.tabId ?? p.id) === id),
    canManage,
    canActivateSnapshotLine: (page: Page, line: number) =>
      page.kind === "external_file" &&
      page.snapshot.preview.kind === "text" &&
      !!lineRange(page.snapshot.preview.text, line),
    openAgentExternal(
      owner: string,
      target: Extract<DesktopDisplayTarget, { kind: "external_file" }>,
      present: boolean,
    ) {
      const old = states.current[owner] ?? initial;
      const existing = old.items.find(
        (page): page is Extract<Page, { kind: "external_file" }> =>
          page.kind === "external_file" &&
          page.agentSnapshotId === target.snapshot_id,
      );
      if (!existing && !externalCapacity()) return;
      const prior = existing?.snapshot.preview;
      const nextPreview = target.snapshot.preview;
      const changed =
        !prior ||
        existing?.snapshot.name !== target.snapshot.name ||
        prior.size !== nextPreview.size ||
        prior.kind !== nextPreview.kind ||
        ("text" in prior &&
          "text" in nextPreview &&
          prior.text !== nextPreview.text) ||
        ("data" in prior &&
          "data" in nextPreview &&
          prior.data !== nextPreview.data);
      const preserve =
        !!existing && !present && owner === scope && old.active === existing.id;
      const page: Page = {
        id: existing?.id ?? crypto.randomUUID(),
        kind: "external_file",
        snapshot: target.snapshot,
        agentSnapshotId: target.snapshot_id,
        snapshotRevision: (existing?.snapshotRevision ?? 0) + (changed ? 1 : 0),
        ...(target.line && !preserve
          ? { jump: { line: target.line, request: ++lineRequest.current } }
          : {}),
      };
      update((old) => {
        const next = insert(
          present ? { ...old, active: undefined } : old,
          page,
          true,
        );
        if (existing && !preserve && (changed || page.jump)) {
          next.items = next.items.map((item) =>
            item.id === page.id ? { ...page, tabId: item.tabId } : item,
          );
          if (changed) {
            next.content = { ...next.content };
            delete next.content[page.id];
          }
        }
        return next;
      }, owner);
      const tab = states.current[owner].items.find(
        (item) => item.id === page.id,
      )!;
      return {
        tab_id: tab.tabId ?? tab.id,
        reused: !!existing,
        ...(changed && preserve ? { snapshot_preserved: true as const } : {}),
      };
    },
    activate(
      owner: string,
      id: string,
      line?: number,
      preparedPreview?: FileLineJump["preparedPreview"],
    ) {
      const old = states.current[owner];
      const page = old?.items.find((p) => (p.tabId ?? p.id) === id);
      if (!page) return false;
      const jump: FileLineJump | undefined =
        line !== undefined &&
        (page.kind === "file" || page.kind === "external_file")
          ? { line, request: ++lineRequest.current, preparedPreview }
          : undefined;
      update(
        (old) => ({
          ...old,
          active: page.id,
          items: jump
            ? old.items.map((item) =>
                item.id === page.id
                  ? {
                      ...page,
                      jump,
                    }
                  : item,
              )
            : old.items,
          passive: true,
          activation: old.activation + 1,
        }),
        owner,
      );
      return jump ?? true;
    },
    reportContent(id: string, state: WorkspaceContentState, problem?: string) {
      update((old) => {
        if (!old.items.some((p) => p.id === id)) return old;
        const prior = old.content?.[id];
        if (prior?.state === state && prior?.problem === problem) return old;
        return {
          ...old,
          content: { ...old.content, [id]: { state, problem } },
        };
      });
    },
    query(
      owner: string,
      panelVisible: boolean,
    ): Omit<WorkspaceReceipt, "status"> {
      const old = states.current[owner] ?? initial;
      return {
        selected_tab_id:
          old.items.find((p) => p.id === old.active)?.tabId ??
          old.active ??
          null,
        panel_visible: panelVisible && old.items.length > 0,
        truncated: old.items.length > 64,
        tabs: old.items.slice(0, 64).map((p) => ({
          tab_id: p.tabId ?? p.id,
          kind: p.kind,
          label:
            p.kind === "external_file"
              ? p.snapshot.name
              : p.kind === "file"
                ? p.path
                : p.kind === "browser"
                  ? "Browser " + p.number
                  : p.kind === "local_page"
                    ? p.localPage.state.title
                    : p.kind,
          can_close: canManage(p),
          content_state:
            p.kind === "browser"
              ? "unloaded"
              : p.kind === "local_page"
                ? p.localPage.state.content
                : p.kind === "file" || p.kind === "changes"
                  ? (old.content?.[p.id]?.state ?? "unloaded")
                  : p.kind === "external_file"
                    ? (old.content?.[p.id]?.state ??
                      (p.snapshot.preview.kind === "image"
                        ? "loading"
                        : p.snapshot.preview.kind === "text"
                          ? "ready"
                          : "unsupported"))
                    : "ready",
          ...(old.content?.[p.id]?.problem
            ? { problem: old.content[p.id].problem }
            : {}),
        })),
      };
    },
    ensureHome: (passive = false) =>
      update((old) =>
        old.items.length
          ? { ...old, passive }
          : { ...old, passive, items: [home], active: home.id },
      ),
    openHome: () => open(home),
    openChanges: () => open(changes),
    openFiles: () => open(files),
    openFile: (path: string, line?: number) =>
      update((old) => {
        const page = filePage(
          path,
          line === undefined
            ? undefined
            : { line, request: ++lineRequest.current },
        );
        const next = insert(old, page, false);
        // An explicit line target updates the existing tab, not its identity.
        if (page.jump)
          next.items = next.items.map((item) =>
            item.id === page.id ? { ...page, tabId: item.tabId } : item,
          );
        return withFileAncestors(next, path);
      }),
    openDisplay(
      owner: string,
      target: Exclude<
        DesktopDisplayTarget,
        { kind: "web" | "workspace" | "external_file" | "local_page" }
      >,
      originalTurn: { session: string; turn: number },
      present: boolean,
    ) {
      const page =
        target.kind === "file"
          ? filePage(
              target.path,
              target.line
                ? {
                    line: target.line,
                    request: ++lineRequest.current,
                  }
                : undefined,
            )
          : target.kind === "changes"
            ? changes
            : {
                id:
                  "turn:" +
                  JSON.stringify([
                    originalTurn.session,
                    originalTurn.turn,
                    target.receipt_call,
                  ]),
                turnKey: JSON.stringify([
                  originalTurn.session,
                  originalTurn.turn,
                ]),
                kind: "turn" as const,
                diff: target.diff || null,
                paths: [],
                truncated: target.truncated,
              };
      const old = states.current[owner] ?? initial;
      const reused = old.items.some((t) => t.id === page.id);
      update((old) => {
        // Opening never depends on what the person is reading. Keep existing
        // foreground content; only choose a target for an empty/just-revealed pane.
        const state = present ? { ...old, active: undefined } : old;
        const next = insert(state, page, true);
        // Preparing an already selected file must not scroll the user's view.
        if (
          page.kind === "file" &&
          page.jump &&
          (present || old.active !== page.id)
        )
          next.items = next.items.map((item) =>
            item.id === page.id ? { ...page, tabId: item.tabId } : item,
          );
        return target.kind === "file"
          ? withFileAncestors(next, target.path)
          : next;
      }, owner);
      const registered = states.current[owner].items.find(
        (t) =>
          t.id === page.id ||
          (t.kind === "turn" &&
            page.kind === "turn" &&
            t.turnKey === page.turnKey &&
            t.diff === page.diff &&
            t.truncated === page.truncated &&
            t.paths.length === page.paths.length &&
            t.paths.every((name, i) => name === page.paths[i])),
      )!;
      return {
        tab_id: registered.tabId ?? registered.id,
        reused: reused || registered.id !== page.id,
        sourceRequest: page.kind === "file" ? page.jump?.request : undefined,
      };
    },
    toggleFolder: (path: string) =>
      update((old) => ({
        ...old,
        expandedFolders: old.expandedFolders.includes(path)
          ? old.expandedFolders.filter((p) => p !== path)
          : [...old.expandedFolders, path],
      })),
    toggleFileTree: () =>
      update((old) => ({ ...old, fileTreeOpen: !old.fileTreeOpen })),
    openTurn: (report: TurnReview) => open(report),
    openTerminal: (terminal: TerminalTab) =>
      update((old) => {
        const number = old.terminalNumber + 1;
        return {
          ...old,
          items: [
            ...old.items,
            { id: terminal.id, kind: "terminal", terminal, number },
          ],
          terminalNumber: number,
          active: terminal.id,
          passive: false,
          activation: old.activation + 1,
        };
      }),
    reportLocalPage(id: string, state: LocalPagePreviewState) {
      update((old) => ({
        ...old,
        items: old.items.map((page) =>
          page.kind === "local_page" && page.id === id
            ? { ...page, localPage: { ...page.localPage, state } }
            : page,
        ),
      }));
    },
    openAgentLocalPage(
      owner: string,
      project: string,
      result: { id: string; state: LocalPagePreviewState },
      show: boolean,
    ) {
      const localPage = { ...result, project, scope: owner };
      update((old) => {
        if (old.items.some((item) => item.id === localPage.id)) {
          return {
            ...old,
            items: old.items.map((item) =>
              item.kind === "local_page" && item.id === localPage.id
                ? { ...item, localPage }
                : item,
            ),
            ...(show
              ? {
                  active: localPage.id,
                  passive: true,
                  activation: old.activation + 1,
                }
              : {}),
          };
        }
        return insert(
          show ? { ...old, active: undefined } : old,
          { id: localPage.id, kind: "local_page", localPage },
          true,
        );
      }, owner);
    },
    openAgentBrowser(owner: string, browser: BrowserTab, show = false) {
      update((old) => {
        if (old.items.some((item) => item.id === browser.id))
          return show
            ? {
                ...old,
                active: browser.id,
                passive: true,
                activation: old.activation + 1,
              }
            : old;
        const number = old.browserNumber + 1;
        return {
          ...insert(
            show ? { ...old, active: undefined } : old,
            { id: browser.id, kind: "browser", browser, number },
            true,
          ),
          browserNumber: number,
        };
      }, owner);
    },
    async openAddress(projectId: string, address?: string) {
      const browser = await openBrowser(projectId, scope);
      update((old) => {
        const number = old.browserNumber + 1;
        return {
          ...insert(
            old,
            { id: browser.id, kind: "browser", browser, number },
            false,
          ),
          browserNumber: number,
        };
      });
      if (address)
        await window.clew.browserPreviewNavigate(
          browser.id,
          "address",
          address,
        );
    },
    select: (id: string) =>
      update((old) => ({ ...old, active: id, passive: false })),
    forgetProject: (id: string) => {
      forgetTerminalsForProject(id);
      forgetBrowsersForProject(id);
      const prefix = JSON.stringify([id]).slice(0, -1) + ",";
      states.current = Object.fromEntries(
        Object.entries(states.current).filter(
          ([key]) => !key.startsWith(prefix),
        ),
      );
      setAll(states.current);
      for (const key of memories.current.keys())
        if (key.startsWith(prefix)) memories.current.delete(key);
    },
    closePage,
    setExpanded: (expanded: boolean) =>
      update((old) => ({ ...old, expanded, passive: false })),
  };
}

export function RightWorkspace({
  workspace,
  project,
  open,
  suspended,
  narrow,
  modal,
  drawerOpen,
  conversationTitle,
  close,
  returnTo,
  feedback,
  awaitingApproval,
  browserPreviewActivity,
  annotationDelivery,
  backgroundBrowserActivity,
}: {
  workspace: ReturnType<typeof useRightWorkspace>;
  project: Project;
  open: boolean;
  suspended: boolean;
  narrow: boolean;
  modal: boolean;
  drawerOpen: boolean;
  conversationTitle: string;
  close: () => void;
  returnTo: (fromPanel: boolean) => void;
  feedback?: (text: string) => boolean;
  awaitingApproval: boolean;
  browserPreviewActivity?: ReactNode;
  annotationDelivery?: AnnotationDelivery;
  backgroundBrowserActivity?: ReactNode;
}) {
  const t = useI18n();
  const container = useRef<HTMLDialogElement>(null);
  const wasVisible = useRef(false);
  const wasSuspended = useRef(false);
  const lastTab = useRef<string | undefined>(undefined);
  const wasExpanded = useRef(false);
  const lastActivation = useRef(-1);
  const id = useId();
  const [terminalProblem, setTerminalProblem] = useState("");
  const [creating, setCreating] = useState(false);
  const [browserProblem, setBrowserProblem] = useState("");
  const [creatingBrowser, setCreatingBrowser] = useState(false);
  const closing = useRef(new Set<string>());
  const addTerminal = async () => {
    if (creating) return;
    setCreating(true);
    setTerminalProblem("");
    try {
      workspace.openTerminal(await openTerminal(project.id));
    } catch (error) {
      setTerminalProblem(errText(error));
    } finally {
      setCreating(false);
    }
  };
  const addBrowser = async (address?: string) => {
    if (creatingBrowser) return;
    setCreatingBrowser(true);
    setBrowserProblem("");
    try {
      await workspace.openAddress(project.id, address);
    } catch {
      setBrowserProblem(
        t(
          "无法打开浏览器标签页。",
          "Could not open a browser tab.",
          "無法開啟瀏覽器分頁。",
        ),
      );
    } finally {
      setCreatingBrowser(false);
    }
  };
  useLayoutEffect(() => {
    const panel = container.current;
    if (!panel) return;
    if (!open) {
      wasSuspended.current = suspended;
      const fromPanel = panel.contains(document.activeElement);
      if (panel.open) panel.close();
      if (wasVisible.current) returnTo(fromPanel);
      wasVisible.current = false;
      wasExpanded.current = false;
      return;
    }
    // Automatic width restoration is not a new user activation. Keep focus
    // in the composer/settings/approval the user chose while this was hidden.
    const restoring = wasSuspended.current && !narrow;
    wasSuspended.current = false;
    const change = !panel.open || panel.matches(":modal") !== modal;
    if (change) {
      if (panel.open) panel.close();
      if (modal) panel.showModal();
      // Nonmodal split is already owned by the workbench. Do not invoke the
      // dialog's automatic focus algorithm while a tool preserves the composer.
      else if (workspace.passive || restoring) panel.open = true;
      else panel.show();
    }
    const exiting = wasExpanded.current && !workspace.expanded;
    if (
      !drawerOpen &&
      (change ||
        wasExpanded.current !== workspace.expanded ||
        lastTab.current !== workspace.active ||
        lastActivation.current !== workspace.activation)
    ) {
      const selected = panel.querySelector<HTMLElement>(
        exiting
          ? ".right-workspace-expand"
          : '[role="tab"][aria-selected="true"]',
      );
      if (!restoring && (!workspace.passive || exiting))
        selected?.focus({ preventScroll: true });
      // Scroll the selected tab as a unit so its close button isn't clipped
      // by the horizontal rail when a second terminal opens in split view.
      selected
        ?.closest(".right-workspace-tab")
        ?.scrollIntoView({ block: "nearest", inline: "nearest" });
    }
    wasExpanded.current = workspace.expanded;
    lastTab.current = workspace.active;
    lastActivation.current = workspace.activation;
    wasVisible.current = true;
  }, [
    open,
    suspended,
    narrow,
    modal,
    drawerOpen,
    returnTo,
    workspace.active,
    workspace.activation,
    workspace.passive,
    workspace.expanded,
  ]);
  // Keep the tab until native close succeeds; an error leaves it visible.
  const closeTab = async (page: Page) => {
    if (page.kind === "terminal") {
      if (closing.current.has(page.id)) return;
      closing.current.add(page.id);
      setTerminalProblem("");
      try {
        await closeTerminal(page.terminal);
      } catch (error) {
        setTerminalProblem(errText(error));
        return;
      } finally {
        closing.current.delete(page.id);
      }
    } else if (page.kind === "browser" || page.kind === "local_page") {
      if (closing.current.has(page.id)) return;
      closing.current.add(page.id);
      setBrowserProblem("");
      try {
        if (page.kind === "browser") await closeBrowser(page.browser);
        else await closeLocalPage(page.localPage);
      } catch {
        setBrowserProblem(
          t(
            "无法关闭浏览器标签页。",
            "Could not close the browser tab.",
            "無法關閉瀏覽器分頁。",
          ),
        );
        return;
      } finally {
        closing.current.delete(page.id);
      }
    }
    workspace.closePage(page.id);
    // Last-tab closure stays on the return-to-chat path. If the removed
    // button lost focus, recover onto the selected tab, but don't steal
    // focus somebody has since placed in an adjacent terminal.
    requestAnimationFrame(() => {
      const panel = container.current;
      if (panel?.open && document.activeElement === document.body)
        panel
          .querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')
          ?.focus({ preventScroll: true });
    });
  };
  const title = (p: Page) =>
    p.kind === "home"
      ? t("新标签页", "New tab", "新分頁")
      : p.kind === "changes"
        ? t("更改", "Changes", "變更")
        : p.kind === "files"
          ? t("文件", "Files", "檔案")
          : p.kind === "file"
            ? fileName(p.path)
            : p.kind === "external_file"
              ? p.snapshot.name
              : p.kind === "terminal"
                ? t("终端", "Terminal", "終端機") + " " + p.number
                : p.kind === "browser"
                  ? t("浏览器", "Browser", "瀏覽器") + " " + p.number
                  : p.kind === "local_page"
                    ? p.localPage.state.title
                    : t("本轮改动", "Turn changes", "本輪變更");
  const handleSwitch = (
    e: React.KeyboardEvent<HTMLButtonElement>,
    current: number,
  ) => {
    const n = workspace.items.length;
    const next =
      e.key === "ArrowRight"
        ? (current + 1) % n
        : e.key === "ArrowLeft"
          ? (current + n - 1) % n
          : e.key === "Home"
            ? 0
            : e.key === "End"
              ? n - 1
              : -1;
    if (next < 0) return;
    e.preventDefault();
    workspace.select(workspace.items[next].id);
    container.current
      ?.querySelectorAll<HTMLButtonElement>('[role="tab"]')
      [next]?.focus({ preventScroll: true });
  };
  return (
    <PersistentDialogSurface
      ref={container}
      className="right-workspace m-0 min-h-0 min-w-0 overflow-hidden rounded-none border-0 border-s border-solid border-workbench-rule bg-workbench-conversation p-0 text-workbench-text shadow-none [&:not([open])]:hidden open:flex open:flex-col [&:not(:modal)]:relative [&:not(:modal)]:col-[-2/-1] [&:not(:modal)]:row-start-1 [&:not(:modal)]:h-full [&:not(:modal)]:w-full [&:not(:modal)]:max-h-none [&:not(:modal)]:max-w-none [&:modal]:inset-[0_0_0_auto] [&:modal]:h-full [&:modal]:w-[min(100%,640px)] [&:modal]:max-h-full [&:modal]:max-w-full backdrop:bg-scrim data-expanded:border-s-0 [@media(width>750px)]:[.app.nav-on_&[data-expanded=true]]:border-s"
      aria-label={t("右侧工作区", "Right workspace", "右側工作區")}
      data-testid="right-workspace"
      data-expanded={open && workspace.expanded ? true : undefined}
      inert={drawerOpen && workspace.expanded}
      onCancel={(e) => {
        e.preventDefault();
        close();
      }}
      onClick={(e) => {
        if (!modal || e.target !== e.currentTarget) return;
        const r = e.currentTarget.getBoundingClientRect();
        if (
          e.clientX < r.left ||
          e.clientX >= r.right ||
          e.clientY < r.top ||
          e.clientY >= r.bottom
        )
          close();
      }}
    >
      <header className="right-workspace-bar flex h-[var(--ui-titlebar-height)] min-w-0 shrink-0 items-center gap-[3px] border-0 border-b border-solid border-workbench-rule px-[9px] py-1.5 [[data-expanded=true]_&]:h-[52px] [[data-expanded=true]_&]:gap-2 [[data-expanded=true]_&]:px-4 [:root:not([data-cba-window-chrome=inline])_.app:not(.nav-on)_.right-workspace[data-expanded=true]_&]:ps-[51px] [@media(max-width:750px)]:[:root:not([data-cba-window-chrome=inline])_.app.nav-on_.right-workspace[data-expanded=true]_&]:ps-[51px]">
        {workspace.expanded && (
          <div className="right-workspace-breadcrumb flex min-w-0 max-w-[min(32%,36ch)] flex-[0_2_auto] items-center gap-2 text-workbench-muted [&>h1]:m-0 [&>h1]:min-w-0 [&>h1]:truncate [&>h1]:text-base [&>h1]:font-semibold [&>h1]:text-workbench-text [&>svg]:shrink-0">
            <h1
              title={conversationTitle}
              data-testid="right-workspace-conversation-title"
            >
              {conversationTitle}
            </h1>
            <ChevronRight aria-hidden="true" size={14} />
          </div>
        )}
        <div
          className="right-workspace-tablist flex min-w-0 gap-1 overflow-x-auto [scrollbar-width:thin]"
          role="tablist"
          aria-label={t("工作区标签页", "Workspace tabs", "工作區分頁")}
        >
          {workspace.items.map((p, i) => (
            <div
              className="right-workspace-tab flex min-w-[100px] max-w-[225px] flex-[0_1_auto] items-center rounded-lg bg-transparent data-[selected=true]:bg-workbench-hover [[data-expanded=true]_&]:min-w-[clamp(104px,16vw,230px)] [[data-expanded=true]_&]:max-w-[240px]"
              key={p.id}
              data-selected={workspace.active === p.id}
            >
              <Button
                variant="ghost"
                className="h-[31px] min-w-0 flex-1 justify-start gap-[7px] py-[5px] pr-1.5 pl-2.5 text-left text-xs font-normal text-workbench-text [&>svg]:shrink-0 [&>span]:truncate focus-visible:ring-inset"
                type="button"
                role="tab"
                data-workspace-tab-id={p.tabId ?? p.id}
                id={id + "-tab-" + i}
                aria-controls={id + "-panel-" + i}
                aria-selected={workspace.active === p.id}
                tabIndex={workspace.active === p.id ? 0 : -1}
                onClick={() => workspace.select(p.id)}
                onKeyDown={(e) => handleSwitch(e, i)}
                title={p.kind === "file" ? p.path : title(p)}
              >
                {(() => {
                  const TabIcon = tabIcon[p.kind];
                  return <TabIcon size={14} aria-hidden="true" />;
                })()}
                <span>
                  {p.kind === "external_file" || p.kind === "local_page" ? (
                    <bdi>{title(p)}</bdi>
                  ) : (
                    title(p)
                  )}
                </span>
              </Button>
              {p.kind === "terminal" ? (
                <TerminalCloseButton
                  terminal={p.terminal}
                  label={title(p)}
                  onClose={() => void closeTab(p)}
                />
              ) : (
                <WorkspaceIcon
                  icon={X}
                  label={
                    t("关闭此标签页", "Close this tab", "關閉此分頁") +
                    ": " +
                    title(p)
                  }
                  onClick={() => void closeTab(p)}
                />
              )}
            </div>
          ))}
        </div>
        <WorkspaceIcon
          icon={Plus}
          test="workspace-add-tab"
          label={t("新标签页", "New tab", "新分頁")}
          onClick={workspace.openHome}
        />
        <div className="right-workspace-actions ms-auto flex shrink-0 items-center gap-1">
          {workspace.expanded ? (
            <Button
              type="button"
              variant="ghost"
              className="right-workspace-exit min-h-8 gap-1.5 rounded-full bg-workbench-hover px-[11px] text-xs font-normal text-workbench-icon hover:bg-workbench-selected"
              aria-keyshortcuts="Escape"
              onClick={() => workspace.setExpanded(false)}
            >
              <Minimize aria-hidden="true" size={15} />
              {t("退出全屏视图", "Exit full-screen view", "退出全螢幕檢視")}
            </Button>
          ) : (
            <>
              <Button
                type="button"
                variant="ghost"
                className={cn(railIcon, "right-workspace-expand")}
                aria-label={t("扩大工作区", "Expand workspace", "擴大工作區")}
                title={t("扩大工作区", "Expand workspace", "擴大工作區")}
                onClick={() => workspace.setExpanded(true)}
              >
                <Maximize aria-hidden="true" size={15} />
              </Button>
              <WorkspaceIcon
                icon={PanelRightClose}
                label={
                  workspace.active === changes.id
                    ? t("关闭审阅", "Close review", "關閉審閱")
                    : t(
                        "关闭右侧工作区",
                        "Close right workspace",
                        "關閉右側工作區",
                      )
                }
                onClick={close}
              />
            </>
          )}
        </div>
      </header>
      {backgroundBrowserActivity}
      {terminalProblem && (
        <div className={problem} role="alert">
          {t("终端操作失败", "Terminal action failed", "終端機操作失敗")} ·{" "}
          {terminalProblem}
          <WorkspaceIcon
            icon={X}
            label={t("关闭提示", "Dismiss error", "關閉提示")}
            onClick={() => setTerminalProblem("")}
          />
        </div>
      )}
      {browserProblem && (
        <div className={problem} role="alert">
          {browserProblem}
          <WorkspaceIcon
            icon={X}
            label={t("关闭提示", "Dismiss error", "關閉提示")}
            onClick={() => setBrowserProblem("")}
          />
        </div>
      )}
      {(modal || workspace.expanded) && awaitingApproval && (
        <Button
          type="button"
          variant="ghost"
          className="right-workspace-approval-link h-auto rounded-none border-0 border-b border-solid border-warn-edge bg-warn-tint px-3 py-2 text-left text-warn justify-start hover:bg-warn-tint"
          onClick={close}
        >
          {t(
            "当前对话等待审批 · 返回对话",
            "Conversation awaits approval · Return to chat",
            "目前對話等待審批 · 返回對話",
          )}
        </Button>
      )}
      {workspace.items.map((p, i) => (
        <section
          role="tabpanel"
          id={id + "-panel-" + i}
          aria-labelledby={id + "-tab-" + i}
          className="right-workspace-page min-h-0 min-w-0 flex-1 overflow-auto overscroll-contain [&[hidden]]:hidden"
          hidden={workspace.active !== p.id}
          key={p.id}
        >
          {p.kind === "home" ? (
            <WorkspaceHome
              searchProject={
                open && workspace.active === p.id && !drawerOpen
                  ? project.id
                  : ""
              }
              onFiles={workspace.openFiles}
              onFile={workspace.openFile}
              onTerminal={() => void addTerminal()}
              creatingTerminal={creating}
              onBrowser={(address) => void addBrowser(address)}
              creatingBrowser={creatingBrowser}
            />
          ) : p.kind === "files" ? (
            open &&
            workspace.active === p.id && (
              <WorkspaceTree
                project={project}
                expanded={workspace.expandedFolders}
                toggleFolder={workspace.toggleFolder}
                openFile={workspace.openFile}
              />
            )
          ) : p.kind === "file" ? (
            <WorkspaceFileView
              path={p.path}
              onContent={(state, problem) =>
                workspace.reportContent(p.id, state, problem)
              }
              jump={p.jump}
              project={project}
              active={open && workspace.active === p.id && !drawerOpen}
              expanded={workspace.expandedFolders}
              toggleFolder={workspace.toggleFolder}
              openFile={workspace.openFile}
              wideTree={workspace.fileTreeOpen}
              toggleWideTree={workspace.toggleFileTree}
            />
          ) : p.kind === "external_file" ? (
            <WorkspaceExternalFileView
              key={p.id + ":" + (p.snapshotRevision ?? 0)}
              snapshot={p.snapshot}
              jump={p.jump}
              active={open && workspace.active === p.id && !drawerOpen}
              onContent={(state, problem) =>
                workspace.reportContent(p.id, state, problem)
              }
            />
          ) : p.kind === "changes" ? (
            <ReviewPane
              project={project}
              active={open && workspace.active === p.id}
              position={workspace.memory!}
              onContent={(state, problem) =>
                workspace.reportContent(p.id, state, problem)
              }
              onNote={feedback}
            />
          ) : p.kind === "terminal" ? (
            <TerminalPane
              terminal={p.terminal}
              active={open && workspace.active === p.id}
            />
          ) : p.kind === "local_page" ? (
            <LocalPagePreview
              page={p.localPage}
              active={open && workspace.active === p.id && !drawerOpen}
              onState={(state) => workspace.reportLocalPage(p.id, state)}
            />
          ) : p.kind === "browser" ? (
            <BrowserPreview
              browser={p.browser}
              annotationDelivery={annotationDelivery}
              active={open && workspace.active === p.id && !drawerOpen}
              activity={
                workspace.active === p.id ? browserPreviewActivity : undefined
              }
              onEscape={
                workspace.expanded
                  ? () => workspace.setExpanded(false)
                  : modal
                    ? close
                    : undefined
              }
            />
          ) : (
            <StaticTurnDiff report={p} />
          )}
        </section>
      ))}
    </PersistentDialogSurface>
  );
}

function WorkspaceIcon({
  icon: Glyph,
  label,
  test,
  onClick,
}: {
  icon: typeof X;
  label: string;
  test?: string;
  onClick: () => void;
}) {
  return (
    <IconButton
      className={railIcon}
      aria-label={label}
      title={label}
      data-testid={test}
      onClick={onClick}
    >
      <Glyph size={15} aria-hidden="true" />
    </IconButton>
  );
}

function TerminalCloseButton({
  terminal,
  label,
  onClose,
}: {
  terminal: TerminalTab;
  label: string;
  onClose: () => void;
}) {
  const t = useI18n();
  const status = useSyncExternalStore(terminal.subscribe, terminal.snapshot);
  const action =
    t("关闭此标签页", "Close this tab", "關閉此分頁") + ": " + label;
  const effect =
    status.kind === "exited"
      ? ""
      : t(
          "（会停止此终端内运行的程序）",
          " (stops programs running in this terminal)",
          "（會停止在此終端機執行的程式）",
        );
  return <WorkspaceIcon icon={X} label={action + effect} onClick={onClose} />;
}

function WorkspaceHome({
  searchProject,
  onFiles,
  onFile,
  onTerminal,
  creatingTerminal,
  onBrowser,
  creatingBrowser,
}: {
  searchProject: string;
  onFiles: () => void;
  onFile: (path: string, line?: number) => void;
  onTerminal: () => void;
  creatingTerminal: boolean;
  onBrowser: (address?: string) => void;
  creatingBrowser: boolean;
}) {
  const t = useI18n();
  const [query, change] = useState("");
  const [choice, setChoice] = useState<string>();
  const results = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (choice)
      results.current
        ?.querySelector("[data-picked]")
        ?.scrollIntoView({ block: "nearest" });
  }, [choice]);
  const address = workspaceHomeAddress(query);
  const explicit =
    query.trim().toLowerCase().startsWith("https://") ||
    query.trim().toLowerCase().startsWith("http://");
  // A line suffix is only a file intent. Explicit URLs keep the existing
  // address route (including local ports); Windows drives are not relative.
  const fileLine = explicit
    ? undefined
    : /^([^:]+):([^:]*)$/.exec(query.trim());
  const linePath = fileLine?.[1].replaceAll("\\", "/");
  const lineValue = Number(fileLine?.[2]);
  const line =
    fileLine &&
    /^\d+$/.test(fileLine[2]) &&
    Number.isSafeInteger(lineValue) &&
    lineValue > 0
      ? lineValue
      : undefined;
  const invalidLine = !!fileLine && line === undefined;
  const search = useWorkspaceFileSearch(
    searchProject,
    searchProject && !explicit && !invalidLine ? (linePath ?? query) : "",
  );
  const files = search?.list?.items ?? [];
  const siteOption = address ? "web:" + address : undefined;
  const openFile = (path: string) => onFile(path, line);
  const implicitLineFile =
    linePath &&
    files.find(
      (item) => item.path.normalize("NFC") === linePath.normalize("NFC"),
    );
  const uniqueLineFile =
    linePath &&
    !search?.list?.limited &&
    files.length === 1 &&
    fileName(files[0].path).normalize("NFC") === linePath.normalize("NFC")
      ? files[0]
      : undefined;
  const exactRelativePath =
    linePath?.includes("/") &&
    linePath.split("/").every((part) => part && part !== "." && part !== "..")
      ? linePath
      : undefined;
  const options = files.map((item) => item.path);
  if (siteOption) options.push(siteOption);
  const label = t(
    "查找文件、路径:行号或网址",
    "Find files, path:line, or a URL",
    "尋找檔案、路徑:行號或網址",
  );
  const openSite = () => {
    if (address && !creatingBrowser) onBrowser(address);
  };
  const submit = () => {
    if (explicit) openSite();
    else if (choice && choice === siteOption) openSite();
    else if (choice && files.some((item) => item.path === choice))
      openFile(choice);
    else if (linePath && !invalidLine) {
      if (implicitLineFile) openFile(implicitLineFile.path);
      else if (exactRelativePath) openFile(exactRelativePath);
      else if (uniqueLineFile) openFile(uniqueLineFile.path);
    } else if (!invalidLine && !choice && files.length) openFile(files[0].path);
  };
  return (
    <div className="right-workspace-home flex min-h-full items-start px-[clamp(18px,5%,38px)] pt-[clamp(45px,22vh,200px)] pb-7 [[data-expanded=true]_&]:pt-[clamp(40px,19.5vh,180px)]">
      <div className="right-workspace-launch mx-auto w-[min(100%,630px)] [[data-expanded=true]_&]:w-[min(100%,576px)]">
        <form
          onSubmit={(event) => {
            event.preventDefault();
            submit();
          }}
          onKeyDown={(e) => {
            if (
              e.key === "Escape" &&
              query &&
              !e.nativeEvent.isComposing &&
              e.keyCode !== 229
            ) {
              e.preventDefault();
              e.stopPropagation();
              change("");
              setChoice(undefined);
            }
          }}
        >
          <label className="right-workspace-address flex h-[46px] w-full items-center gap-[9px] rounded-full border border-solid border-workbench-rule px-[15px] text-workbench-muted shadow-composer focus-within:border-workbench-focus">
            <Search aria-hidden="true" size={15} />
            <Input
              className="h-auto min-w-0 flex-1 border-0 bg-transparent p-0 text-sm text-workbench-text focus-visible:ring-0 focus-visible:ring-offset-0"
              data-testid="workspace-home-input"
              type="text"
              value={query}
              aria-label={label}
              placeholder={label}
              maxLength={8192}
              spellCheck={false}
              autoComplete="off"
              onChange={(e) => {
                change(e.target.value);
                setChoice(undefined);
              }}
              onKeyDown={(e) => {
                if (e.nativeEvent.isComposing || e.keyCode === 229) {
                  if (e.key === "Enter") e.preventDefault();
                  return;
                }
                if (
                  options.length &&
                  (e.key === "ArrowDown" || e.key === "ArrowUp")
                ) {
                  e.preventDefault();
                  const step = e.key === "ArrowDown" ? 1 : -1;
                  const i = choice ? options.indexOf(choice) : -1;
                  setChoice(
                    options[
                      i < 0
                        ? step > 0
                          ? 0
                          : options.length - 1
                        : (i + step + options.length) % options.length
                    ],
                  );
                }
              }}
            />
          </label>
          {!!query.trim() && (
            <div
              className="workspace-home-results max-h-[220px] overflow-y-auto p-[5px] [&>small]:block [&>small]:p-[7px] [&>small]:text-xs [&>small]:text-workbench-muted"
              ref={results}
            >
              <span role="status" className="workspace-file-announcer sr-only">
                {choice && choice === siteOption
                  ? t("打开网页", "Open website", "開啟網頁") + ": " + address
                  : choice}
              </span>
              {files.map((item) => (
                <FileResult
                  key={item.path}
                  path={item.path}
                  open={openFile}
                  line={line}
                  picked={item.path === choice}
                />
              ))}
              {address && (
                <Button
                  type="button"
                  variant="ghost"
                  className="right-workspace-address-result mt-2 flex h-auto w-full justify-start gap-2 p-1.5 text-left text-sm font-normal hover:bg-workbench-hover data-[picked]:bg-workbench-hover [&>svg]:shrink-0 [&>span]:min-w-0 [&>span]:flex-1 [&_bdi]:block [&_bdi]:truncate [&_bdi]:text-xs [&_bdi]:text-workbench-muted"
                  data-picked={
                    (!!siteOption && choice === siteOption) || undefined
                  }
                  disabled={creatingBrowser}
                  title={address}
                  onClick={openSite}
                >
                  <Globe aria-hidden="true" size={15} />
                  <span>
                    {t("打开网页", "Open website", "開啟網頁")}
                    <bdi>{address}</bdi>
                  </span>
                </Button>
              )}
              {explicit ? (
                !address && (
                  <small role="status">
                    {t(
                      "请输入有效网址。",
                      "Enter a valid address.",
                      "請輸入有效網址。",
                    )}
                  </small>
                )
              ) : invalidLine ? (
                <small role="status">
                  {t(
                    "行号必须是从 1 开始的整数。",
                    "Enter a whole line number starting at 1.",
                    "行號必須是從 1 開始的整數。",
                  )}
                </small>
              ) : search?.error && !exactRelativePath ? (
                <small role="status">
                  {t(
                    "无法查找文件，可以打开文件目录。",
                    "File search is unavailable. Open Files to browse.",
                    "無法尋找檔案，可開啟檔案目錄。",
                  )}
                </small>
              ) : linePath &&
                !implicitLineFile &&
                !uniqueLineFile &&
                files.length > 0 &&
                !exactRelativePath ? (
                <small role="status">
                  {t(
                    "请选中要定位的文件。",
                    "Choose which file to go to.",
                    "請選取要定位的檔案。",
                  )}
                </small>
              ) : exactRelativePath ? (
                !files.length && (
                  <small role="status">
                    {t(
                      "按 Enter 尝试打开此相对路径。",
                      "Press Enter to open this relative path.",
                      "按 Enter 嘗試開啟此相對路徑。",
                    )}
                  </small>
                )
              ) : !search && !address ? (
                <small role="status">
                  {t("正在查找文件…", "Finding files…", "正在尋找檔案…")}
                </small>
              ) : (
                !address &&
                !files.length && (
                  <small role="status">
                    {t("没有匹配的文件", "No matching files", "沒有符合的檔案")}
                  </small>
                )
              )}
              {search?.list?.limited && (
                <small role="status">
                  {t(
                    "只显示部分结果。可缩小范围，或直接浏览目录。",
                    "Partial results. Refine the search or browse the folders.",
                    "只顯示部分結果。可縮小範圍，或直接瀏覽資料夾。",
                  )}
                </small>
              )}
            </div>
          )}
        </form>
        <h2 className="mt-8 mb-3.5 text-sm font-medium text-workbench-muted">
          {t("打开", "Open", "開啟")}
        </h2>
        <div className="right-workspace-launches grid grid-cols-3 gap-2">
          <Button
            type="button"
            onClick={onFiles}
            variant="ghost"
            className={launch}
          >
            <Folder aria-hidden="true" size={16} />
            {t("文件", "Files", "檔案")}
          </Button>
          <Button
            variant="ghost"
            className={launch}
            type="button"
            disabled={creatingTerminal}
            onClick={onTerminal}
          >
            <Terminal aria-hidden="true" size={16} />
            {t("终端", "Terminal", "終端機")}
          </Button>
          <Button
            variant="ghost"
            className={launch}
            type="button"
            disabled={creatingBrowser}
            onClick={() => onBrowser()}
          >
            <Globe aria-hidden="true" size={16} />
            {t("浏览器", "Browser", "瀏覽器")}
          </Button>
        </div>
      </div>
    </div>
  );
}
