import {
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import type { Project, Review } from "../shared";
import { useI18n } from "./i18n";
import { IB, Icon } from "./parts";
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
import { StaticTurnDiff, type TurnReview } from "./TurnReview";
import "./right-workspace.css";

type Page =
  | { id: string; kind: "home" }
  | { id: string; kind: "changes" }
  | { id: string; kind: "terminal"; terminal: TerminalTab; number: number }
  | { id: string; kind: "browser"; browser: BrowserTab; number: number }
  | TurnReview;
type Tabs = {
  items: Page[];
  active?: string;
  expanded: boolean;
  activation: number;
  terminalNumber: number;
  browserNumber: number;
};
const home = { id: "home", kind: "home" } as const;
const changes = { id: "changes", kind: "changes" } as const;
const initial: Tabs = {
  items: [],
  expanded: false,
  activation: 0,
  terminalNumber: 0,
  browserNumber: 0,
};

export function useRightWorkspace(scope: string) {
  const [all, setAll] = useState<Record<string, Tabs>>({});
  const current = all[scope] ?? initial;
  const memories = useRef(new Map<string, ReviewPosition>());
  function update(fn: (old: Tabs) => Tabs) {
    if (scope)
      setAll((states) => ({
        ...states,
        [scope]: fn(states[scope] ?? initial),
      }));
  }
  function open(page: Page) {
    update((old) => {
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
      return {
        ...old,
        items: same ? old.items : [...old.items, page],
        active: same?.id ?? page.id,
        activation: old.activation + 1,
      };
    });
  }
  function closePage(id: string) {
    update((old) => {
      const i = old.items.findIndex((t) => t.id === id);
      const items = old.items.filter((t) => t.id !== id);
      if (!items.length)
        return {
          ...initial,
          terminalNumber: old.terminalNumber,
          browserNumber: old.browserNumber,
        };
      return {
        ...old,
        items,
        active:
          old.active === id
            ? items[Math.min(i, items.length - 1)].id
            : old.active,
      };
    });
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
    ensureHome: () =>
      update((old) =>
        old.items.length ? old : { ...old, items: [home], active: home.id },
      ),
    openHome: () => open(home),
    openChanges: () => open(changes),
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
          activation: old.activation + 1,
        };
      }),
    openBrowser: (browser: BrowserTab) =>
      update((old) => {
        const number = old.browserNumber + 1;
        return {
          ...old,
          items: [
            ...old.items,
            { id: browser.id, kind: "browser", browser, number },
          ],
          browserNumber: number,
          active: browser.id,
          activation: old.activation + 1,
        };
      }),
    select: (id: string) => update((old) => ({ ...old, active: id })),
    forgetProject: (id: string) => {
      forgetTerminalsForProject(id);
      forgetBrowsersForProject(id);
      const prefix = JSON.stringify([id]).slice(0, -1) + ",";
      setAll((states) =>
        Object.fromEntries(
          Object.entries(states).filter(([key]) => !key.startsWith(prefix)),
        ),
      );
      for (const key of memories.current.keys())
        if (key.startsWith(prefix)) memories.current.delete(key);
    },
    closePage,
    setExpanded: (expanded: boolean) => update((old) => ({ ...old, expanded })),
  };
}

