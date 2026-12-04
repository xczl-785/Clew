import { randomUUID } from "node:crypto";
import {
  protocol,
  session,
  WebContentsView,
  type BrowserWindow,
  type Rectangle,
  type Session,
} from "electron";
import type { LocalPageSnapshot } from "./local-page-snapshot.ts";

const scheme = "cba-local-page";

// Standard URL resolution is needed for relative CSS and pictures. Do
// not opt in to secure-context APIs, Fetch, workers, or bypassing the CSP.
export function registerLocalPageScheme() {
  protocol.registerSchemesAsPrivileged([
    { scheme, privileges: { standard: true } },
  ]);
}

export type LocalPageState = {
  content: "loading" | "ready" | "failed";
  title: string;
  visible: boolean;
  notice?: "outside" | "other_page" | "popup" | "load";
  omissions: LocalPageSnapshot["omissions"];
};

export type LocalPageRef = {
  owner: BrowserWindow;
  document: number;
  project: string;
  scope: string;
  id: string;
};

type Page = LocalPageRef & {
  snapshotId: string;
  revision: string;
  name: string;
  state: LocalPageState;
  bounds?: Rectangle;
  guest?: Guest;
};

type Asset =
  LocalPageSnapshot["assets"] extends ReadonlyMap<string, infer T> ? T : never;

type Guest = {
  view: WebContentsView;
  profile: Session;
  entry: string;
  attached: boolean;
  load: number;
  recovered: boolean;
};

const contentPolicy = [
  "default-src 'none'",
  "base-uri 'none'",
  "form-action 'none'",
  "frame-ancestors 'none'",
  "frame-src 'none'",
  "object-src 'none'",
  "worker-src 'none'",
  "connect-src 'none'",
  "script-src 'unsafe-inline'",
  "style-src 'self' 'unsafe-inline'",
  "img-src 'self'",
].join("; ");

function encodedPath(key: string) {
  return "/page/" + key.split("/").map(encodeURIComponent).join("/");
}

function localAddress(raw: string, expected: URL) {
  try {
    const address = new URL(raw);
    return address.protocol === expected.protocol &&
      address.host === expected.host &&
      !address.username &&
      !address.password
      ? address
      : undefined;
  } catch {
    return undefined;
  }
}

function assetPath(url: URL) {
  try {
    // The snapshot keys are decoded path segments. Normalize percent spelling
    // for lookup only, without decoding a slash/backslash into a new segment.
    const segments = url.pathname.split("/");
    const decoded = segments.map(decodeURIComponent);
    if (decoded.some((part) => /[\/\\]/.test(part))) return undefined;
    return decoded.map(encodeURIComponent).join("/");
  } catch {
    return undefined;
  }
}

function titleFor(value: string, fallback: string) {
  const title = value
    .replace(/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/g, " ")
    .trim()
    .slice(0, 160);
  return title || fallback;
}

function disposeGuest(page: Page, guest: Guest) {
  ++guest.load;
  if (guest.attached && !page.owner.isDestroyed())
    page.owner.contentView.removeChildView(guest.view);
  guest.attached = false;
  const source = guest.view.webContents;
  if (!source.isDestroyed()) source.close();
  guest.profile.protocol.unhandle(scheme);
  guest.profile.webRequest.onBeforeRequest(null);
  void guest.profile.clearStorageData().catch(() => {});
}

/** Host-private display only. This owns no filesystem reader or BrowserControl target. */
export class LocalPagePreviews {
  private pages = new Map<string, Page>();
  private active = new WeakMap<BrowserWindow, Page>();
  private owners = new WeakSet<BrowserWindow>();

  constructor(
    private readonly onState: (
      ref: LocalPageRef,
      state: LocalPageState,
    ) => void = () => {},
  ) {}

