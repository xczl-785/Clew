import { useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import type { BrowserPreviewEvent, BrowserPreviewState } from "../shared";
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
let observe: (() => void) | undefined;

export async function openBrowser(project: string) {
  observe ??= window.cba.onBrowserPreview((event) =>
    tabs.get(event.id)?.accept(event),
  );
  const { id, state } = await window.cba.browserPreviewOpen(project);
  const tab = new BrowserTab(id, project, state);
  tabs.set(id, tab);
  return tab;
}

export async function closeBrowser(tab: BrowserTab) {
  await window.cba.browserPreviewClose(tab.id);
  tabs.delete(tab.id);
}

export function forgetBrowsersForProject(project: string) {
  for (const tab of tabs.values())
    if (tab.project === project) tabs.delete(tab.id);
}

export function BrowserPreview({
  browser,
  active,
  onEscape,
}: {
  browser: BrowserTab;
  active: boolean;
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

  const localOnly = t(
    "仅支持本机预览，请输入完整的 http:// 或 https:// 地址，例如 http://localhost:3000。",
    "Use a complete local HTTP or HTTPS address, such as http://localhost:3000.",
    "僅支援本機預覽，請輸入完整的 http:// 或 https:// 位址，例如 http://localhost:3000。",
  );
  const problems = {
    address: localOnly,
    outside: t(
      "已阻止跳转：此处只能访问本机。",
      "Navigation blocked: only local addresses are allowed here.",
      "已阻擋跳轉：此處只能存取本機。",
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
      "无法加载。请检查地址、本机服务与 HTTPS 证书，再试一次。",
      "Could not load the page. Check the address, local server, and HTTPS certificate, then try again.",
      "無法載入。請檢查位址、本機服務與 HTTPS 憑證，再試一次。",
    ),
    authentication: t(
      "此预览不支持浏览器认证。",
      "Browser authentication is not supported in this preview.",
      "此預覽不支援瀏覽器驗證。",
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
            aria-label={t("本机网页地址", "Local page address", "本機網頁位址")}
            placeholder="http://localhost:3000"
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
        aria-label={t("本机网页内容", "Local page content", "本機網頁內容")}
      >
        {!state.url && !state.loading && (
          <div className="browser-preview-empty">
            <Icon n="globe" size={27} />
            <h2>{t("本机网页预览", "Local web preview", "本機網頁預覽")}</h2>
            <p>{localOnly}</p>
          </div>
        )}
      </div>
    </div>
  );
}
