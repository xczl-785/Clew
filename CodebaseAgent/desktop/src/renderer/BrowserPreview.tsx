import {
  type ReactNode,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import type {
  BrowserControlStatus,
  BrowserPreviewEvent,
  BrowserPreviewState,
} from "../shared";
import { useI18n } from "./i18n";
import { IB, Icon } from "./parts";

export class BrowserTab {
  private listeners = new Set<() => void>();

  constructor(
    readonly id: string,
    readonly project: string,
    private state: BrowserPreviewState,
  ) {}
  snapshot = () => this.state;
  subscribe = (fn: () => void) => {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };
  accept(event: BrowserPreviewEvent) {
    if (event.kind !== "state") return;
    this.state = event.state;
    for (const fn of this.listeners) fn();
  }
}

const tabs = new Map<string, BrowserTab>();
const early = new Map<string, BrowserPreviewState>();
let observe: (() => void) | undefined;

export function watchBrowsers() {
  observe ??= window.cba.onBrowserPreview((event) => {
    const tab = tabs.get(event.id);
    if (tab) tab.accept(event);
    else if (event.kind === "state") {
      early.set(event.id, event.state);
      if (early.size > 32) early.delete(early.keys().next().value!);
    }
  });
}

export function adoptBrowser(
  project: string,
  result: { id: string; state: BrowserPreviewState },
) {
  const existing = tabs.get(result.id);
  if (existing) return existing;
  const tab = new BrowserTab(
    result.id,
    project,
    early.get(result.id) ?? result.state,
  );
  early.delete(result.id);
  tabs.set(tab.id, tab);
  return tab;
}

export async function openBrowser(project: string, scope: string) {
  watchBrowsers();
  return adoptBrowser(
    project,
    await window.cba.browserPreviewOpen(project, scope),
  );
}

export async function closeBrowser(tab: BrowserTab) {
  await window.cba.browserPreviewClose(tab.id);
  tabs.delete(tab.id);
}

export function forgetBrowsersForProject(project: string) {
  for (const tab of tabs.values())
    if (tab.project === project) tabs.delete(tab.id);
}

/* This toolbar is in the trusted workbench, not the guest's DOM. */
export function BrowserControlBar({
  status,
  target,
  background,
  stop,
}: {
  status: BrowserControlStatus;
  target?: string;
  background: boolean;
  stop: () => void;
}) {
  const t = useI18n();
  const label =
    status.phase === "opening"
      ? t("Agent 打开中", "Agent opening", "Agent 開啟中")
      : status.phase === "observing"
        ? t("Agent 查看中", "Agent viewing", "Agent 查看中")
        : status.phase === "acting"
          ? t("Agent 操作中", "Agent acting", "Agent 操作中")
          : t("Agent 接管", "Agent active", "Agent 接管");
  const stopLabel = t("停止网页操作", "Stop page control", "停止網頁操作");
  const backgroundLabel = t("后台", "Background", "背景");
  const identity = target ? target + " · " + status.origin : status.origin;
  return (
    <section
      className="browser-control-bar"
      data-placement={background ? "background" : "preview"}
      aria-label={t(
        "浏览器 Agent 控制",
        "Browser agent control",
        "瀏覽器 Agent 控制",
      )}
      data-testid="browser-control-bar"
    >
      <Icon n="globe" size={14} />
      <span
        className="browser-control-state"
        role="status"
        title={t(
          "Agent 查看网页时，有限的可见内容会进入当前模型和会话。",
          "When the agent views the page, limited visible content is sent to the current model and saved in this conversation.",
          "Agent 查看網頁時，有限的可見內容會進入目前模型和會話。",
        )}
      >
        {background ? backgroundLabel : label}
      </span>
      <bdi title={identity}>
        {target && <span>{target}</span>}
        <span className="browser-control-origin">
          {target && "· "}
          {status.origin}
        </span>
      </bdi>
      <button
        type="button"
        data-testid="browser-control-stop"
        aria-label={stopLabel}
        title={stopLabel}
        onClick={stop}
      >
        <Icon n="stop" size={13} />
        {background ? t("停止", "Stop", "停止") : stopLabel}
      </button>
    </section>
  );
}
export function BrowserPreview({
  browser,
  active,
  activity,
  onEscape,
}: {
  browser: BrowserTab;
  active: boolean;
  activity?: ReactNode;
  onEscape?: () => void;
}) {
  const t = useI18n();
  const viewport = useRef<HTMLDivElement>(null);
  const address = useRef<HTMLInputElement>(null);
  const state = useSyncExternalStore(browser.subscribe, browser.snapshot);
  const [edit, setEdit] = useState<string>();
  const submitted = useRef<string>(undefined);
  const [bridgeProblem, setBridgeProblem] = useState(false);
  const escape = useRef(onEscape);
  escape.current = onEscape;
  const handlesEscape = !!onEscape;

  useLayoutEffect(() => {
    if (!active || !viewport.current) return;
    const node = viewport.current;
    const panel = node.closest(".right-workspace");
    let last: string | undefined;
    let raf = 0;
    let subscribed = true;
    const present = () => {
      const r = node.getBoundingClientRect();
      // An Electron guest is a native sibling, not a DOM stacking context.
      // It must yield to workbench modals even if its React tab stays mounted.
      const blocked =
        !!node.closest("[inert]") ||
        [...document.querySelectorAll("dialog[open]")].some((d) => d !== panel);
      const bounds =
        !blocked && r.width > 1 && r.height > 1
          ? { x: r.x, y: r.y, width: r.width, height: r.height }
          : null;
      const key = JSON.stringify(bounds);
      if (key === last) return;
      last = key;
      void window.cba
        .browserPreviewPresent(browser.id, bounds, handlesEscape)
        .catch(() => {
          if (subscribed) setBridgeProblem(true);
        });
    };
    const repaint = () => {
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(present);
    };
    const size = new ResizeObserver(present);
    const changes = new MutationObserver(present);
    size.observe(node);
    changes.observe(document.body, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ["open", "hidden", "inert"],
    });
    window.addEventListener("resize", repaint);
    const off = window.cba.onBrowserPreview((event) => {
      if (event.id === browser.id && event.kind === "escape")
        escape.current?.();
    });
    present();
    return () => {
      subscribed = false;
      off();
      size.disconnect();
      changes.disconnect();
      window.removeEventListener("resize", repaint);
      cancelAnimationFrame(raf);
      void window.cba.browserPreviewPresent(browser.id, null).catch(() => {});
    };
  }, [active, browser, handlesEscape]);

  const addressHelp = t(
    "输入完整网址，例如 https://example.org 或 http://localhost:3000。",
    "Enter a complete address such as https://example.org or http://localhost:3000.",
    "輸入完整網址，例如 https://example.org 或 http://localhost:3000。",
  );
  const problems = {
    address: addressHelp,
    outside: t(
      "已阻止网页跨公网与本机跳转。要切换，请在地址栏手动输入。",
      "The page cannot switch between public and local browsing. Enter the address manually to switch.",
      "已阻擋網頁跨公網與本機跳轉。要切換，請在網址列手動輸入。",
    ),
    insecure: t(
      "公网网站只支持 HTTPS。请改用 https:// 地址。",
      "Public sites require HTTPS. Enter an https:// address.",
      "公網網站只支援 HTTPS。請改用 https:// 位址。",
    ),
    private: t(
      "已阻止访问内网地址或本机设备。请使用公开 HTTPS，或手动输入 localhost 开发地址。",
      "Private network or device access was blocked. Use public HTTPS or manually enter a localhost development address.",
      "已阻擋存取內網位址或本機裝置。請使用公開 HTTPS，或手動輸入 localhost 開發位址。",
    ),
    certificate: t(
      "HTTPS 证书无效或不受信任，已停止加载。",
      "The HTTPS certificate is invalid or untrusted. Loading was stopped.",
      "HTTPS 憑證無效或不受信任，已停止載入。",
    ),
    popup: t(
      "已阻止网页打开新窗口。",
      "The page was blocked from opening a new window.",
      "已阻擋網頁開啟新視窗。",
    ),
    download: t(
      "本机预览不支持下载。",
      "Downloads are not supported in this preview.",
      "本機預覽不支援下載。",
    ),
    load: t(
      "无法加载。请检查网址、网络或服务是否正常，再试一次。",
      "Could not load the page. Check the address, network, or service, then try again.",
      "無法載入。請檢查網址、網路或服務是否正常，再試一次。",
    ),
    authentication: t(
      "此预览不支持浏览器认证。",
      "Browser authentication is not supported in this preview.",
      "此預覽不支援瀏覽器驗證。",
    ),
    controlBoundary: t(
      "页面试图离开允许的地址范围，已停止 Agent 网页操作。仍可手动输入地址。",
      "The page tried to leave the allowed address range. Agent control stopped. You can still enter an address manually.",
      "頁面試圖離開允許的位址範圍，已停止 Agent 網頁操作。仍可手動輸入位址。",
    ),
    stopped: t(
      "已停止打开网页。可手动刷新。",
      "Page opening stopped. You can reload it manually.",
      "已停止開啟網頁。可手動重新整理。",
    ),
    unavailable: t(
      "网页已停止运行，可以刷新重试。",
      "This page stopped running. Reload to try again.",
      "網頁已停止執行，可以重新整理再試。",
    ),
  };
  const problem = bridgeProblem
    ? problems.unavailable
    : state.problem
      ? problems[state.problem]
      : "";
  const run = (
    action: "address" | "back" | "forward" | "reload",
    value?: string,
  ) => {
    setBridgeProblem(false);
    // Keep an invalid edited address available for correction. Committed URL
    // updates, including redirects and hash changes, otherwise come from Chromium.
    if (action === "address") submitted.current = value;
    else setEdit(undefined);
    void window.cba
      .browserPreviewNavigate(browser.id, action, value)
      .catch(() => setBridgeProblem(true));
  };
  useLayoutEffect(() => {
    // Submitted, accepted navigation supersedes this form draft.
    if (state.loading && submitted.current !== undefined) {
      const value = submitted.current;
      submitted.current = undefined;
      setEdit((previous) => (previous === value ? undefined : previous));
    }
  }, [state.loading, state.attempted]);

  return (
    <div className="browser-preview">
      <div className="browser-preview-tools">
        <IB
          n="back"
          label={t("后退", "Back", "返回")}
          disabled={!state.canBack}
          onClick={() => run("back")}
        />
        <IB
          n="forward"
          label={t("前进", "Forward", "前進")}
          disabled={!state.canForward}
          onClick={() => run("forward")}
        />
        <IB
          n="refresh"
          label={t("刷新网页", "Reload page", "重新整理網頁")}
          disabled={!state.attempted}
          onClick={() => run("reload")}
        />
        <form
          onSubmit={(event) => {
            event.preventDefault();
            run("address", address.current?.value);
          }}
        >
          <input
            ref={address}
            type="text"
            autoComplete="off"
            spellCheck={false}
            data-testid="browser-preview-address"
            aria-label={t("网页地址", "Page address", "網頁位址")}
            placeholder="https://example.org"
            value={edit ?? (state.url || state.attempted)}
            onFocus={(event) => event.currentTarget.select()}
            onChange={(event) => setEdit(event.currentTarget.value)}
            onKeyDown={(event) => {
              if (
                event.key === "Enter" &&
                (event.nativeEvent.isComposing || event.keyCode === 229)
              )
                event.preventDefault();
            }}
          />
        </form>
      </div>
      {activity}
      {problem && (
        <div className="browser-preview-status" role="alert">
          {problem}
        </div>
      )}
      {state.loading && (
        <div className="browser-preview-status" role="status">
          {t("正在加载…", "Loading…", "正在載入…")}
        </div>
      )}
      <div
        ref={viewport}
        className="browser-preview-viewport"
        data-testid="browser-preview-viewport"
        role="region"
        aria-label={t("网页内容", "Page content", "網頁內容")}
      >
        {!state.url && !state.loading && (
          <div className="browser-preview-empty">
            <Icon n="globe" size={27} />
            <h2>{t("网页预览", "Web preview", "網頁預覽")}</h2>
            <p>{addressHelp}</p>
          </div>
        )}
      </div>
    </div>
  );
}
