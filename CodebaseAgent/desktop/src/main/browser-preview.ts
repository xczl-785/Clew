import { randomUUID } from "node:crypto";
import {
  BrowserControl,
  type BrowserTarget,
  type LoadingTaskTab,
  type TaskOpen,
} from "./browser-control.ts";
import { restoreBrowserFragment } from "./browser-control-dom.ts";
import {
  type BrowserPreviewDiagnostics,
  type PreviewSurfaceFacts,
  type WindowTransition,
  sizeBucket,
} from "./browser-preview-diagnostics";
import type { DesktopTaskSource } from "./desktop-task-source.ts";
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
  agentOpenAddress,
  agentReadingAddress,
  ordinaryPublicLink,
  previewAddress,
  publicPreviewIP,
  type PreviewZone,
} from "./browser-preview-url";

type DocumentLoad = {
  url: string;
  method: string;
  revision: number;
  html: boolean;
};
function documentURL(raw: string) {
  const url = URL.parse(raw);
  if (!url) return;
  url.hash = "";
  return url.href;
}
function readAddress(raw: unknown, zone: PreviewZone, origin: string) {
  const address = agentReadingAddress(raw);
  return address?.zone === zone && address.url.origin === origin
    ? address.url
    : null;
}

type Guest = {
  view: WebContentsView;
  zone: PreviewZone;
  direct: Promise<boolean>;
  navigationOrigin?: string;
  readNavigation?: { origin: string; current?: () => boolean };
  mainDocument?: DocumentLoad;
  privateTraffic?: boolean;
  initialAgentOpen?: { origin: string; signal: AbortSignal };
  captureSource?: { task: DesktopTaskSource; origin: string };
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
  scope: string;
  document: number;
  owner: BrowserWindow;
  guest?: Guest;
  navigation: number;
  documentRevision: number;
  state: BrowserPreviewState;
  bounds?: BrowserPreviewRect;
  escape: boolean;
};

type PageAddress = NonNullable<ReturnType<typeof agentOpenAddress>>;
type TaskOpenResult =
  | { id: string; state: BrowserPreviewState; reused: boolean }
  | { problem: "browser_open_limit" }
  | null;

export class BrowserPreviews {
  private tabs = new Map<string, Preview>();
  private active?: Preview;
  readonly control: BrowserControl;

  private readonly diagnostics?: BrowserPreviewDiagnostics;

  constructor(diagnostics?: BrowserPreviewDiagnostics) {
    this.diagnostics = diagnostics;
    this.control = new BrowserControl(diagnostics);
  }

  private surface(
    tab: Preview,
    guest = tab.guest,
  ): PreviewSurfaceFacts | undefined {
    const diagnostics = this.diagnostics;
    if (!diagnostics?.active) return;
    try {
      const { owner, state } = tab;
      const live = !owner.isDestroyed();
      const bounds = this.active === tab ? tab.bounds : undefined;
      const view = guest?.view;
      const actual = view?.getBounds();
      return {
        tab: diagnostics.identity(tab),
        guest: guest && diagnostics.identity(guest),
        document: tab.documentRevision,
        windowVisible: live && owner.isVisible(),
        minimized: live && owner.isMinimized(),
        presented: !!bounds,
        rendererWidth: sizeBucket(bounds?.width),
        rendererHeight: sizeBucket(bounds?.height),
        attached: live && !!view && owner.contentView.children.includes(view),
        viewVisible: view?.getVisible() ?? false,
        viewWidth: sizeBucket(actual?.width),
        viewHeight: sizeBucket(actual?.height),
        load: state.problem
          ? "failed"
          : state.loading
            ? "loading"
            : state.url
              ? "ready"
              : "empty",
      };
    } catch {
      // An already destroyed native view has no reliable sample.
      return;
    }
  }

  private recordSurface(
    tab: Preview,
    transition: Parameters<BrowserPreviewDiagnostics["tab"]>[0],
    guest?: Guest,
  ) {
    const facts = this.surface(tab, guest);
    if (facts) this.diagnostics?.tab(transition, tab, facts);
  }

