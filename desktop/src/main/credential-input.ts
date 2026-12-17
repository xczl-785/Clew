import { BrowserWindow, type WebContents, WebContentsView } from "electron";
import { randomUUID } from "node:crypto";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { validProtectedSecret } from "./credential-prompt.ts";

export type ProtectedKeyBounds = {
  x: number;
  y: number;
  width: number;
  height: number;
};
export type ProtectedKeyStatus = { ready: boolean; hasValue: boolean };
const STATE = "cba-credential:inline-state";
const REPLY = "cba-credential:inline-reply";
const COMMAND = "cba-credential:inline-command";
const LEASE_MS = 1500;

/** A field is a UI identity, not a capability that can retrieve a credential. */
export function validProtectedFieldId(value: unknown): value is string {
  return typeof value === "string" && /^[a-zA-Z0-9-]{16,80}$/.test(value);
}

/** Only one input-sized rectangle, wholly inside its owning window, is allowed. */
export function checkedProtectedBounds(
  raw: unknown,
  viewport: { width: number; height: number },
  zoom = 1,
): ProtectedKeyBounds {
  if (!raw || typeof raw !== "object" || Array.isArray(raw))
    throw Error("invalid_credential_bounds");
  const value = raw as Record<string, unknown>;
  if (
    Object.keys(value).some(
      (key) => !["x", "y", "width", "height"].includes(key),
    )
  )
    throw Error("invalid_credential_bounds");
  const { x, y, width, height } = value;
  if (
    ![x, y, width, height, zoom].every(
      (n) => typeof n === "number" && Number.isFinite(n),
    ) ||
    typeof x !== "number" ||
    typeof y !== "number" ||
    typeof width !== "number" ||
    typeof height !== "number" ||
    zoom < 0.25 ||
    zoom > 5 ||
    x < 0 ||
    y < 0 ||
    width < 100 ||
    width > 1200 ||
    height < 30 ||
    height > 56 ||
    (x + width) * zoom > viewport.width + 1 ||
    (y + height) * zoom > viewport.height + 1
  )
    throw Error("invalid_credential_bounds");
  return {
    x: Math.floor(x * zoom),
    y: Math.floor(y * zoom),
    width: Math.min(
      Math.ceil(width * zoom),
      viewport.width - Math.floor(x * zoom),
    ),
    height: Math.min(
      Math.ceil(height * zoom),
      viewport.height - Math.floor(y * zoom),
    ),
  };
}

type Mounted = {
  fieldId: string;
  scope: string;
  view: WebContentsView;
  contents: WebContents;
  ready: boolean;
  hasValue: boolean;
  sequence: number;
  positionedAt: number;
  locked: boolean;
  pending?: {
    nonce: string;
    resolve: (value: string) => void;
    reject: (error: Error) => void;
    timer: ReturnType<typeof setTimeout>;
  };
};

/**
 * Main-process owner of one isolated, inline masked input.
 *
 * Integration contract:
 * - App IPC must authenticate the owning main frame before calling UI methods.
 * - scope is derived ONLY by main from validated repo/settings version/service/
 *   backend/canonical destination. Never accept a renderer-provided scope string.
 * - Mount/position/status/clear/unmount are the entire renderer API. consume and
 *   complete are host-only and must not be exposed through the app preload.
 * - consume freezes the field, but retains its draft in the isolated page.
 *   complete(scope, false) restores editing after failure; true clears on success.
 * - Rebinding, navigation, renderer loss and disposal destroy the draft. No text,
 *   script, path, URL, arbitrary styling or secret can be supplied by UI IPC.
 */
export class ProtectedKeyInput {
  private mounted?: Mounted;
  private readonly lease: ReturnType<typeof setInterval>;
  private disposed = false;
  private readonly hide = () => {
    if (this.mounted) {
      this.mounted.positionedAt = 0;
      this.mounted.view.setVisible(false);
    }
  };
  private readonly drop = () => this.destroyField();
  private readonly close = () => this.dispose();

  constructor(private readonly parent: BrowserWindow) {
    parent.on("resize", this.hide);
    parent.on("blur", this.hide);
    parent.on("hide", this.hide);
    parent.once("closed", this.close);
    parent.webContents.on("did-start-navigation", this.drop);
    parent.webContents.on("render-process-gone", this.drop);
    this.lease = setInterval(() => {
      const field = this.mounted;
      if (field && Date.now() - field.positionedAt > LEASE_MS)
        field.view.setVisible(false);
    }, 300);
    this.lease.unref();
  }