export function RightWorkspace({
  workspace,
  project,
  open,
  modal,
  drawerOpen,
  conversationTitle,
  close,
  returnTo,
  feedback,
  awaitingApproval,
}: {
  workspace: ReturnType<typeof useRightWorkspace>;
  project: Project;
  open: boolean;
  modal: boolean;
  drawerOpen: boolean;
  conversationTitle: string;
  close: () => void;
  returnTo: (fromPanel: boolean) => void;
  feedback?: (text: string) => boolean;
  awaitingApproval: boolean;
}) {
  const t = useI18n();
  const container = useRef<HTMLDialogElement>(null);
  const wasVisible = useRef(false);
  const lastTab = useRef<string | undefined>(undefined);
  const wasExpanded = useRef(false);
  const lastActivation = useRef(-1);
  const id = useId();
  const [pick, setPick] = useState<{ path: string }>();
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
  const addBrowser = async () => {
    if (creatingBrowser) return;
    setCreatingBrowser(true);
    setBrowserProblem("");
    try {
      workspace.openBrowser(await openBrowser(project.id));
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
      const fromPanel = panel.contains(document.activeElement);
      if (panel.open) panel.close();
      if (wasVisible.current) returnTo(fromPanel);
      wasVisible.current = false;
      wasExpanded.current = false;
      return;
    }
    const change = !panel.open || panel.matches(":modal") !== modal;
    if (change) {
      if (panel.open) panel.close();
      if (modal) panel.showModal();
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
    modal,
    drawerOpen,
    returnTo,
    workspace.active,
    workspace.activation,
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
    } else if (page.kind === "browser") {
      if (closing.current.has(page.id)) return;
      closing.current.add(page.id);
      setBrowserProblem("");
      try {
        await closeBrowser(page.browser);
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
        : p.kind === "terminal"
          ? t("终端", "Terminal", "終端機") + " " + p.number
          : p.kind === "browser"
            ? t("浏览器", "Browser", "瀏覽器") + " " + p.number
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
    <dialog
      ref={container}
      className="right-workspace"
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
      <header className="right-workspace-bar">
        {workspace.expanded && (
          <div className="right-workspace-breadcrumb">
            <h1
              title={conversationTitle}
              data-testid="right-workspace-conversation-title"
            >
              {conversationTitle}
            </h1>
            <Icon n="right" size={14} />
          </div>
        )}
        <div
          className="right-workspace-tablist"
          role="tablist"
          aria-label={t("工作区标签页", "Workspace tabs", "工作區分頁")}
        >
          {workspace.items.map((p, i) => (
            <div
              className="right-workspace-tab"
              key={p.id}
              data-selected={workspace.active === p.id}
            >
              <button
                type="button"
                role="tab"
                id={id + "-tab-" + i}
                aria-controls={id + "-panel-" + i}
                aria-selected={workspace.active === p.id}
                tabIndex={workspace.active === p.id ? 0 : -1}
                onClick={() => workspace.select(p.id)}
                onKeyDown={(e) => handleSwitch(e, i)}
                title={title(p)}
              >
                <Icon
                  n={
                    p.kind === "home"
                      ? "plus"
                      : p.kind === "terminal"
                        ? "terminal"
                        : p.kind === "browser"
                          ? "globe"
                          : "diff"
                  }
                  size={14}
                />
                <span>{title(p)}</span>
              </button>
              {p.kind === "terminal" ? (
                <TerminalCloseButton
                  terminal={p.terminal}
                  label={title(p)}
                  onClose={() => void closeTab(p)}
                />
              ) : (
                <IB
                  n="close"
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
        <IB
          n="plus"
          test="workspace-add-tab"
          label={t("新标签页", "New tab", "新分頁")}
          onClick={workspace.openHome}
        />
        <div className="right-workspace-actions">
          {workspace.expanded ? (
            <button
              type="button"
              className="right-workspace-exit"
              aria-keyshortcuts="Escape"
              onClick={() => workspace.setExpanded(false)}
            >
              <Icon n="collapse" size={15} />
              {t("退出全屏视图", "Exit full-screen view", "退出全螢幕檢視")}
            </button>
          ) : (
            <>
              <button
                type="button"
                className="ib right-workspace-expand"
                aria-label={t("扩大工作区", "Expand workspace", "擴大工作區")}
                title={t("扩大工作区", "Expand workspace", "擴大工作區")}
                onClick={() => workspace.setExpanded(true)}
              >
                <Icon n="expand" size={15} />
              </button>
              <IB
                n="right-side"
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
      {terminalProblem && (
        <div className="right-workspace-terminal-problem" role="alert">
          {t("终端操作失败", "Terminal action failed", "終端機操作失敗")} ·{" "}
          {terminalProblem}
          <IB
            n="close"
            label={t("关闭提示", "Dismiss error", "關閉提示")}
            onClick={() => setTerminalProblem("")}
          />
        </div>
      )}
      {browserProblem && (
        <div className="right-workspace-terminal-problem" role="alert">
          {browserProblem}
          <IB
            n="close"
            label={t("关闭提示", "Dismiss error", "關閉提示")}
            onClick={() => setBrowserProblem("")}
          />
        </div>
      )}
      {(modal || workspace.expanded) && awaitingApproval && (
        <button
          type="button"
          className="right-workspace-approval-link"
          onClick={close}
        >
          {t(
            "当前对话等待审批 · 返回对话",
            "Conversation awaits approval · Return to chat",
            "目前對話等待審批 · 返回對話",
          )}
        </button>
      )}
      {workspace.items.map((p, i) => (
        <section
          role="tabpanel"
          id={id + "-panel-" + i}
          aria-labelledby={id + "-tab-" + i}
          className="right-workspace-page"
          hidden={workspace.active !== p.id}
          key={p.id}
        >
          {p.kind === "home" ? (
            <WorkspaceHome
              project={project.id}
              active={open && workspace.active === p.id}
              onTerminal={() => void addTerminal()}
              creatingTerminal={creating}
              onBrowser={() => void addBrowser()}
              creatingBrowser={creatingBrowser}
              onChanges={(path) => {
                if (path) setPick({ path });
                workspace.openChanges();
              }}
            />
          ) : p.kind === "changes" ? (
            <ReviewPane
              project={project}
              selectedTarget={pick}
              onSelectedTarget={() => setPick(undefined)}
              active={open && workspace.active === p.id}
              position={workspace.memory!}
              onNote={feedback}
            />
          ) : p.kind === "terminal" ? (
            <TerminalPane
              terminal={p.terminal}
              active={open && workspace.active === p.id}
            />
          ) : p.kind === "browser" ? (
            <BrowserPreview
              browser={p.browser}
              active={open && workspace.active === p.id && !drawerOpen}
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
    </dialog>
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
  return <IB n="close" label={action + effect} onClick={onClose} />;
}

function WorkspaceHome({
  project,
  active,
  onChanges,
  onTerminal,
  creatingTerminal,
  onBrowser,
  creatingBrowser,
}: {
  project: string;
  active: boolean;
  onChanges: (path?: string) => void;
  onTerminal: () => void;
  creatingTerminal: boolean;
  onBrowser: () => void;
  creatingBrowser: boolean;
}) {
  const t = useI18n();
  const [query, change] = useState("");
  const [result, setResult] = useState<Review>();
  const [failure, setFailure] = useState("");
  const term = query.trim().toLowerCase();
  useEffect(() => {
    if (!active || !term || result) return;
    let current = true;
    const task = setTimeout(() => {
      void window.cba.reviewFiles(project).then(
        (value) => {
          if (current) setResult(value);
        },
        (e) => {
          if (current) setFailure(errText(e));
        },
      );
    }, 160);
    return () => {
      current = false;
      clearTimeout(task);
    };
  }, [active, project, term, result]);
  const matches =
    result?.files
      .filter((file) => file.path.toLowerCase().includes(term))
      .slice(0, 12) ?? [];
  return (
    <div className="right-workspace-home">
      <div className="right-workspace-launch">
        <label className="right-workspace-search">
          <Icon n="search" size={15} />
          <input
            type="search"
            value={query}
            aria-label={t("查找改动文件", "Find changed files", "尋找變更檔案")}
            placeholder={t(
              "查找改动文件",
              "Find changed files",
              "尋找變更檔案",
            )}
            onChange={(e) => {
              setFailure("");
              change(e.target.value);
            }}
          />
        </label>
        {term ? (
          <div className="right-workspace-results">
            {failure ? (
              <p role="alert">{failure}</p>
            ) : !result ? (
              <p role="status">
                {t("正在读取更改…", "Loading changes…", "正在讀取變更…")}
              </p>
            ) : !matches.length ? (
              <p>
                {t(
                  "没有匹配的改动文件",
                  "No matching changed files",
                  "沒有相符的變更檔案",
                )}
              </p>
            ) : (
              matches.map((file) => (
                <button
                  type="button"
                  key={file.path}
                  title={file.path}
                  onClick={() => onChanges(file.path)}
                >
                  <Icon n="file" size={15} />
                  <bdi>{file.path}</bdi>
                </button>
              ))
            )}
          </div>
        ) : null}
        <h2>{t("打开", "Open", "開啟")}</h2>
        <div className="right-workspace-launches">
          <button type="button" onClick={() => onChanges()}>
            <Icon n="diff" size={16} />
            {t("更改", "Changes", "變更")}
          </button>
          <button
            type="button"
            disabled={creatingTerminal}
            onClick={onTerminal}
          >
            <Icon n="terminal" size={16} />
            {t("终端", "Terminal", "終端機")}
          </button>
          <button type="button" disabled={creatingBrowser} onClick={onBrowser}>
            <Icon n="globe" size={16} />
            {t("浏览器", "Browser", "瀏覽器")}
          </button>
        </div>
      </div>
    </div>
  );
}
