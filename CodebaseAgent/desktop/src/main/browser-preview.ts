import { randomUUID } from "node:crypto";
import { BlockList, isIP } from "node:net";
import { networkInterfaces } from "node:os";
import { session, WebContentsView, type BrowserWindow } from "electron";
import type {
  BrowserPreviewEvent,
  BrowserPreviewRect,
  BrowserPreviewState,
} from "../shared";
import {
  allowedPreviewRequest,
  previewAddress,
  publicPreviewIP,
  type PreviewZone,
} from "./browser-preview-url";

type Guest = {
  view: WebContentsView;
  zone: PreviewZone;
  direct: Promise<boolean>;
};

function publicPreviewResolver(profile: Electron.Session) {
  const pending = new Map<string, Promise<"allowed" | "private" | "load">>();
  return (host: string) => {
    const previous = pending.get(host);
    if (previous) return previous;
    const lookup = (async () => {
      try {
        const name = host.replace(/^\[|\]$/g, "");
        const ips = isIP(name)
          ? [name]
          : (await profile.resolveHost(name)).endpoints.map(
              (entry) => entry.address,
            );
        if (!ips.length) return "load" as const;
        const self = new BlockList();
        for (const addresses of Object.values(networkInterfaces()))
          for (const address of addresses ?? [])
            self.addAddress(
              address.address,
              address.family === "IPv6" ? "ipv6" : "ipv4",
            );
        return ips.every(
          (ip) =>
            publicPreviewIP(ip) &&
            !self.check(ip, isIP(ip) === 6 ? "ipv6" : "ipv4"),
        )
          ? ("allowed" as const)
          : ("private" as const);
      } catch {
        return "load" as const;
      }
    })().finally(() => pending.delete(host));
    pending.set(host, lookup);
    return lookup;
  };
}

type Preview = {
  id: string;
  project: string;
  document: number;
  owner: BrowserWindow;
  guest?: Guest;
  navigation: number;
  state: BrowserPreviewState;
  bounds?: BrowserPreviewRect;
  escape: boolean;
};

export class BrowserPreviews {
  private tabs = new Map<string, Preview>();
  private active?: Preview;

  open(owner: BrowserWindow, document: number, project: string) {
    const id = randomUUID();
    const tab: Preview = {
      id,
      project,
      document,
      owner,
      escape: false,
      navigation: 0,
      state: {
        url: "",
        attempted: "",
        loading: false,
        canBack: false,
        canForward: false,
      },
    };
    this.tabs.set(id, tab);
    return { id, state: tab.state };
  }