  async mount(
    scope: string,
    fieldId: unknown,
    bounds: unknown,
    presentation: "apiKey" | "pat" | "bearer" = "apiKey",
  ): Promise<ProtectedKeyStatus> {
    if (this.disposed || this.parent.isDestroyed())
      throw Error("credential_input_unavailable");
    if (process.platform !== "darwin" && process.platform !== "win32")
      throw Error("protected_credential_unsupported");
    if (!validProtectedFieldId(fieldId) || !scope || scope.length > 8192)
      throw Error("invalid_credential_field");
    const rectangle = this.bounds(bounds);
    // A new mount always owns a fresh draft. Concurrent mounts cannot alias it.
    this.destroyField();
    // Select the fixed presentation before load so no default key label can flash.
    const documentUrl = pathToFileURL(
      path.join(__dirname, "renderer", "credential.html"),
    ).href;
    const page =
      documentUrl +
      { apiKey: "#inline", pat: "#inline-pat", bearer: "#inline-bearer" }[
        presentation
      ];
    const view = new WebContentsView({
      webPreferences: {
        preload: path.join(__dirname, "credential-preload.cjs"),
        partition: "cba-protected-inline-" + randomUUID(),
        sandbox: true,
        contextIsolation: true,
        nodeIntegration: false,
        webSecurity: true,
        webviewTag: false,
        devTools: false,
        spellcheck: false,
        navigateOnDragDrop: false,
      },
    });
    const wc = view.webContents;
    const field: Mounted = {
      fieldId,
      scope,
      view,
      contents: wc,
      ready: false,
      hasValue: false,
      sequence: 0,
      positionedAt: Date.now(),
      locked: false,
    };
    this.mounted = field;
    const session = wc.session;
    session.setPermissionRequestHandler((_wc, _permission, callback) =>
      callback(false),
    );
    session.setPermissionCheckHandler(() => false);
    session.webRequest.onBeforeRequest((details, callback) =>
      callback({
        cancel: details.url !== documentUrl && details.url !== page,
      }),
    );
    session.on("will-download", (event) => event.preventDefault());
    wc.setWindowOpenHandler(() => ({ action: "deny" }));
    wc.on("will-navigate", (event) => event.preventDefault());
    wc.on("will-frame-navigate", (event) => event.preventDefault());
    wc.on("will-redirect", (event) => event.preventDefault());
    wc.on("will-attach-webview", (event) => event.preventDefault());
    const authorized = (
      event: Electron.IpcMainEvent | Electron.IpcMainInvokeEvent,
    ) =>
      this.mounted === field &&
      !wc.isDestroyed() &&
      event.sender === wc &&
      event.senderFrame === wc.mainFrame &&
      event.senderFrame?.url === page;
    wc.ipc.on(STATE, (event, value: unknown) => {
      if (!authorized(event) || typeof value !== "boolean") return;
      field.hasValue = value;
      field.ready = true;
    });
    wc.ipc.on("cba-credential:inline-tab", (event, backward: unknown) => {
      if (!authorized(event) || typeof backward !== "boolean") return;
      this.parent.webContents.focus();
      this.parent.webContents.send("cba:protectedKeyTab", {
        fieldId,
        backward,
      });
    });
    wc.ipc.on(REPLY, (event, nonce: unknown, value: unknown) => {
      const pending = field.pending;
      if (!authorized(event) || !pending || nonce !== pending.nonce) return;
      field.pending = undefined;
      clearTimeout(pending.timer);
      if (!validProtectedSecret(value)) {
        this.complete(scope, false);
        pending.reject(Error("invalid_protected_secret"));
      } else pending.resolve(value);
    });
    wc.once("render-process-gone", () => {
      if (this.mounted === field) this.destroyField();
    });
    wc.once("destroyed", () => {
      if (this.mounted === field) this.destroyField();
    });
    view.setVisible(false);
    view.setBounds(rectangle);
    this.parent.contentView.addChildView(view);
    try {
      await wc.loadURL(page);
      if (this.mounted !== field || wc.isDestroyed())
        throw Error("credential_input_unavailable");
      field.ready = true;
      // Wait for an up-to-date position heartbeat after asynchronous page load.
      return this.status(fieldId);
    } catch {
      if (this.mounted === field) this.destroyField();
      throw Error("credential_input_unavailable");
    }
  }

