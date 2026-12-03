import { randomUUID } from "node:crypto";
import { session, WebContentsView, type BrowserWindow } from "electron";
import type {
  BrowserPreviewEvent,
  BrowserPreviewRect,
  BrowserPreviewState,
} from "../shared";
import { allowedPreviewRequest, previewAddress } from "./browser-preview-url";

type Preview = {
  id: string;
  project: string;
  document: number;
  owner: BrowserWindow;
  view: WebContentsView;
  state: BrowserPreviewState;
  bounds?: BrowserPreviewRect;
  escape: boolean;
};

export class BrowserPreviews {
  private tabs = new Map<string, Preview>();
  private active?: Preview;

  async open(
    owner: BrowserWindow,
    document: number,
    project: string,
    valid: () => boolean,
  ) {
    const id = randomUUID();
    const profile = session.fromPartition("cba-preview-" + id, {
      cache: false,
    });
    // Do not send local preview paths/cookies through a system HTTP proxy.
    await profile.setProxy({ mode: "direct" });
    if (!valid()) throw Error("browser_preview_unavailable");
    profile.setPermissionCheckHandler(() => false);
    profile.setPermissionRequestHandler((_wc, _permission, respond) =>
      respond(false),
    );
    profile.setDevicePermissionHandler(() => false);
    profile.setDisplayMediaRequestHandler((_request, respond) => respond({}));
    profile.webRequest.onBeforeRequest((details, respond) => {
      respond({ cancel: !allowedPreviewRequest(details.url) });
    });
    profile.webRequest.onHeadersReceived((details, respond) => {
      if (
        details.resourceType !== "mainFrame" &&
        details.resourceType !== "subFrame"
      ) {
        respond({});
        return;
      }
      const headers = { ...details.responseHeaders };
      // Local webpages cannot replace the workbench/window using HTML Fullscreen.
      const policy =
        Object.keys(headers).find(
          (key) => key.toLowerCase() === "permissions-policy",
        ) ?? "Permissions-Policy";
      headers[policy] = [
        ...(headers[policy] ?? [])
          .map((value) =>
            value
              .split(",")
              .filter((directive) => !/^\s*fullscreen\s*=/.test(directive))
              .join(","),
          )
          .filter(Boolean),
        "fullscreen=()",
      ];
      for (const key of Object.keys(headers))
        if (key.toLowerCase() === "x-dns-prefetch-control") delete headers[key];
      headers["X-DNS-Prefetch-Control"] = ["off"];
      respond({ responseHeaders: headers });
    });
    const view = new WebContentsView({
      webPreferences: {
        session: profile,
        sandbox: true,
        contextIsolation: true,
        nodeIntegration: false,
        webSecurity: true,
        webviewTag: false,
        focusOnNavigation: false,
        navigateOnDragDrop: false,
        devTools: false,
        disableDialogs: true,
      },
    });
    const tab: Preview = {
      id,
      project,
      document,
      owner,
      view,
      escape: false,
      state: {
        url: "",
        attempted: "",
        loading: false,
        canBack: false,
        canForward: false,
      },
    };
    const wc = view.webContents;
    wc.setWebRTCIPHandlingPolicy("disable_non_proxied_udp");
    view.setVisible(false);
    owner.contentView.addChildView(view);
    this.tabs.set(id, tab);
    profile.on("will-download", (event) => {
      event.preventDefault();
      this.patch(tab, { problem: "download", loading: false });
    });

    const denyOutside = (
      event: Electron.Event & { url: string; isMainFrame: boolean },
    ) => {
      if (!previewAddress(event.url)) {
        event.preventDefault();
        if (event.isMainFrame)
          this.patch(tab, { problem: "outside", loading: false });
      }
    };
    wc.on("will-frame-navigate", denyOutside);
    wc.on("will-redirect", denyOutside);
    wc.setWindowOpenHandler(() => {
      this.patch(tab, { problem: "popup" });
      return { action: "deny" };
    });
    wc.on("will-attach-webview", (event) => event.preventDefault());
    wc.on("login", (event, _details, _auth, respond) => {
      event.preventDefault();
      respond();
      this.patch(tab, { problem: "authentication", loading: false });
    });
    wc.on("select-client-certificate", (event, _url, _certs, respond) => {
      event.preventDefault();
      (respond as (certificate?: Electron.Certificate) => void)();
    });
    wc.on("select-bluetooth-device", (event, _list, respond) => {
      event.preventDefault();
      respond("");
    });
    // Do not let a webpage hold a manually closed tab or a requested navigation.
    wc.on("will-prevent-unload", (event) => event.preventDefault());
    wc.on("before-input-event", (event, input) => {
      if (
        this.active !== tab ||
        !tab.escape ||
        input.type !== "keyDown" ||
        input.key !== "Escape" ||
        input.isComposing
      )
        return;
      event.preventDefault();
      this.emit(tab, { id, kind: "escape" });
    });
    wc.on("did-start-navigation", (event) => {
      if (
        !event.isMainFrame ||
        event.isSameDocument ||
        !previewAddress(event.url)
      )
        return;
      this.patch(tab, {
        attempted: event.url,
        loading: true,
        problem: undefined,
      });
    });
    const committed = (url: string) => {
      if (!previewAddress(url)) return;
      this.patch(tab, { url, attempted: url });
    };
    wc.on("did-navigate", (_event, url) => committed(url));
    wc.on("did-navigate-in-page", (_event, url, main) => {
      if (main) committed(url);
    });
    wc.on("did-fail-load", (_event, code, _description, requested, main) => {
      if (
        !main ||
        code === -3 ||
        tab.state.problem === "outside" ||
        !previewAddress(requested)
      )
        return;
      this.patch(tab, {
        url: "",
        attempted: requested,
        loading: false,
        problem: "load",
      });
    });
    wc.on("did-stop-loading", () => {
      this.patch(tab, { loading: false });
    });
    wc.on("render-process-gone", () => {
      this.patch(tab, { url: "", loading: false, problem: "unavailable" });
    });
    return { id, state: tab.state };
  }