  observeWindow(owner: BrowserWindow) {
    if (!this.diagnostics) return;
    const record = (transition: WindowTransition) => {
      if (this.diagnostics?.active && !owner.isDestroyed())
        this.diagnostics.window(
          transition,
          owner.isVisible(),
          owner.isMinimized(),
        );
    };
    owner.on("show", () => record("show"));
    owner.on("hide", () => record("hide"));
    owner.on("minimize", () => record("minimize"));
    owner.on("restore", () => record("restore"));
  }

  open(owner: BrowserWindow, document: number, project: string, scope: string) {
    const id = randomUUID();
    const tab: Preview = {
      id,
      project,
      scope,
      document,
      owner,
      escape: false,
      navigation: 0,
      documentRevision: 0,
      state: {
        url: "",
        attempted: "",
        loading: false,
        canBack: false,
        canForward: false,
      },
    };
    this.tabs.set(id, tab);
    this.recordSurface(tab, "tab_opened");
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
      if (
        details.resourceType === "mainFrame" &&
        (outsideControlOrigin(details.url) ||
          ((guest.initialAgentOpen || guest.readNavigation) &&
            details.method !== "GET"))
      ) {
        respond({ cancel: true });
        return;
      }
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
      if (details.resourceType === "mainFrame") {
        // This also checks redirect destinations when there is no active
        // browser-control lease to pin an unrelated native navigation.
        retireCaptureOutside(details.url);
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
        if (
          details.resourceType === "mainFrame" &&
          outsideControlOrigin(details.url)
        ) {
          respond({ cancel: true });
        } else if (result === "allowed") respond({});
        else reject(result);
      });
    });
    profile.webRequest.onBeforeSendHeaders((details, respond) => {
      const privateHeader = Object.keys(details.requestHeaders).some((name) =>
        /^(?:authorization|proxy-authorization|cookie|x-api-key)$/i.test(name),
      );
      if (privateHeader) guest.privateTraffic = true;
      if (
        guest.readNavigation?.current &&
        details.resourceType === "mainFrame" &&
        (privateHeader || outsideControlOrigin(details.url))
      ) {
        respond({ cancel: true });
        return;
      }
      respond({});
    });
    profile.webRequest.onHeadersReceived((details, respond) => {
      const headersIn = details.responseHeaders ?? {};
      if (
        Object.keys(headersIn).some((name) =>
          /^(?:set-cookie|www-authenticate|proxy-authenticate)$/i.test(name),
        )
      )
        guest.privateTraffic = true;
      if (
        details.resourceType === "mainFrame" &&
        current() &&
        details.statusCode >= 200 &&
        details.statusCode < 300
      ) {
        const contentType = Object.entries(headersIn).find(
          ([name]) => name.toLowerCase() === "content-type",
        )?.[1]?.[0];
        const url = documentURL(details.url);
        if (url)
          guest.mainDocument = {
            url,
            method: details.method,
            revision: tab.documentRevision,
            html: /^(?:text\/html|application\/xhtml\+xml)(?:;|$)/i.test(
              contentType ?? "",
            ),
          };
      }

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
    function retireCaptureOutside(url: string) {
      const source = guest.captureSource;
      if (source && !readAddress(url, zone, source.origin))
        guest.captureSource = undefined;
    }
    function hasOrigin(url: string, origin: string) {
      return URL.parse(url)?.origin === origin;
    }
    const captureControlOrigin = () => {
      // A navigation can begin before its will-navigate/request callback.
      // Preserve the exact origin of this outstanding navigation even as the
      // full document change revokes the tool lease. Never fence subresources.
      guest.navigationOrigin ??= this.control.originFor(tab.id);
      return guest.navigationOrigin;
    };
    const outsideControlOrigin = (url: string) => {
      const read = guest.readNavigation;
      const initial = guest.initialAgentOpen;
      const origin = initial?.origin ?? read?.origin ?? captureControlOrigin();
      if (!origin) return false;
      if (initial?.signal.aborted || (read?.current && !read.current()))
        return true;
      if (
        hasOrigin(url, origin) &&
        (!read || readAddress(url, guest.zone, origin)) &&
        (!initial || agentOpenAddress(url))
      )
        return false;
      this.control.closeTab(tab.id);
      if (current())
        this.patch(tab, { problem: "controlBoundary", loading: false });
      return true;
    };

    tab.guest = guest;
    const wc = view.webContents;
    wc.setWebRTCIPHandlingPolicy("disable_non_proxied_udp");
    view.setVisible(false);
    // A task may open this guest before its tab is ever presented. Give it a
    // bounded preview layout so DOM visibility/scrolling works while hidden.
    // A shown tab will still take the renderer's actual measured bounds.
    const [width, height] = tab.owner.getContentSize();
    view.setBounds({
      x: 0,
      y: 0,
      width: Math.max(1, Math.min(640, width)),
      height: Math.max(1, Math.min(720, height)),
    });
    tab.owner.contentView.addChildView(view);
    this.recordSurface(tab, "guest_attached");
    profile.on("will-download", (event) => {
      event.preventDefault();
      if (current()) this.patch(tab, { problem: "download", loading: false });
    });

    const denyOutside = (
      event: Electron.Event & { url: string; isMainFrame: boolean },
    ) => {
      if (event.isMainFrame && outsideControlOrigin(event.url)) {
        event.preventDefault();
        return;
      }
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
      guest.privateTraffic = true;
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
      if (current() && event.isMainFrame && !event.isSameDocument) {
        const blocked = outsideControlOrigin(event.url);
        // Ordinary same-origin navigation stays in the fresh task guest;
        // leaving its strictly capturable document scope retires that proof.
        if (blocked) guest.captureSource = undefined;
        else retireCaptureOutside(event.url);
        tab.documentRevision++;
        this.recordSurface(tab, "document_started");
        if (blocked) this.control.closeTab(tab.id);
        else if (!guest.initialAgentOpen) this.control.documentChanged(tab.id);
        if (blocked) return;
      }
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
      if (!current()) return;
      retireCaptureOutside(url);
      if (!allowedPreviewRequest(url, zone)) return;
      this.patch(tab, { url, attempted: url });
    };
    wc.on("did-navigate", (_event, url) => {
      guest.navigationOrigin = undefined;
      committed(url);
    });
    wc.on("did-navigate-in-page", (_event, url, main) => {
      if (current() && main) {
        if (!this.control.beforePageNavigation(tab.id, url)) return;
        this.control.sameDocumentChange(tab.id);
        committed(url);
        this.recordSurface(tab, "same_document");
      }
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
      guest.navigationOrigin = undefined;
      if (current()) {
        this.patch(tab, { loading: false });
        const target = this.agentTarget(tab);
        if (target && !tab.state.problem) this.control.replaceDocument(target);
      }
    });
    wc.on("render-process-gone", () => {
      if (current()) {
        this.control.closeTab(tab.id);
        this.patch(tab, { url: "", loading: false, problem: "unavailable" });
      }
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

  workspaceState(document: number, project: string, scope: string, id: string) {
    const tab = this.tabs.get(id);
    if (
      !tab ||
      tab.document !== document ||
      tab.project !== project ||
      tab.scope !== scope
    )
      return undefined;
    return tab.state;
  }

  agentTargets(document: number, project: string, scope: string) {
    const targets: BrowserTarget[] = [];
    for (const tab of this.tabs.values()) {
      if (
        tab.document !== document ||
        tab.project !== project ||
        tab.scope !== scope
      )
        continue;
      const target = this.agentTarget(tab);
      if (target) targets.push(target);
    }
    return targets;
  }

  private agentTarget(tab: Preview): BrowserTarget | undefined {
    const guest = tab.guest;
    const address = previewAddress(tab.state.url);
    if (
      !guest ||
      "problem" in address ||
      address.zone !== guest.zone ||
      tab.state.attempted !== tab.state.url ||
      guest.view.webContents.isDestroyed() ||
      guest.view.webContents.isCrashed() ||
      guest.view.webContents.getURL() !== address.url.href
    )
      return undefined;
    const revision = tab.documentRevision;
    const ordinaryDocument = () => {
      // A fragment change keeps the response evidence and document revision
      // but updates the committed address of this already-observed Guest.
      const eligible = readAddress(
        tab.state.url,
        guest.zone,
        address.url.origin,
      );
      const fact = guest.mainDocument;
      return eligible &&
        fact?.method === "GET" &&
        fact.html &&
        fact.revision === revision &&
        fact.url === documentURL(eligible.href) &&
        !guest.privateTraffic &&
        !guest.readNavigation &&
        !tab.state.loading &&
        !tab.state.problem &&
        tab.state.attempted === eligible.href &&
        tab.guest === guest &&
        tab.documentRevision === revision &&
        guest.view.webContents.getURL() === eligible.href
        ? eligible
        : null;
    };
    return {
      tab: tab.id,
      scope: tab.scope,
      project: tab.project,
      origin: address.url.origin,
      label: address.url.origin,
      zone: guest.zone,
      contents: guest.view.webContents,
      diagnosticSnapshot: this.diagnostics
        ? () => this.surface(tab)
        : undefined,
      current: () =>
        !tab.owner.isDestroyed() &&
        this.tabs.get(tab.id) === tab &&
        tab.guest === guest &&
        tab.documentRevision === revision &&
        !guest.view.webContents.isDestroyed() &&
        !guest.view.webContents.isCrashed(),
      visible: () =>
        this.active === tab &&
        tab.owner.isVisible() &&
        !tab.owner.isMinimized() &&
        guest.view.getVisible(),
      refreshDocument: async (current, started) => {
        const eligible = ordinaryDocument();
        const documentHref = eligible && documentURL(eligible.href);
        if (!documentHref || !eligible || !current())
          return { status: "refresh_ineligible" };
        const read = { origin: address.url.origin, current };
        guest.readNavigation = read;
        const wc = guest.view.webContents;
        try {
          started();
          // Do not use reload(): Chromium may repeat the original POST. The model
          // cannot choose a new address, method, referrer, body or parameters.
          // Loading the same fragment can be an in-page navigation, not a GET.
          await wc.loadURL(documentHref);
          const next = guest.mainDocument;
          const committed = readAddress(tab.state.url, guest.zone, read.origin);
          const ready =
            tab.guest === guest &&
            tab.documentRevision !== revision &&
            !!committed &&
            wc.getURL() === committed.href &&
            !tab.state.problem &&
            next?.revision === tab.documentRevision &&
            next.url === documentURL(committed.href) &&
            next.method === "GET" &&
            next.html &&
            !guest.privateTraffic;
          if (!ready) return { status: "refresh_failed" };
          // Only restore an anchor on the exact new document, never follow
          // it to the previous page or onto a different redirect destination.
          if (eligible.hash && committed.href === documentHref && current()) {
            const loadedRevision = tab.documentRevision;
            let arrive!: (restored: boolean) => void;
            const arrival = new Promise<boolean>((done) => {
              arrive = done;
            });
            const inPage = (
              _event: Electron.Event,
              url: string,
              main: boolean,
            ) => {
              if (main && url === eligible.href) arrive(true);
            };
            wc.on("did-navigate-in-page", inPage);
            const expiry = setTimeout(() => arrive(false), 350);
            try {
              if (
                !(await restoreBrowserFragment(
                  wc,
                  documentHref,
                  eligible.hash,
                )) ||
                !(await arrival) ||
                !current() ||
                tab.guest !== guest ||
                tab.documentRevision !== loadedRevision ||
                wc.getURL() !== eligible.href ||
                tab.state.url !== eligible.href
              )
                return { status: "refresh_failed" };
            } finally {
              clearTimeout(expiry);
              wc.removeListener("did-navigate-in-page", inPage);
            }
          }
          return { status: "refresh_ready" };
        } catch {
          return { status: "refresh_failed" };
        } finally {
          if (guest.readNavigation === read) guest.readNavigation = undefined;
        }
      },
      ordinaryPublicDocument: () => {
        // A newly readable documentation route needs its own observed
        // ordinary public HTML GET. Do not widen access to old signed-in
        // documents, non-HTML responses, or a later SPA route.
        if (guest.zone !== "public" || guest.privateTraffic) return;
        const target = agentOpenAddress(guest.view.webContents.getURL());
        const fact = guest.mainDocument;
        if (
          target?.zone === "public" &&
          fact?.method === "GET" &&
          fact.html &&
          fact.revision === revision &&
          fact.url === documentURL(target.url.href)
        )
          return target.url.href;
      },
      captureSource: (task) =>
        guest.captureSource?.task === task &&
        guest.captureSource.origin === address.url.origin,
      captureCurrent: () => !!ordinaryDocument(),
      captureViewport: async (current) => {
        const wc = guest.view.webContents;
        const bounds = guest.view.getBounds();
        if (
          !current() ||
          bounds.width < 1 ||
          bounds.height < 1 ||
          bounds.width * bounds.height > 1_500_000
        )
          return { status: "capture_ineligible" };
        // Native pixels of this already presented WebContentsView alone.
        // Do not reveal, resize, scroll or focus a different/hidden guest.
        const image = await wc
          .capturePage(undefined, { stayHidden: true })
          .catch(() => undefined);
        if (!image) return { status: "capture_unavailable" };
        if (
          !current() ||
          guest.view.getBounds().width !== bounds.width ||
          guest.view.getBounds().height !== bounds.height
        )
          return { status: "capture_page_changed" };
        if (image.isEmpty()) return { status: "capture_unavailable" };
        const { width, height } = image.getSize();
        if (width < 1 || height < 1 || width * height > 6_000_000)
          return { status: "capture_too_large" };
        // Frame the whole viewport each time, without scrolling, cropping or
        // enlarging. Match the existing Rust private PNG decoder budget.
        for (const edge of [1024, 768, 512, 384]) {
          const scale = Math.min(1, edge / Math.max(width, height));
          const snapshot =
            scale < 1
              ? image.resize({
                  width: Math.max(1, Math.floor(width * scale)),
                  height: Math.max(1, Math.floor(height * scale)),
                  quality: "good",
                })
              : image;
          const png = snapshot.toPNG({ scaleFactor: 1 });
          if (png.length > 0 && png.length <= 88 * 1024)
            return { status: "captured", capturePng: png.toString("base64") };
        }
        return { status: "capture_too_large" };
      },
      navigatePublic: async (raw) => {
        const url = ordinaryPublicLink(raw, address.url.origin);
        if (
          !url ||
          guest.zone !== "public" ||
          tab.guest !== guest ||
          tab.documentRevision !== revision ||
          guest.readNavigation ||
          tab.state.loading
        )
          return false;
        const read = { origin: address.url.origin };
        guest.readNavigation = read;
        try {
          const wc = guest.view.webContents;
          await wc.loadURL(url.href);
          if (
            !ordinaryPublicLink(wc.getURL(), read.origin) ||
            tab.guest !== guest
          )
            return false;
          return true;
        } catch {
          return false;
        } finally {
          if (guest.readNavigation === read) guest.readNavigation = undefined;
        }
      },
    };
  }

  async openForTask(
    owner: BrowserWindow,
    document: number,
    address: PageAddress,
    grant: TaskOpen | LoadingTaskTab,
    current: () => boolean,
  ): Promise<TaskOpenResult> {
    const loadingTab = "loadingTab" in grant ? grant.loadingTab : undefined;
    const authorized = () => grant.current() && current();
    if (!authorized()) {
      if ("release" in grant) grant.release();
      return null;
    }
    const url = address.url.href;
    for (const tab of this.tabs.values()) {
      if (
        (loadingTab !== undefined && tab.id !== loadingTab) ||
        tab.document !== document ||
        tab.owner !== owner ||
        tab.project !== grant.project ||
        tab.scope !== grant.scope ||
        tab.state.problem ||
        !(
          (tab.state.url === url && tab.state.attempted === url) ||
          (tab.state.loading && tab.state.attempted === url)
        )
      )
        continue;
      if ("release" in grant) {
        const target = this.agentTarget(tab);
        if (target) grant.ready(target);
        grant.release();
      }
      return { id: tab.id, state: tab.state, reused: true };
    }

    if ("loadingTab" in grant) return null;
    // Only a new Guest can spend the per-task network-open budget. Exact
    // reuse above never allocates a Guest or starts another navigation.
    const problem = grant.newNavigationProblem();
    if (problem) {
      grant.release();
      return problem === "browser_open_limit" ? { problem } : null;
    }
    const { id } = this.open(owner, document, grant.project, grant.scope);
    const tab = this.get(document, id);
    grant.present(id);
    this.patch(tab, { attempted: url, loading: true });
    let dispatched = false;
    try {
      const guest = this.attach(tab, address.zone);
      const wc = guest.view.webContents;
      const prepared = await new Promise<boolean>((resolve) => {
        const stopped = () => resolve(false);
        grant.signal.addEventListener("abort", stopped, { once: true });
        if (grant.signal.aborted) stopped();
        void guest.direct.then((direct) => {
          grant.signal.removeEventListener("abort", stopped);
          resolve(direct);
        });
      });
      if (
        !prepared ||
        this.tabs.get(id) !== tab ||
        !authorized() ||
        !grant.dispatch()
      )
        return null;
      const pin = { origin: address.url.origin, signal: grant.signal };
      guest.initialAgentOpen = pin;
      // Native capture provenance is issued only for a newly allocated,
      // isolated guest dispatched by this task. Exact URL/tab reuse does not
      // adopt the existing document or any user-owned browsing state.
      if (address.zone === "local")
        guest.captureSource = { task: grant.task, origin: pin.origin };
      const captured = guest;
      const stop = () => {
        if (
          tab.guest !== captured ||
          captured.initialAgentOpen !== pin ||
          wc.isDestroyed()
        )
          return;
        wc.stop();
        this.patch(tab, { loading: false, problem: "stopped" });
      };
      grant.signal.addEventListener("abort", stop, { once: true });
      let finished = false;
      const finish = () => {
        if (finished) return;
        finished = true;
        wc.removeListener("did-stop-loading", finish);
        grant.signal.removeEventListener("abort", stop);
        if (captured.initialAgentOpen === pin)
          captured.initialAgentOpen = undefined;
        const target = this.agentTarget(tab);
        if (!grant.signal.aborted && target && !tab.state.problem)
          grant.ready(target);
        grant.release();
      };
      // Hand back an honest start receipt without reading/waiting on page bytes.
      wc.once("did-stop-loading", finish);
      const completion = wc.loadURL(url);
      dispatched = true;
      void completion.then(finish, finish).catch(() => grant.release());
      return { id: tab.id, state: tab.state, reused: false };
    } finally {
      if (!dispatched) {
        grant.release();
        this.dispose(tab);
      }
    }
  }

  async navigate(document: number, id: unknown, action: unknown, raw: unknown) {
    const tab = this.get(document, id);
    if (
      action === "address" ||
      action === "reload" ||
      action === "back" ||
      action === "forward"
    ) {
      tab.documentRevision++;
      if (action === "reload") this.control.documentChanged(tab.id);
      else this.control.closeTab(tab.id);
      if (tab.guest) {
        tab.guest.navigationOrigin = undefined;
        tab.guest.readNavigation = undefined;
        tab.guest.initialAgentOpen = undefined;
        tab.guest.captureSource = undefined;
      }
    }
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

  hidePresented(document: number) {
    const active = this.active;
    if (active?.document === document)
      this.present(document, active.id, null, false);
  }

  private syncVisibility(tab: Preview) {
    const { bounds, owner } = tab;
    const view = tab.guest?.view;
    if (!view) {
      this.recordSurface(tab, "surface");
      return;
    }
    if (
      this.active !== tab ||
      !tab.state.url ||
      !bounds ||
      owner.isDestroyed()
    ) {
      if (view.getVisible()) this.control.hidden(tab.id);
      view.setVisible(false);
      this.recordSurface(tab, "surface");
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
      if (view.getVisible()) this.control.hidden(tab.id);
      view.setVisible(false);
      this.recordSurface(tab, "surface");
      return;
    }
    view.setBounds({ x, y, width: w, height: h });
    view.setVisible(true);
    this.recordSurface(tab, "surface");
  }

  hideActiveMarker() {
    if (this.active) this.control.hidden(this.active.id);
  }

  close(document: number, id: unknown) {
    this.dispose(this.get(document, id));
  }

  removeProject(project: string) {
    for (const tab of this.tabs.values())
      if (tab.project === project) this.dispose(tab);
  }

  drain(document?: number) {
    this.control.reset();
    for (const tab of this.tabs.values())
      if (document === undefined || tab.document === document)
        this.dispose(tab);
  }

  private dispose(tab: Preview) {
    this.control.closeTab(tab.id);
    this.tabs.delete(tab.id);
    if (this.active === tab) this.active = undefined;
    this.detach(tab);
    this.recordSurface(tab, "tab_closed");
  }

  private detach(tab: Preview) {
    const guest = tab.guest;
    if (!guest) return;
    tab.guest = undefined;
    if (!tab.owner.isDestroyed())
      tab.owner.contentView.removeChildView(guest.view);
    this.recordSurface(tab, "guest_detached", guest);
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