  open(
    input: Omit<LocalPageRef, "id"> & {
      snapshotId: string;
      snapshot: LocalPageSnapshot;
      preserveVisible?: boolean;
    },
  ) {
    const { owner, document, project, scope, snapshotId, snapshot } = input;
    if (owner.isDestroyed()) throw Error("unknown_local_page_owner");
    let page = Array.from(this.pages.values()).find(
      (p) =>
        p.owner === owner &&
        p.document === document &&
        p.project === project &&
        p.scope === scope &&
        p.snapshotId === snapshotId,
    );
    const reused = !!page;
    if (page?.revision === snapshot.revision && page.state.content !== "failed")
      return {
        id: page.id,
        state: this.stateOf(page),
        reused,
        snapshotPreserved: false,
      };
    // Background preparation must not replace the document the user is looking
    // at, even when they match the same stable logical tab.
    if (page?.state.visible && input.preserveVisible)
      return {
        id: page.id,
        state: this.stateOf(page),
        reused,
        snapshotPreserved: true,
      };
    const name = titleFor(snapshot.name, "Local page");
    const prior = page?.guest;
    const state: LocalPageState = {
      content: "loading",
      title: name,
      visible: false,
      omissions: snapshot.omissions,
    };
    if (!page) {
      page = {
        id: randomUUID(),
        owner,
        document,
        project,
        scope,
        snapshotId,
        name,
        revision: snapshot.revision,
        state,
      };
    }
    // Native allocation must succeed before adopting a new tab or replacing
    // an existing Guest. Failure leaves the prior tab/snapshot intact.
    const guest = this.createGuest(page, snapshot);
    if (prior) disposeGuest(page, prior);
    page.name = name;
    page.revision = snapshot.revision;
    page.state = state;
    this.pages.set(page.id, page);
    this.watchOwner(owner);
    page.guest = guest;
    this.load(page, guest);
    return {
      id: page.id,
      state: this.stateOf(page),
      reused,
      snapshotPreserved: false,
    };
  }

  workspaceState(document: number, project: string, scope: string, id: string) {
    const page = this.find(document, project, scope, id);
    return page && this.stateOf(page);
  }

  show(
    owner: BrowserWindow,
    document: number,
    project: string,
    scope: string,
    id: string,
    bounds: Rectangle,
  ) {
    const page = this.find(document, project, scope, id);
    if (
      !page ||
      page.owner !== owner ||
      owner.isDestroyed() ||
      ![bounds.x, bounds.y, bounds.width, bounds.height].every(Number.isFinite)
    )
      return false;
    const previous = this.active.get(owner);
    if (previous && previous !== page) {
      this.active.delete(owner);
      previous.bounds = undefined;
      this.sync(previous);
    }
    this.active.set(owner, page);
    page.bounds = bounds;
    this.sync(page);
    return page.state.visible;
  }

  hide(
    owner: BrowserWindow,
    document: number,
    project: string,
    scope: string,
    id: string,
  ) {
    const page = this.find(document, project, scope, id);
    if (!page || page.owner !== owner) return false;
    if (this.active.get(owner) === page) this.active.delete(owner);
    page.bounds = undefined;
    this.sync(page);
    return true;
  }

  close(
    owner: BrowserWindow,
    document: number,
    project: string,
    scope: string,
    id: string,
  ) {
    const page = this.find(document, project, scope, id);
    if (!page || page.owner !== owner) return false;
    this.dispose(page);
    return true;
  }

  closeScopes(
    owner: BrowserWindow,
    document?: number,
    project?: string,
    scope?: string,
  ) {
    for (const page of this.pages.values())
      if (
        page.owner === owner &&
        (document === undefined || document === page.document) &&
        (project === undefined || project === page.project) &&
        (scope === undefined || scope === page.scope)
      )
        this.dispose(page);
  }

  private find(document: number, project: string, scope: string, id: string) {
    const page = this.pages.get(id);
    if (
      page?.document === document &&
      page.project === project &&
      page.scope === scope
    )
      return page;
  }

  private watchOwner(owner: BrowserWindow) {
    if (this.owners.has(owner)) return;
    this.owners.add(owner);
    const visibility = () => {
      const page = this.active.get(owner);
      if (page) this.sync(page);
    };
    owner.on("show", visibility);
    owner.on("hide", visibility);
    owner.on("minimize", visibility);
    owner.on("restore", visibility);
    owner.once("closed", () => this.closeScopes(owner));
  }

  private current(page: Page, guest: Guest) {
    return (
      this.pages.get(page.id) === page &&
      page.guest === guest &&
      !page.owner.isDestroyed() &&
      !guest.view.webContents.isDestroyed()
    );
  }