  private bounds(value: unknown) {
    const [width, height] = this.parent.getContentSize();
    return checkedProtectedBounds(
      value,
      { width, height },
      this.parent.webContents.getZoomFactor(),
    );
  }
  private current(fieldId: unknown): Mounted {
    if (
      !validProtectedFieldId(fieldId) ||
      !this.mounted ||
      this.mounted.fieldId !== fieldId
    )
      throw Error("credential_input_unavailable");
    return this.mounted;
  }
  position(fieldId: unknown, bounds: unknown, sequence: unknown): void {
    const field = this.current(fieldId);
    if (
      typeof sequence !== "number" ||
      !Number.isSafeInteger(sequence) ||
      sequence < 1
    )
      throw Error("invalid_credential_position");
    if (sequence <= field.sequence) return;
    field.sequence = sequence;
    if (bounds === null) {
      this.hide();
      return;
    }
    try {
      field.view.setBounds(this.bounds(bounds));
      field.contents.setZoomFactor(this.parent.webContents.getZoomFactor());
      field.positionedAt = Date.now();
      field.view.setVisible(
        field.ready && this.parent.isVisible() && !this.parent.isMinimized(),
      );
    } catch {
      this.hide();
      throw Error("invalid_credential_bounds");
    }
  }
  status(fieldId: unknown): ProtectedKeyStatus {
    const field = this.current(fieldId);
    return { ready: field.ready, hasValue: field.hasValue };
  }
  theme(fieldId: unknown, theme: unknown): void {
    const field = this.current(fieldId);
    if (theme !== "light" && theme !== "dark" && theme !== "system")
      throw Error("invalid_credential_theme");
    field.contents.send(COMMAND, { kind: "theme", theme });
  }
  focus(fieldId: unknown): void {
    const field = this.current(fieldId);
    if (
      !field.ready ||
      field.locked ||
      Date.now() - field.positionedAt > LEASE_MS
    )
      return;
    field.contents.focus();
    field.contents.send(COMMAND, { kind: "focus" });
  }
  clear(fieldId: unknown): void {
    const field = this.current(fieldId);
    if (field.locked) throw Error("model_setup_busy");
    field.hasValue = false;
    field.contents.send(COMMAND, { kind: "clear" });
  }
  unmount(fieldId: unknown): void {
    // Cleanup from an obsolete React effect must not destroy its successor.
    if (this.mounted?.fieldId === fieldId) this.destroyField();
  }
  consume(scope: string): Promise<string> {
    const field = this.mounted;
    if (!field || field.scope !== scope || !field.ready)
      return Promise.reject(Error("credential_scope_changed"));
    if (field.locked) return Promise.reject(Error("model_setup_busy"));
    field.locked = true;
    return new Promise<string>((resolve, reject) => {
      const nonce = randomUUID();
      const timer = setTimeout(() => {
        if (field.pending?.nonce !== nonce) return;
        field.pending = undefined;
        this.complete(scope, false);
        reject(Error("credential_input_unavailable"));
      }, 3000);
      field.pending = { nonce, resolve, reject, timer };
      field.contents.send(COMMAND, { kind: "read", nonce });
    });
  }
  complete(scope: string, saved: boolean): void {
    const field = this.mounted;
    if (!field || field.scope !== scope || !field.locked) return;
    field.locked = false;
    if (saved) field.hasValue = false;
    if (!field.contents.isDestroyed())
      field.contents.send(COMMAND, {
        kind: saved ? "clear" : "unlock",
      });
  }
  private destroyField(): void {
    const field = this.mounted;
    if (!field) return;
    this.mounted = undefined;
    if (field.pending) {
      clearTimeout(field.pending.timer);
      field.pending.reject(Error("credential_input_unavailable"));
      field.pending = undefined;
    }
    if (!this.parent.isDestroyed())
      this.parent.contentView.removeChildView(field.view);
    if (!field.contents.isDestroyed()) field.contents.close();
  }
  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    clearInterval(this.lease);
    this.destroyField();
    // Electron marks the window destroyed before emitting "closed".
    if (this.parent.isDestroyed()) return;
    this.parent.off("resize", this.hide);
    this.parent.off("blur", this.hide);
    this.parent.off("hide", this.hide);
    this.parent.off("closed", this.close);
    const contents = this.parent.webContents;
    if (!contents.isDestroyed()) {
      contents.off("did-start-navigation", this.drop);
      contents.off("render-process-gone", this.drop);
    }
  }
}