  private attach(tab: Preview, zone: PreviewZone) {
    const profile = session.fromPartition("cba-preview-" + randomUUID(), {
      cache: false,
    });
    // Neither zone sends preview URLs through the system HTTP proxy. In the
    // public zone Chromium's request must use the same local resolver context
    // we consult, not a proxy's independent routing/DNS.
    const direct = profile.setProxy({ mode: "direct" }).then(
      () => true,
      () => false,
    );
    profile.setPermissionCheckHandler(() => false);
    profile.setPermissionRequestHandler((_wc, _permission, respond) =>
      respond(false),
    );
    profile.setDevicePermissionHandler(() => false);
    profile.setDisplayMediaRequestHandler((_request, respond) => respond({}));
    const publicDestination = publicPreviewResolver(profile);
    profile.webRequest.onBeforeRequest((details, respond) => {
      const permitted = allowedPreviewRequest(details.url, zone);
      const reject = (problem: BrowserPreviewState["problem"]) => {
        respond({ cancel: true });
        if (details.resourceType === "mainFrame" && current()) {
          this.patch(tab, {
            url: "",
            attempted: details.url,
            problem,
            loading: false,
          });
        }
      };
      if (!permitted) {
        const target = previewAddress(details.url);
        reject(
          "problem" in target && target.problem !== "address"
            ? target.problem
            : "outside",
        );
        return;
      }
      if (zone === "local") {
        respond({});
        return;
      }
      // Check every public web request with Chromium's session resolver before
      // allowing it, including redirects, top-level navigation and sockets.
      // Permission/LNA denials remain in effect separately; this is not an
      // atomic DNS-to-socket binding or a general network sandbox.
      void publicDestination(permitted.hostname).then((result) => {
        if (!current()) {
          respond({ cancel: true });
          return;
        }
        if (result === "allowed") respond({});
        else reject(result);
      });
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
      // Guest webpages cannot replace the workbench/window using HTML Fullscreen.
      // Public documents also cannot grant a nested site local-network access.
      const disabled =
        zone === "public"
          ? ["fullscreen", "local-network", "loopback-network"]
          : ["fullscreen"];
      const policy =
        Object.keys(headers).find(
          (key) => key.toLowerCase() === "permissions-policy",
        ) ?? "Permissions-Policy";
      headers[policy] = [
        ...(headers[policy] ?? [])
          .flatMap((value) => value.split(","))
          .filter(
            (directive) => !disabled.includes(directive.split("=")[0].trim()),
          ),
        ...disabled.map((name) => name + "=()"),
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
    const guest: Guest = { view, zone, direct };
    const current = () => tab.guest === guest && this.tabs.get(tab.id) === tab;
    tab.guest = guest;
    const wc = view.webContents;
    wc.setWebRTCIPHandlingPolicy("disable_non_proxied_udp");
    view.setVisible(false);
    tab.owner.contentView.addChildView(view);
    profile.on("will-download", (event) => {
      event.preventDefault();
      if (current()) this.patch(tab, { problem: "download", loading: false });
    });

    const denyOutside = (
      event: Electron.Event & { url: string; isMainFrame: boolean },
    ) => {
      const target = previewAddress(event.url);
      if ("problem" in target || target.zone !== zone) {
        event.preventDefault();
        if (event.isMainFrame && current()) {
          const problem =
            "problem" in target && target.problem !== "address"
              ? target.problem
              : "outside";
          this.patch(tab, { problem, loading: false });
        }
      }
    };
    wc.on("will-frame-navigate", denyOutside);
    wc.on("will-redirect", denyOutside);
    wc.setWindowOpenHandler(() => {
      if (current()) this.patch(tab, { problem: "popup" });
      return { action: "deny" };
    });
    wc.on("will-attach-webview", (event) => event.preventDefault());
    wc.on("login", (event, _details, _auth, respond) => {
      event.preventDefault();
      respond();
      if (current())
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
        !current() ||
        this.active !== tab ||
        !tab.escape ||
        input.type !== "keyDown" ||
        input.key !== "Escape" ||
        input.isComposing
      )
        return;
      event.preventDefault();
      this.emit(tab, { id: tab.id, kind: "escape" });
    });
    wc.on("did-start-navigation", (event) => {
      if (
        !current() ||
        !event.isMainFrame ||
        event.isSameDocument ||
        !allowedPreviewRequest(event.url, zone)
      )
        return;
      this.patch(tab, {
        attempted: event.url,
        loading: true,
        problem: undefined,
      });
    });
    const committed = (url: string) => {
      if (!current() || !allowedPreviewRequest(url, zone)) return;
      this.patch(tab, { url, attempted: url });
    };
    wc.on("did-navigate", (_event, url) => committed(url));
    wc.on("did-navigate-in-page", (_event, url, main) => {
      if (main) committed(url);
    });
    wc.on("did-fail-load", (_event, code, _description, requested, main) => {
      if (
        !current() ||
        !main ||
        code === -3 ||
        (code === -20 && tab.state.problem) ||
        !allowedPreviewRequest(requested, zone)
      )
        return;
      this.patch(tab, {
        url: "",
        attempted: requested,
        loading: false,
        problem: code <= -200 && code > -300 ? "certificate" : "load",
      });
    });
    wc.on("did-stop-loading", () => {
      if (current()) this.patch(tab, { loading: false });
    });
    wc.on("render-process-gone", () => {
      if (current())
        this.patch(tab, { url: "", loading: false, problem: "unavailable" });
    });
    return guest;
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
    const wc = tab.guest?.view.webContents;
    if (wc?.isDestroyed() || this.tabs.get(tab.id) !== tab) return;
    tab.state = {
      ...tab.state,
      ...next,
      canBack: wc?.navigationHistory.canGoBack() ?? false,
      canForward: wc?.navigationHistory.canGoForward() ?? false,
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

  async navigate(document: number, id: unknown, action: unknown, raw: unknown) {
    const tab = this.get(document, id);
    const wc = tab.guest?.view.webContents;
    if (action === "back" || action === "forward") {
      const history = wc?.navigationHistory;
      if (action === "back" && history?.canGoBack()) history.goBack();
      if (action === "forward" && history?.canGoForward()) history.goForward();
      return;
    }
    if (
      action === "reload" &&
      wc &&
      tab.state.url &&
      tab.state.url === tab.state.attempted
    ) {
      this.patch(tab, { problem: undefined, loading: true });
      wc.reload();
      return;
    }
    if (action !== "address" && action !== "reload")
      throw Error("invalid_browser_preview_action");
    const target = previewAddress(
      action === "address" ? raw : tab.state.attempted,
    );
    if ("problem" in target) {
      this.patch(tab, { problem: target.problem });
      return;
    }
    const navigation = ++tab.navigation;
    let guest = tab.guest;
    if (guest && guest.zone !== target.zone && action !== "address") {
      this.patch(tab, { problem: "outside", loading: false });
      return;
    }
    if (!guest || guest.zone !== target.zone) {
      this.detach(tab);
      this.patch(tab, {
        url: "",
        attempted: target.url.href,
        problem: undefined,
        loading: true,
      });
      guest = this.attach(tab, target.zone);
    }
    this.patch(tab, {
      attempted: target.url.href,
      problem: undefined,
      loading: true,
    });
    const ready = await guest.direct;
    if (
      this.tabs.get(tab.id) !== tab ||
      tab.guest !== guest ||
      tab.navigation !== navigation
    )
      return;
    if (!ready) {
      this.patch(tab, { loading: false, problem: "unavailable" });
      return;
    }
    void guest.view.webContents.loadURL(target.url.href).catch(() => {
      // Main-frame events distinguish cancellation from a failed load.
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
    const { bounds, owner } = tab;
    const view = tab.guest?.view;
    if (!view) return;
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
    this.detach(tab);
  }

  private detach(tab: Preview) {
    const guest = tab.guest;
    if (!guest) return;
    tab.guest = undefined;
    if (!tab.owner.isDestroyed())
      tab.owner.contentView.removeChildView(guest.view);
    const wc = guest.view.webContents;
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