  private createGuest(page: Page, snapshot: LocalPageSnapshot): Guest {
    const opaque = randomUUID();
    const profile = session.fromPartition(scheme + "-" + opaque, {
      cache: false,
    });
    const virtualOrigin = scheme + "://" + opaque;
    const entry = virtualOrigin + encodedPath(snapshot.name);
    const expected = new URL(entry);
    const assets = new Map<string, Asset>();
    for (const [key, asset] of snapshot.assets)
      assets.set(encodedPath(key), asset);
    const view = new WebContentsView({
      webPreferences: {
        session: profile,
        sandbox: true,
        nodeIntegration: false,
        contextIsolation: true,
        webSecurity: true,
        webviewTag: false,
        focusOnNavigation: false,
        navigateOnDragDrop: false,
        devTools: false,
        disableDialogs: true,
      },
    });
    const guest: Guest = {
      profile,
      view,
      entry,
      attached: false,
      load: 0,
      recovered: false,
    };
    profile.setPermissionCheckHandler(() => false);
    profile.setPermissionRequestHandler((_source, _permission, respond) =>
      respond(false),
    );
    profile.setDevicePermissionHandler(() => false);
    profile.setDisplayMediaRequestHandler((_request, respond) => respond({}));
    profile.on("will-download", (event) => event.preventDefault());

    function item(raw: string) {
      const address = localAddress(raw, expected);
      if (!address) return undefined;
      const key = assetPath(address);
      if (key === expected.pathname && !address.search)
        return {
          kind: "mainFrame",
          type: "text/html; charset=utf-8",
          body: snapshot.html,
        };
      const asset =
        key && key !== expected.pathname ? assets.get(key) : undefined;
      if (!asset) return undefined;
      return {
        kind: asset.mime === "text/css" ? "stylesheet" : "image",
        type:
          asset.mime === "text/css" ? "text/css; charset=utf-8" : asset.mime,
        body: asset.bytes,
      };
    }

    profile.webRequest.onBeforeRequest((details, respond) => {
      const route = item(details.url);
      const allowed =
        this.current(page, guest) &&
        details.method === "GET" &&
        !!route &&
        route.kind === details.resourceType;
      respond({ cancel: !allowed });
    });
    profile.protocol.handle(scheme, (request) => {
      const route =
        this.current(page, guest) &&
        request.method === "GET" &&
        item(request.url);
      if (!route) return Response.error();
      return new Response(
        typeof route.body === "string"
          ? route.body
          : new Uint8Array(route.body),
        {
          headers: {
            "Content-Type": route.type,
            "Content-Security-Policy":
              route.type === "image/svg+xml"
                ? "sandbox; default-src 'none'; style-src 'unsafe-inline'"
                : contentPolicy,
            "Cache-Control": "no-store",
            "X-Content-Type-Options": "nosniff",
            "X-DNS-Prefetch-Control": "off",
            // Chromium's document-level outbound policy complements the exact
            // request table. This opaque virtual host has no network loader.
            // The default (and explicit) WebRTC/redirect policy is block.
            "Connection-Allowlist": `("${virtualOrigin}/*"); redirects=block; webrtc=block`,
          },
        },
      );
    });

    const wc = view.webContents;
    const reject = (
      details: Electron.Event & { url: string; isMainFrame: boolean },
    ) => {
      details.preventDefault();
      if (details.isMainFrame && this.current(page, guest))
        this.patch(page, {
          notice: localAddress(details.url, expected)
            ? "other_page"
            : "outside",
        });
    };
    wc.on("will-frame-navigate", reject);
    wc.on("will-redirect", reject);
    wc.on("will-attach-webview", (event) => event.preventDefault());
    wc.setWindowOpenHandler(() => {
      if (this.current(page, guest)) this.patch(page, { notice: "popup" });
      return { action: "deny" };
    });
    wc.on("page-title-updated", (_event, title) => {
      if (
        this.current(page, guest) &&
        page.state.content === "ready" &&
        (wc.getURL() === entry || wc.getURL().startsWith(entry + "#"))
      )
        this.patch(page, { title: titleFor(title, page.name) });
    });
    wc.on("render-process-gone", () => {
      if (this.current(page, guest)) {
        ++guest.load;
        this.patch(page, {
          content: "failed",
          title: page.name,
          notice: "load",
        });
      }
    });
    wc.on("did-fail-load", (_event, code, _description, url, mainFrame) => {
      if (
        !mainFrame ||
        !this.current(page, guest) ||
        url === entry ||
        (code !== -33 && code !== -20)
      )
        return;
      // The document's native network guard can fail the external navigation
      // before Electron emits will-frame-navigate. Its error page is not the
      // original report. Restore the admitted snapshot at most once rather
      // than looping when a script tries to navigate on every page load.
      const notice = localAddress(url, expected) ? "other_page" : "outside";
      if (guest.recovered) {
        ++guest.load;
        this.patch(page, { content: "failed", title: page.name, notice });
        return;
      }
      guest.recovered = true;
      ++guest.load;
      this.patch(page, { content: "loading", notice });
      // The rejected Chromium navigation can still commit its own error
      // document after did-fail-load. Recreate only this Guest from its
      // admitted in-memory bytes; restarting loadURL on the error surface
      // would race that commit. The workspace tab and natural bounds stay.
      queueMicrotask(() => {
        if (!this.current(page, guest) || page.state.content !== "loading")
          return;
        try {
          const replacement = this.createGuest(page, snapshot);
          replacement.recovered = true;
          page.guest = replacement;
          disposeGuest(page, guest);
          this.load(page, replacement, notice);
        } catch {
          this.patch(page, { content: "failed", title: page.name, notice });
        }
      });
    });
    return guest;
  }

