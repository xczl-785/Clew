import { randomUUID } from "node:crypto";
import { setTimeout as captureDeadline } from "node:timers/promises";
import {
  BrowserControl,
  type BrowserTarget,
  type CaptureRefusal,
  type LoadingTaskTab,
  type TaskOpen,
} from "./browser-control.ts";
import {
  BrowserAnnotationEditor,
  type AnnotationSurfaceAction,
  type AnnotationSurfaceState,
} from "./browser-annotation-editor.ts";
import {
  runBrowserAnnotation,
  type AnnotationLayout,
} from "./browser-annotation-dom.ts";
import {
  navigateBrowserFragment,
  runBrowserProgram,
} from "./browser-control-dom.ts";
import type { DesktopTaskSource } from "./desktop-task-source.ts";
import { BlockList, isIP } from "node:net";
import { networkInterfaces } from "node:os";
import { session, WebContentsView, type BrowserWindow } from "electron";
import type {
  BrowserPreviewEvent,
  BrowserAnnotationSelection,
  BrowserAnnotationRefusal,
  BrowserAnnotationResult,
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
  annotation?: Annotation;
  annotationDrafts?: Map<number, BrowserAnnotationSelection>;
  annotationCleanup?: Map<number, string>;
};
type Annotation = {
  guest: Guest;
  href: string;
  revision: number;
  number: number;
  busy: boolean;
  locked: boolean;
  operation: number;
  active: boolean;
  hidden: boolean;
  suspended?: boolean;
  saving?: boolean;
  layoutBusy?: boolean;
  layout: AnnotationLayout;
  editing?: AnnotationSurfaceState["editing"];
  editor?: BrowserAnnotationEditor;
  latest?: { x: number; y: number };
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

  constructor(
    private readonly locale = () => "zh-CN",
    private readonly annotationTheme: () => "light" | "dark" = () => "light",
  ) {
    this.control = new BrowserControl(locale);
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
    // A newly opened background guest needs its own bounded DOM layout.
    // The owner's client area can collapse while minimized; that's not a
    // measurement of this page. Only presentation applies renderer bounds.
    view.setBounds({ x: 0, y: 0, width: 640, height: 720 });
    tab.owner.contentView.addChildView(view);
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
    wc.on("before-mouse-event", (event, mouse) => {
      const pick = tab.annotation;
      if (!pick || !this.currentAnnotation(tab, pick)) return;
      if (mouse.type === "mouseWheel" && !pick.locked) return;
      event.preventDefault(); // before Blink/page listeners, even capture handlers
      const point = {
        x: mouse.x / wc.getZoomFactor(),
        y: mouse.y / wc.getZoomFactor(),
      };
      if (pick.editor) return; // Trusted surface owns selection while visible.
      if (mouse.type === "mouseMove" && !pick.locked) {
        pick.latest = point;
        void this.hoverAnnotation(tab, pick);
      } else if (
        mouse.type === "mouseUp" &&
        mouse.button === "left" &&
        !pick.locked
      ) {
        pick.locked = true;
        void this.lockAnnotation(tab, pick, point);
      }
    });
    wc.on("before-input-event", (event, input) => {
      const pick = tab.annotation;
      if (
        current() &&
        this.active === tab &&
        input.type === "keyDown" &&
        input.control &&
        input.shift &&
        input.code === "Period" &&
        !input.isComposing
      ) {
        event.preventDefault();
        this.emit(tab, { id: tab.id, kind: "annotation-shortcut" });
        return;
      }
      if (pick && this.currentAnnotation(tab, pick) && !input.isComposing) {
        event.preventDefault();
        if (input.type === "keyDown" && input.key === "Escape") {
          if (pick.editing) this.finishAnnotationEdit(tab, pick);
          else this.clearAnnotation(tab);
        }
        if (
          input.type === "keyDown" &&
          !pick.locked &&
          (input.key === "ArrowUp" || input.key === "ArrowDown")
        )
          void runBrowserAnnotation(wc, {
            kind: "step",
            href: pick.href,
            number: pick.number,
            parent: input.key === "ArrowUp",
          }).catch(() => {});
        return;
      }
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
      if (current() && event.isMainFrame) this.clearAnnotation(tab, true);
      if (current() && event.isMainFrame && !event.isSameDocument) {
        const blocked = outsideControlOrigin(event.url);
        // Ordinary same-origin navigation stays in the fresh task guest;
        // leaving its strictly capturable document scope retires that proof.
        if (blocked) guest.captureSource = undefined;
        else retireCaptureOutside(event.url);
        tab.documentRevision++;
        if (blocked) this.control.closeTab(tab.id);
        else if (!guest.initialAgentOpen)
          this.control.documentChanged(tab.id, true);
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
      if (current() && main) this.clearAnnotation(tab, true);
      if (current() && main) {
        if (!this.control.beforePageNavigation(tab.id, url)) return;
        this.control.sameDocumentChange(tab.id);
        committed(url);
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
        else this.control.documentChanged(tab.id);
      }
    });
    wc.on("render-process-gone", () => {
      if (current()) {
        this.clearAnnotation(tab, true);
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
    const documentAdmission = (): { url: URL } | { reason: CaptureRefusal } => {
      // Keep response proof on the same ordinary HTML GET. In-page
      // fragments do not create a new main-frame response or revision.
      const wc = guest.view.webContents;
      if (tab.guest !== guest || tab.documentRevision !== revision)
        return { reason: "document_revision_mismatch" };
      if (guest.privateTraffic) return { reason: "private_traffic" };
      if (wc.isDestroyed() || wc.isCrashed() || tab.state.problem)
        return { reason: "document_unavailable" };
      if (guest.readNavigation || tab.state.loading)
        return { reason: "navigation_in_progress" };
      const url = readAddress(tab.state.url, guest.zone, address.url.origin);
      if (!url) return { reason: "address_policy" };
      const fact = guest.mainDocument;
      if (!fact || fact.method !== "GET" || !fact.html)
        return { reason: "non_html_or_unverified_document" };
      if (fact.revision !== revision)
        return { reason: "document_revision_mismatch" };
      if (
        fact.url !== documentURL(url.href) ||
        tab.state.attempted !== url.href ||
        wc.getURL() !== url.href
      )
        return { reason: "document_response_mismatch" };
      return { url };
    };
    const ordinaryDocument = () => {
      const admitted = documentAdmission();
      return "url" in admitted ? admitted.url : null;
    };
    return {
      tab: tab.id,
      scope: tab.scope,
      project: tab.project,
      origin: address.url.origin,
      label: address.url.origin,
      zone: guest.zone,
      contents: guest.view.webContents,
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
      loadReadingDocument: async (current, started, destination) => {
        const refreshing = destination === undefined;
        const unavailable = {
          status: refreshing ? "refresh_ineligible" : "navigation_ineligible",
        };
        const failed = {
          status: refreshing ? "refresh_failed" : "navigation_unavailable",
        };
        const success = {
          status: refreshing ? "refresh_ready" : "navigation_ready",
        };
        const eligible = ordinaryDocument();
        const wanted = refreshing
          ? eligible
          : readAddress(destination, guest.zone, address.url.origin);
        const documentHref = wanted && documentURL(wanted.href);
        if (!documentHref || !eligible || !wanted || !current())
          return unavailable;
        const wc = guest.view.webContents;
        const tabCurrent = () =>
          current() &&
          this.tabs.get(tab.id) === tab &&
          tab.guest === guest &&
          !wc.isDestroyed() &&
          !guest.privateTraffic &&
          !tab.state.problem;
        const fragment = async (
          previous: string,
          next: string,
          start: () => void,
        ) => {
          const previousRevision = tab.documentRevision;
          let arrive!: (arrived: boolean) => void;
          const arrival = new Promise<boolean>((done) => {
            arrive = done;
          });
          const inPage = (
            _event: Electron.Event,
            url: string,
            main: boolean,
          ) => {
            if (main && url === next) arrive(true);
          };
          wc.on("did-navigate-in-page", inPage);
          const expiry = setTimeout(() => arrive(false), 350);
          try {
            if (!tabCurrent() || wc.getURL() !== previous) return false;
            start();
            return (
              (await navigateBrowserFragment(wc, previous, next)) &&
              (await arrival) &&
              tabCurrent() &&
              tab.documentRevision === previousRevision &&
              wc.getURL() === next &&
              tab.state.url === next
            );
          } finally {
            clearTimeout(expiry);
            wc.removeListener("did-navigate-in-page", inPage);
          }
        };
        const read = { origin: address.url.origin, current };
        guest.readNavigation = read;
        try {
          if (!refreshing && documentHref === documentURL(eligible.href)) {
            if (wanted.href === eligible.href) return success;
            return (await fragment(eligible.href, wanted.href, started))
              ? success
              : failed;
          }
          started();
          // Do not reload (could replay a POST) or supply a body, referrer,
          // or method. The guarded session owns top-level GET and redirects.
          await wc.loadURL(documentHref);
          const next = guest.mainDocument;
          const committed = readAddress(tab.state.url, guest.zone, read.origin);
          const ready =
            tabCurrent() &&
            tab.documentRevision !== revision &&
            !!committed &&
            wc.getURL() === committed.href &&
            next?.revision === tab.documentRevision &&
            next.url === documentURL(committed.href) &&
            next.method === "GET" &&
            next.html;
          if (!ready) return failed;
          // Explicit navigation attests to the requested address, not just
          // some allowed redirect. Refresh retains its existing semantics.
          if (!refreshing && committed.href !== documentHref) return failed;
          if (
            wanted.hash &&
            committed.href === documentHref &&
            !(await fragment(documentHref, wanted.href, () => {}))
          )
            return failed;
          return success;
        } catch {
          return failed;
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
      captureCurrent: () => {
        const admission = documentAdmission();
        return "reason" in admission ? admission.reason : null;
      },
      captureViewport: async (current) => {
        const wc = guest.view.webContents;
        const bounds = guest.view.getBounds();
        if (!current()) return { status: "capture_page_changed" };
        if (bounds.width < 1 || bounds.height < 1)
          return {
            status: "capture_ineligible",
            reason: "viewport_unavailable",
          };
        if (bounds.width * bounds.height > 1_500_000)
          return {
            status: "capture_ineligible",
            reason: "viewport_bounds_exceeded",
          };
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
    // A verified, settled document in this same workspace can move to an
    // anchor without a network navigation, opening another Guest or
    // consuming the task's new-tab budget. Never treat a loading tab as
    // a committed document or adopt a private guest.
    const wantedDocument = documentURL(url);
    if (wantedDocument) {
      for (const tab of this.tabs.values()) {
        const guest = tab.guest;
        const settled = tab.state.url;
        if (
          !guest ||
          guest.privateTraffic ||
          guest.readNavigation ||
          guest.zone !== address.zone ||
          tab.document !== document ||
          tab.owner !== owner ||
          tab.project !== grant.project ||
          tab.scope !== grant.scope ||
          tab.state.problem ||
          tab.state.loading ||
          !settled ||
          settled === url ||
          documentURL(settled) !== wantedDocument ||
          !readAddress(settled, guest.zone, address.url.origin) ||
          !readAddress(url, guest.zone, address.url.origin) ||
          guest.mainDocument?.url !== wantedDocument ||
          guest.mainDocument.method !== "GET" ||
          !guest.mainDocument.html ||
          guest.mainDocument.revision !== tab.documentRevision
        )
          continue;
        const target = this.agentTarget(tab);
        if (!target) continue;
        const revision = tab.documentRevision;
        const wc = target.contents;
        const valid = () =>
          authorized() &&
          this.tabs.get(tab.id) === tab &&
          tab.guest === guest &&
          tab.documentRevision === revision &&
          !wc.isDestroyed() &&
          !guest.privateTraffic &&
          !tab.state.problem;
        let settle!: (ok: boolean) => void;
        const arrived = new Promise<boolean>((resolve) => {
          settle = resolve;
        });
        const inPage = (
          _event: Electron.Event,
          next: string,
          main: boolean,
        ) => {
          if (main && next === url) settle(true);
        };
        const abort = () => settle(false);
        wc.on("did-navigate-in-page", inPage);
        grant.signal.addEventListener("abort", abort, { once: true });
        const expiry = setTimeout(abort, 350);
        try {
          if (
            !valid() ||
            !(await navigateBrowserFragment(wc, settled, url)) ||
            !(await arrived) ||
            !valid() ||
            wc.getURL() !== url ||
            tab.state.url !== url
          )
            return null;
          const matched = this.agentTarget(tab);
          if (!matched) return null;
          grant.ready(matched);
          return { id: tab.id, state: tab.state, reused: true };
        } catch {
          return null;
        } finally {
          clearTimeout(expiry);
          grant.signal.removeEventListener("abort", abort);
          if (!wc.isDestroyed())
            wc.removeListener("did-navigate-in-page", inPage);
          grant.release();
        }
      }
    }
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

  private annotationSource(
    tab: Preview,
  ): { target: BrowserTarget } | { reason: BrowserAnnotationRefusal } {
    if (tab.state.loading || tab.guest?.readNavigation)
      return { reason: "loading" };
    if (
      this.active !== tab ||
      tab.owner.isDestroyed() ||
      tab.owner.isMinimized() ||
      !tab.owner.isVisible() ||
      (tab.guest && !tab.guest.view.getVisible())
    )
      return { reason: "not_presented" };
    const target = this.agentTarget(tab);
    if (!target || !tab.state.url || tab.state.problem)
      return { reason: "document_unverified" };
    const reason = target.captureCurrent();
    if (reason === "private_traffic") return { reason };
    if (reason === "navigation_in_progress") return { reason: "loading" };
    // Source eligibility protects both metadata and pixels. DOM/pixel checks
    // in lockAnnotation may further refuse the image without refusing safe
    // text about an ordinary selected element.
    if (reason) return { reason: "document_unverified" };
    return { target };
  }

  private annotationSnapshot(tab: Preview, available = true) {
    const pick = tab.annotation;
    this.emit(tab, {
      id: tab.id,
      kind: "annotation-drafts",
      documentRevision: tab.documentRevision,
      drafts: [...(tab.annotationDrafts?.values() ?? [])],
      active: !!pick?.active && !pick.suspended,
      editing: !!pick?.editing,
      available,
    });
  }

  private surfaceState(tab: Preview, pick: Annotation): AnnotationSurfaceState {
    return {
      locale: this.locale(),
      theme: this.annotationTheme(),
      active: pick.active,
      hidden: pick.hidden,
      drafts: [...(tab.annotationDrafts?.values() ?? [])].map(
        ({ image: _image, ...draft }) => draft,
      ),
      layout: pick.layout,
      zoom: pick.guest.view.webContents.getZoomFactor(),
      ...(pick.editing
        ? {
            editing: {
              ...pick.editing,
              selection: { ...pick.editing.selection, image: undefined },
            },
          }
        : {}),
    };
  }

  private async updateAnnotationSurface(tab: Preview, pick: Annotation) {
    if (!this.currentAnnotation(tab, pick) || pick.layoutBusy) return;
    pick.layoutBusy = true;
    try {
      const layout = await runBrowserAnnotation(pick.guest.view.webContents, {
        kind: "layout",
        href: pick.href,
      });
      if (!this.currentAnnotation(tab, pick)) return;
      if (layout && typeof layout === "object" && "markers" in layout)
        pick.layout = layout;
      pick.editor?.update(this.surfaceState(tab, pick));
    } catch {
    } finally {
      pick.layoutBusy = false;
    }
  }

  private async mountAnnotationSurface(tab: Preview, pick: Annotation) {
    const editor = (pick.editor = new BrowserAnnotationEditor());
    const mounted = await editor.mount(
      tab.owner,
      pick.guest.view.getBounds(),
      this.surfaceState(tab, pick),
      () => this.currentAnnotation(tab, pick),
      (value) => {
        void this.annotationSurfaceAction(tab, pick, value);
      },
      () => {
        if (tab.annotation !== pick) return;
        this.emit(tab, {
          id: tab.id,
          kind: "annotation-pick",
          reason: "editor_unavailable",
        });
        this.clearAnnotation(tab);
      },
    );
    if (!mounted && tab.annotation === pick) {
      this.emit(tab, {
        id: tab.id,
        kind: "annotation-pick",
        reason: "editor_unavailable",
      });
      this.clearAnnotation(tab);
      return;
    }
    await this.updateAnnotationSurface(tab, pick);
  }

  private async annotationSurfaceAction(
    tab: Preview,
    pick: Annotation,
    value: AnnotationSurfaceAction,
  ) {
    if (!this.currentAnnotation(tab, pick)) return;
    const wc = pick.guest.view.webContents;
    if (value.action === "layout") {
      await this.updateAnnotationSurface(tab, pick);
      return;
    }
    if (value.action === "cancel") {
      this.finishAnnotationEdit(tab, pick);
      return;
    }
    if (value.action === "save") {
      if (
        !pick.editing ||
        pick.saving ||
        !value.note?.trim() ||
        value.note.length > 600 ||
        "reason" in this.annotationSource(tab)
      )
        return;
      pick.saving = true;
      const editing = pick.editing;
      try {
        const committed = await runBrowserAnnotation(wc, {
          kind: "commit",
          href: pick.href,
          number: editing.selection.number,
          note: value.note.trim(),
        });
        if (!this.currentAnnotation(tab, pick) || pick.editing !== editing)
          return;
        if (committed === true) {
          const draft = {
            ...editing.selection,
            note: value.note.trim(),
            draftRevision: randomUUID(),
          };
          (tab.annotationDrafts ??= new Map()).set(draft.number, draft);
          this.emit(tab, {
            id: tab.id,
            kind: "annotation-pick",
            selection: draft,
          });
        } else
          this.emit(tab, {
            id: tab.id,
            kind: "annotation-pick",
            reason: "document_unverified",
          });
        this.finishAnnotationEdit(tab, pick);
      } finally {
        pick.saving = false;
      }
      return;
    }
    if (value.action === "scroll") {
      if (
        pick.locked ||
        pick.editing ||
        typeof value.x !== "number" ||
        typeof value.y !== "number"
      )
        return;
      const bounds = pick.guest.view.getBounds();
      if (
        value.x < 0 ||
        value.y < 0 ||
        value.x > bounds.width ||
        value.y > bounds.height
      )
        return;
      wc.sendInputEvent({
        type: "mouseWheel",
        x: Math.round(value.x),
        y: Math.round(value.y),
        deltaX: Math.max(-600, Math.min(600, value.deltaX || 0)),
        deltaY: Math.max(-600, Math.min(600, value.deltaY || 0)),
        canScroll: true,
      });
      return;
    }
    if (value.action === "hover" || value.action === "pick") {
      if (
        !pick.active ||
        pick.locked ||
        typeof value.x !== "number" ||
        typeof value.y !== "number"
      )
        return;
      const zoom = wc.getZoomFactor(),
        bounds = pick.guest.view.getBounds();
      if (
        value.x < 0 ||
        value.y < 0 ||
        value.x > bounds.width ||
        value.y > bounds.height
      )
        return;
      const point = { x: value.x / zoom, y: value.y / zoom };
      if (value.action === "hover") {
        pick.latest = point;
        void this.hoverAnnotation(tab, pick);
      } else {
        const number = [1, 2, 3, 4, 5].find(
          (n) => !tab.annotationDrafts?.has(n),
        );
        if (!number) {
          this.emit(tab, {
            id: tab.id,
            kind: "annotation-pick",
            reason: "busy",
          });
          return;
        }
        pick.number = number;
        pick.locked = true;
        await this.lockAnnotation(tab, pick, point);
      }
      return;
    }
    this.annotation(tab.document, tab.id, value.action, value.number);
  }

  private finishAnnotationEdit(tab: Preview, pick: Annotation) {
    if (tab.annotation !== pick) return;
    const editedNumber = pick.editing?.selection.number;
    if (editedNumber !== undefined) {
      const revision = tab.annotationCleanup?.get(editedNumber);
      tab.annotationCleanup?.delete(editedNumber);
      if (
        revision &&
        tab.annotationDrafts?.get(editedNumber)?.draftRevision === revision
      ) {
        tab.annotationDrafts.delete(editedNumber);
        void runBrowserAnnotation(pick.guest.view.webContents, {
          kind: "remove",
          href: pick.href,
          number: editedNumber,
        }).catch(() => {});
      }
    }
    pick.editing = undefined;
    pick.locked = false;
    void runBrowserAnnotation(pick.guest.view.webContents, {
      kind: "clear-candidate",
      href: pick.href,
    }).catch(() => {});
    if (!pick.active) {
      this.clearAnnotation(tab);
      return;
    }
    this.annotationSnapshot(tab);
    void this.updateAnnotationSurface(tab, pick);
  }

  annotation(
    document: number,
    id: unknown,
    action: unknown,
    number: unknown,
    _note?: unknown,
  ): BrowserAnnotationResult {
    const tab = this.get(document, id);
    if (
      _note &&
      typeof _note === "object" &&
      "documentRevision" in _note &&
      (typeof _note.documentRevision !== "number" ||
        !Number.isSafeInteger(_note.documentRevision) ||
        _note.documentRevision !== tab.documentRevision)
    )
      return { ok: false, reason: "document_unverified" };
    if (
      (action === "edit" || action === "remove") &&
      _note &&
      typeof _note === "object" &&
      "draftRevision" in _note &&
      (typeof _note.draftRevision !== "string" ||
        tab.annotationDrafts?.get(Number(number))?.draftRevision !==
          _note.draftRevision)
    )
      return { ok: false, reason: "document_unverified" };
    if (
      action === "remove" &&
      _note &&
      typeof _note === "object" &&
      tab.annotation?.editing?.selection.number === number
    ) {
      if ("draftRevision" in _note && typeof _note.draftRevision === "string") {
        (tab.annotationCleanup ??= new Map()).set(
          Number(number),
          _note.draftRevision,
        );
        return { ok: true };
      }
      return { ok: false, reason: "busy" };
    }
    if (action === "stop" || action === "finish") {
      if (tab.annotation?.editing) {
        this.finishAnnotationEdit(tab, tab.annotation);
        return { ok: true };
      }
      this.clearAnnotation(tab);
      if (action === "finish")
        this.emit(tab, {
          id: tab.id,
          kind: "annotation-finish",
          documentRevision: tab.documentRevision,
        });
      return { ok: true };
    }
    if (action === "clear") {
      if (tab.annotation?.editing) return { ok: false, reason: "busy" };
      tab.annotationDrafts?.clear();
      tab.annotationCleanup?.clear();
      const wc = tab.guest?.view.webContents;
      if (wc && !wc.isDestroyed())
        void runBrowserAnnotation(wc, { kind: "clear" }).catch(() => {});
      this.annotationSnapshot(tab);
      if (tab.annotation)
        void this.updateAnnotationSurface(tab, tab.annotation);
      return { ok: true };
    }
    if (action === "hide") {
      const pick = tab.annotation;
      if (!pick || pick.editing || !this.currentAnnotation(tab, pick))
        return { ok: false, reason: "busy" };
      pick.hidden = !pick.hidden;
      void runBrowserAnnotation(pick.guest.view.webContents, {
        kind: "display",
        href: pick.href,
        visible: true,
        hidden: pick.hidden,
      })
        .then(() => this.updateAnnotationSurface(tab, pick))
        .catch(() => {});
      return { ok: true };
    }
    if (action === "parent" || action === "child") {
      const pick = tab.annotation;
      if (!pick || pick.locked || !this.currentAnnotation(tab, pick))
        return { ok: false, reason: "busy" };
      void runBrowserAnnotation(pick.guest.view.webContents, {
        kind: "step",
        href: pick.href,
        number: pick.number,
        parent: action === "parent",
      }).catch(() => {});
      return { ok: true };
    }
    if (
      (action !== "start" && action !== "edit" && action !== "remove") ||
      typeof number !== "number" ||
      !Number.isInteger(number) ||
      number < 1 ||
      number > 5
    )
      throw Error("invalid_browser_annotation");
    if (action === "remove") {
      tab.annotationDrafts?.delete(number);
      const wc = tab.guest?.view.webContents;
      if (wc && !wc.isDestroyed())
        void runBrowserAnnotation(wc, {
          kind: "remove",
          href: tab.state.url,
          number,
        }).catch(() => {});
      if (tab.annotation?.editing?.selection.number === number)
        this.finishAnnotationEdit(tab, tab.annotation);
      else {
        this.annotationSnapshot(tab);
        if (tab.annotation)
          void this.updateAnnotationSurface(tab, tab.annotation);
      }
      return { ok: true };
    }
    const source = this.annotationSource(tab);
    if ("reason" in source) return { ok: false, reason: source.reason };
    const saved =
      action === "edit" ? tab.annotationDrafts?.get(number) : undefined;
    if (action === "edit" && !saved)
      return { ok: false, reason: "document_unverified" };
    let pick = tab.annotation;
    if (pick?.editing || pick?.locked) return { ok: false, reason: "busy" };
    if (!pick) {
      if (!this.control.beginAnnotation(tab.scope))
        return { ok: false, reason: "busy" };
      pick = {
        guest: tab.guest!,
        href: tab.state.url,
        revision: tab.documentRevision,
        number,
        busy: false,
        locked: false,
        operation: 0,
        active: action === "start",
        hidden: false,
        layout: { markers: [] },
      };
      tab.annotation = pick;
      void this.mountAnnotationSurface(tab, pick);
    } else if (action === "start") pick.active = true;
    this.emit(tab, { id: tab.id, kind: "annotation", active: pick.active });
    this.annotationSnapshot(tab);
    void runBrowserAnnotation(pick.guest.view.webContents, {
      kind: "display",
      href: pick.href,
      visible: true,
      hidden: pick.hidden,
    }).catch(() => {});
    if (saved) {
      pick.locked = true;
      const captured = pick;
      void runBrowserAnnotation(pick.guest.view.webContents, {
        kind: "restore",
        href: pick.href,
        number,
      })
        .then((rect) => {
          if (!this.currentAnnotation(tab, captured)) return;
          if (tab.annotationDrafts?.get(number) !== saved) {
            this.finishAnnotationEdit(tab, captured);
            return;
          }
          if (!rect || typeof rect !== "object" || !("x" in rect)) {
            this.emit(tab, {
              id: tab.id,
              kind: "annotation-pick",
              reason: "document_unverified",
            });
            this.finishAnnotationEdit(tab, captured);
            return;
          }
          captured.layout.current = rect;
          void this.editAnnotation(tab, captured, saved);
        })
        .catch(() => this.finishAnnotationEdit(tab, captured));
    }
    return { ok: true };
  }

  private async editAnnotation(
    tab: Preview,
    pick: Annotation,
    selection: BrowserAnnotationSelection,
  ) {
    if (!this.currentAnnotation(tab, pick)) return false;
    const bounds = pick.guest.view.getBounds();
    if (bounds.width < 164 || bounds.height < 208) {
      this.emit(tab, {
        id: tab.id,
        kind: "annotation-pick",
        reason: "viewport_too_small",
      });
      this.finishAnnotationEdit(tab, pick);
      return false;
    }
    pick.editing = {
      key: randomUUID(),
      selection,
      removable: tab.annotationDrafts?.has(selection.number) ?? false,
    };
    this.annotationSnapshot(tab);
    await this.updateAnnotationSurface(tab, pick);
    return true;
  }
  stopControl(token: unknown) {
    const scope = this.control.stop(token);
    if (scope && this.active?.scope === scope)
      this.clearAnnotation(this.active, true);
  }

  private currentAnnotation(tab: Preview, pick: Annotation) {
    return (
      this.active === tab &&
      tab.annotation === pick &&
      !pick.suspended &&
      this.tabs.get(tab.id) === tab &&
      tab.guest === pick.guest &&
      tab.documentRevision === pick.revision &&
      tab.state.url === pick.href &&
      !tab.state.loading &&
      !tab.state.problem &&
      !tab.owner.isDestroyed() &&
      tab.owner.isVisible() &&
      !tab.owner.isMinimized() &&
      pick.guest.view.getVisible() &&
      !pick.guest.view.webContents.isDestroyed()
    );
  }

  private clearAnnotation(tab: Preview, reset = false) {
    const pick = tab.annotation;
    tab.annotation = undefined;
    if (reset) {
      tab.annotationDrafts?.clear();
      tab.annotationCleanup?.clear();
    }
    if (pick) {
      pick.editor?.close(tab.owner);
      this.control.endAnnotation(tab.scope);
      const wc = pick.guest.view.webContents;
      if (!wc.isDestroyed())
        void runBrowserAnnotation(
          wc,
          reset
            ? { kind: "clear" }
            : {
                kind: "display",
                href: pick.href,
                visible: false,
                hidden: pick.hidden,
              },
        ).catch(() => {});
    }
    if (
      reset &&
      !pick &&
      tab.guest &&
      !tab.guest.view.webContents.isDestroyed()
    )
      void runBrowserAnnotation(tab.guest.view.webContents, {
        kind: "clear",
      }).catch(() => {});
    this.annotationSnapshot(tab, !reset);
    if (pick || reset)
      this.emit(tab, {
        id: tab.id,
        kind: "annotation",
        active: false,
        ...(reset ? { reset: true as const } : {}),
      });
  }

  private suspendAnnotation(tab: Preview) {
    const pick = tab.annotation;
    if (!pick || pick.suspended) return;
    pick.suspended = true;
    pick.operation++;
    if (!pick.editing) pick.locked = false;
    pick.editor?.present(null);
    this.control.endAnnotation(tab.scope);
    const wc = pick.guest.view.webContents;
    if (!wc.isDestroyed())
      void runBrowserAnnotation(wc, {
        kind: "display",
        href: pick.href,
        visible: false,
        hidden: pick.hidden,
      }).catch(() => {});
    this.annotationSnapshot(tab);
  }

  private resumeAnnotation(tab: Preview) {
    const pick = tab.annotation;
    if (!pick) return;
    if (pick.suspended) {
      if (!this.control.beginAnnotation(tab.scope)) return;
      pick.suspended = false;
      void runBrowserAnnotation(pick.guest.view.webContents, {
        kind: "display",
        href: pick.href,
        visible: true,
        hidden: pick.hidden,
      }).catch(() => {});
    }
    pick.editor?.present(pick.guest.view.getBounds());
    this.annotationSnapshot(tab);
    void this.updateAnnotationSurface(tab, pick);
  }

  private async hoverAnnotation(tab: Preview, pick: Annotation) {
    if (pick.busy) return;
    pick.busy = true;
    try {
      while (pick.latest && !pick.locked && this.currentAnnotation(tab, pick)) {
        const point = pick.latest;
        pick.latest = undefined;
        await runBrowserAnnotation(pick.guest.view.webContents, {
          kind: "pick",
          href: pick.href,
          number: pick.number,
          ...point,
          lock: false,
        });
      }
    } catch {
    } finally {
      pick.busy = false;
    }
  }

  private async lockAnnotation(
    tab: Preview,
    pick: Annotation,
    point: { x: number; y: number },
  ) {
    const wc = pick.guest.view.webContents;
    const operation = ++pick.operation;
    let editing = false;
    try {
      const source = this.annotationSource(tab);
      if ("reason" in source || !this.currentAnnotation(tab, pick)) {
        this.emit(tab, {
          id: tab.id,
          kind: "annotation-pick",
          reason: "reason" in source ? source.reason : "not_presented",
        });
        return;
      }
      const { target } = source;
      const anchor = await runBrowserAnnotation(wc, {
        kind: "pick",
        href: pick.href,
        number: pick.number,
        ...point,
        lock: true,
      });
      if (!this.currentAnnotation(tab, pick) || operation !== pick.operation)
        return;
      if (!anchor || typeof anchor !== "object" || !("tag" in anchor)) {
        this.emit(tab, {
          id: tab.id,
          kind: "annotation-pick",
          reason: "element_restricted",
        });
        this.finishAnnotationEdit(tab, pick);
        return;
      }
      const selection: BrowserAnnotationSelection = {
        number: pick.number,
        anchor,
      };
      const args = {
        origin: target.origin,
        zone: target.zone,
        token: randomUUID(),
        referenceStart: 1,
        visible: false,
        action: { action: "screenshot" as const },
      };
      const current = () =>
        this.currentAnnotation(tab, pick) &&
        operation === pick.operation &&
        target.captureCurrent() === null;
      // Same sensitive DOM policy and native-pixel verification as ordinary
      // capture. Only source of authorization differs: this trusted user pick.
      let captureActive = true;
      const deadline = new AbortController();
      const stillCapturing = () => captureActive && current();
      const pixels = async () => {
        const check = await runBrowserProgram(wc, { ...args, kind: "check" });
        if (check.status !== "ready" || !stillCapturing()) return;
        const painted = await runBrowserAnnotation(wc, {
          kind: "painted",
          href: pick.href,
        });
        if (painted !== true || !stillCapturing()) return;
        const image = await target.captureViewport(stillCapturing);
        if (!stillCapturing()) return;
        const settled = await runBrowserProgram(wc, {
          ...args,
          kind: "perform",
        });
        const geometry = await runBrowserAnnotation(wc, {
          kind: "verify",
          href: pick.href,
        });
        if (
          image.status === "captured" &&
          typeof image.capturePng === "string" &&
          settled.status === "ready" &&
          geometry === true &&
          stillCapturing()
        )
          return image.capturePng;
      };
      try {
        const png = await Promise.race([
          pixels(),
          captureDeadline(1250, undefined, { signal: deadline.signal }),
        ]);
        if (png) selection.image = png;
      } finally {
        captureActive = false;
        deadline.abort();
        if (!wc.isDestroyed())
          void runBrowserProgram(wc, {
            kind: "clear",
            token: args.token,
          }).catch(() => {});
      }
      if (!current()) return;
      if (!selection.image) selection.imageUnavailable = true;
      editing = await this.editAnnotation(tab, pick, selection);
    } catch {
      if (this.currentAnnotation(tab, pick))
        this.emit(tab, { id: tab.id, kind: "annotation-pick" });
    } finally {
      if (!editing && tab.annotation === pick && operation === pick.operation)
        this.finishAnnotationEdit(tab, pick);
    }
  }

  async navigate(document: number, id: unknown, action: unknown, raw: unknown) {
    const tab = this.get(document, id);
    this.clearAnnotation(tab, true);
    if (
      action === "address" ||
      action === "reload" ||
      action === "back" ||
      action === "forward"
    ) {
      tab.documentRevision++;
      if (action === "reload") this.control.documentChanged(tab.id, true);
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
        this.suspendAnnotation(tab);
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
      this.suspendAnnotation(previous);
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
    if (!view) return;
    if (
      this.active !== tab ||
      !tab.state.url ||
      !bounds ||
      owner.isDestroyed()
    ) {
      this.suspendAnnotation(tab);
      if (view.getVisible()) this.control.hidden(tab.id);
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
      this.suspendAnnotation(tab);
      if (view.getVisible()) this.control.hidden(tab.id);
      view.setVisible(false);
      return;
    }
    view.setBounds({ x, y, width: w, height: h });
    const wasVisible = view.getVisible();
    view.setVisible(true);
    if (!wasVisible) this.control.shown(tab.id);
    this.resumeAnnotation(tab);
  }

  hideActiveMarker() {
    if (this.active) {
      this.suspendAnnotation(this.active);
      this.control.hidden(this.active.id);
    }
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
    this.clearAnnotation(tab, true);
    this.control.closeTab(tab.id);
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