  private emit(tab: Preview, event: BrowserPreviewEvent) {
    if (
      tab.owner.isDestroyed() ||
      tab.owner.webContents.isDestroyed() ||
      this.tabs.get(tab.id) !== tab
    )
      return;
    tab.owner.webContents.send("cba:browser-preview-event", event);
  }

  private patch(tab: Preview, next: Partial<BrowserPreviewState>) {
    const wc = tab.view.webContents;
    if (wc.isDestroyed() || this.tabs.get(tab.id) !== tab) return;
    tab.state = {
      ...tab.state,
      ...next,
      canBack: wc.navigationHistory.canGoBack(),
      canForward: wc.navigationHistory.canGoForward(),
    };
    this.syncVisibility(tab);
    this.emit(tab, { id: tab.id, kind: "state", state: tab.state });
  }

  private get(document: number, id: unknown) {
    const tab = typeof id === "string" ? this.tabs.get(id) : undefined;
    if (!tab || tab.document !== document)
      throw Error("unknown_browser_preview");
    return tab;
  }

  navigate(document: number, id: unknown, action: unknown, raw: unknown) {
    const tab = this.get(document, id);
    const wc = tab.view.webContents;
    if (action === "back" || action === "forward") {
      const history = wc.navigationHistory;
      if (action === "back" && history.canGoBack()) history.goBack();
      if (action === "forward" && history.canGoForward()) history.goForward();
      return;
    }
    if (
      action === "reload" &&
      tab.state.url &&
      tab.state.url === tab.state.attempted
    ) {
      this.patch(tab, { problem: undefined, loading: true });
      wc.reload();
      return;
    }
    if (action !== "address" && action !== "reload")
      throw Error("invalid_browser_preview_action");
    const url = previewAddress(
      action === "address" ? raw : tab.state.attempted,
    );
    if (!url) {
      this.patch(tab, { problem: "address" });
      return;
    }
    this.patch(tab, { attempted: url.href, problem: undefined, loading: true });
    void wc.loadURL(url.href).catch(() => {
      // Electron's main-frame events distinguish cancellation from a failed load.
    });
  }

  present(
    document: number,
    id: unknown,
    bounds: BrowserPreviewRect | null,
    escape: unknown,
  ) {
    const tab = this.get(document, id);
    if (!bounds) {
      // A retiring React panel must not hide the following visible tab.
      if (this.active === tab) {
        this.active = undefined;
        this.syncVisibility(tab);
      }
      return;
    }
    if (
      ![bounds.x, bounds.y, bounds.width, bounds.height].every(Number.isFinite)
    )
      throw Error("invalid_browser_preview_bounds");
    if (this.active && this.active !== tab) {
      const previous = this.active;
      this.active = undefined;
      this.syncVisibility(previous);
    }
    tab.bounds = bounds;
    tab.escape = escape === true;
    this.active = tab;
    this.syncVisibility(tab);
  }

  private syncVisibility(tab: Preview) {
    const { bounds, view, owner } = tab;
    if (
      this.active !== tab ||
      !tab.state.url ||
      !bounds ||
      owner.isDestroyed()
    ) {
      view.setVisible(false);
      return;
    }
    const [width, height] = owner.getContentSize();
    const zoom = owner.webContents.getZoomFactor();
    const clamp = (v: number, limit: number) =>
      Math.max(0, Math.min(limit, Math.round(v * zoom)));
    const x = clamp(bounds.x, width);
    const y = clamp(bounds.y, height);
    const w = clamp(bounds.x + bounds.width, width) - x;
    const h = clamp(bounds.y + bounds.height, height) - y;
    if (w <= 0 || h <= 0) {
      view.setVisible(false);
      return;
    }
    view.setBounds({ x, y, width: w, height: h });
    view.setVisible(true);
  }

  close(document: number, id: unknown) {
    this.dispose(this.get(document, id));
  }

  removeProject(project: string) {
    for (const tab of this.tabs.values())
      if (tab.project === project) this.dispose(tab);
  }

  drain(document?: number) {
    for (const tab of this.tabs.values())
      if (document === undefined || tab.document === document)
        this.dispose(tab);
  }

  private dispose(tab: Preview) {
    this.tabs.delete(tab.id);
    if (this.active === tab) this.active = undefined;
    if (!tab.owner.isDestroyed())
      tab.owner.contentView.removeChildView(tab.view);
    const wc = tab.view.webContents;
    if (wc.isDestroyed()) return;
    const profile = wc.session;
    // Keep request/download/CSP restrictions in effect until the last frame
    // is destroyed, then release handler closures and the private web state.
    wc.once("destroyed", () => {
      profile.removeAllListeners("will-download");
      void Promise.allSettled([
        profile.clearStorageData(),
        profile.closeAllConnections(),
      ]);
    });
    wc.close({ waitForBeforeUnload: false });
  }
}