  private load(page: Page, guest: Guest, notice?: LocalPageState["notice"]) {
    const token = ++guest.load;
    this.patch(page, { content: "loading", notice });
    const view = guest.view.webContents;
    void view.loadURL(guest.entry).then(
      () => {
        if (!this.current(page, guest) || token !== guest.load) return;
        if (
          view.getURL() === guest.entry ||
          view.getURL().startsWith(guest.entry + "#")
        ) {
          this.patch(page, {
            content: "ready",
            title: titleFor(view.getTitle(), page.name),
          });
        } else {
          this.patch(page, {
            content: "failed",
            title: page.name,
            notice: page.state.notice ?? "load",
          });
        }
      },
      () => {
        if (this.current(page, guest) && token === guest.load)
          this.patch(page, {
            content: "failed",
            title: page.name,
            notice: page.state.notice ?? "load",
          });
      },
    );
  }

  private updateView(page: Page) {
    const { bounds, owner, guest } = page;
    if (!guest || owner.isDestroyed()) return false;
    let target: Rectangle | undefined;
    if (
      bounds &&
      page.state.content === "ready" &&
      this.active.get(owner) === page &&
      owner.isVisible() &&
      !owner.isMinimized() &&
      !guest.view.webContents.isDestroyed()
    ) {
      const [width, height] = owner.getContentSize();
      const zoom = owner.webContents.getZoomFactor();
      const clamp = (v: number, max: number) =>
        Math.max(0, Math.min(max, Math.round(v * zoom)));
      const x = clamp(bounds.x, width);
      const y = clamp(bounds.y, height);
      const w = clamp(bounds.x + bounds.width, width) - x;
      const h = clamp(bounds.y + bounds.height, height) - y;
      if (w > 0 && h > 0) target = { x, y, width: w, height: h };
    }
    if (!target) {
      if (guest.attached) owner.contentView.removeChildView(guest.view);
      guest.attached = false;
      return false;
    }
    guest.view.setBounds(target);
    if (!guest.attached) owner.contentView.addChildView(guest.view);
    guest.attached = true;
    return true;
  }

  private sync(page: Page) {
    const visible = this.updateView(page);
    if (page.state.visible !== visible) {
      page.state = { ...page.state, visible };
      this.emit(page);
    }
  }

  private patch(page: Page, change: Partial<LocalPageState>) {
    page.state = { ...page.state, ...change };
    page.state.visible = this.updateView(page);
    this.emit(page);
  }

  private emit({ owner, document, project, scope, id, state }: Page) {
    this.onState({ owner, document, project, scope, id }, { ...state });
  }

  private stateOf(page: Page) {
    return { ...page.state };
  }

  private dispose(page: Page) {
    this.pages.delete(page.id);
    if (this.active.get(page.owner) === page) this.active.delete(page.owner);
    const guest = page.guest;
    page.guest = undefined;
    if (guest) disposeGuest(page, guest);
  }
}
