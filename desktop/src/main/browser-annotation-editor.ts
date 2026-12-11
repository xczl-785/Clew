import path from "node:path";
import { pathToFileURL } from "node:url";
import { randomUUID } from "node:crypto";
import { type BrowserWindow, WebContentsView } from "electron";
import type { BrowserAnnotationSelection, BrowserPreviewRect } from "../shared";
import type { AnnotationLayout } from "./browser-annotation-dom";

export type AnnotationSurfaceState = {
  locale: string;
  theme: "light" | "dark";
  active: boolean;
  hidden: boolean;
  drafts: BrowserAnnotationSelection[];
  layout: AnnotationLayout;
  zoom: number;
  editing?: {
    key: string;
    selection: BrowserAnnotationSelection;
    removable: boolean;
  };
};
export type AnnotationSurfaceAction = {
  action:
    | "hover"
    | "pick"
    | "layout"
    | "scroll"
    | "save"
    | "cancel"
    | "edit"
    | "remove"
    | "finish"
    | "stop"
    | "clear"
    | "hide"
    | "parent"
    | "child";

  x?: number;
  y?: number;
  deltaX?: number;
  deltaY?: number;
  number?: number;
  note?: string;
};

export function annotationEditorBounds(
  guest: BrowserPreviewRect,
  anchor: BrowserPreviewRect,
  zoom: number,
): BrowserPreviewRect | undefined {
  const width = Math.min(320, guest.width - 24),
    height = 184;
  if (width < 140 || guest.height < height + 24) return;
  return {
    x:
      guest.x +
      Math.max(12, Math.min(anchor.x * zoom, guest.width - width - 12)),
    y:
      guest.y +
      Math.max(
        12,
        Math.min(
          (anchor.y + anchor.height) * zoom + 10,
          guest.height - height - 12,
        ),
      ),
    width,
    height,
  };
}

/** Trusted transparent sibling: the page never receives buttons or an IPC bridge. */
export class BrowserAnnotationEditor {
  private view?: WebContentsView;
  private state?: AnnotationSurfaceState;
  async mount(
    owner: BrowserWindow,
    bounds: BrowserPreviewRect,
    state: AnnotationSurfaceState,
    current: () => boolean,
    action: (value: AnnotationSurfaceAction) => void,
    unavailable: () => void,
  ) {
    const page = pathToFileURL(
      path.join(__dirname, "renderer", "browser-annotation-editor.html"),
    ).href;
    const view = new WebContentsView({
      webPreferences: {
        preload: path.join(__dirname, "browser-annotation-preload.cjs"),
        partition: "cba-browser-annotation-" + randomUUID(),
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
    this.view = view;
    this.state = state;
    const wc = view.webContents,
      profile = wc.session;
    profile.setPermissionRequestHandler((_contents, _kind, reply) =>
      reply(false),
    );
    profile.setPermissionCheckHandler(() => false);
    profile.webRequest.onBeforeRequest((details, reply) =>
      reply({ cancel: details.url !== page }),
    );
    profile.on("will-download", (event) => event.preventDefault());
    wc.setWindowOpenHandler(() => ({ action: "deny" }));
    wc.on("will-navigate", (event) => event.preventDefault());
    wc.on("will-frame-navigate", (event) => event.preventDefault());
    wc.on("will-redirect", (event) => event.preventDefault());
    wc.on("will-attach-webview", (event) => event.preventDefault());
    wc.ipc.on("cba:annotation-surface-action", (event, payload: unknown) => {
      if (
        this.view !== view ||
        !current() ||
        wc.isDestroyed() ||
        event.sender !== wc ||
        event.senderFrame !== wc.mainFrame ||
        event.senderFrame?.url !== page ||
        !payload ||
        typeof payload !== "object"
      )
        return;
      const input = payload as Record<string, unknown>;
      if (
        ![
          "hover",
          "pick",
          "layout",
          "scroll",
          "save",
          "cancel",
          "edit",
          "remove",
          "finish",
          "stop",
          "clear",
          "hide",
          "parent",
          "child",
        ].includes(String(input.action))
      )
        return;
      if (
        input.note !== undefined &&
        (typeof input.note !== "string" || input.note.length > 600)
      )
        return;
      for (const key of ["x", "y", "deltaX", "deltaY", "number"])
        if (
          input[key] !== undefined &&
          (typeof input[key] !== "number" || !Number.isFinite(input[key]))
        )
          return;
      action(input as AnnotationSurfaceAction);
    });
    wc.once("destroyed", () => {
      profile.removeAllListeners("will-download");
      profile.webRequest.onBeforeRequest(null);
    });
    wc.once("render-process-gone", () => {
      if (this.view === view) unavailable();
    });
    view.setBackgroundColor("#00000000");
    view.setBounds(bounds);
    view.setVisible(false);
    owner.contentView.addChildView(view);
    try {
      await wc.loadURL(page);
      if (this.view !== view || !current() || wc.isDestroyed()) return false;
      wc.send("cba:annotation-surface-state", this.state);
      view.setVisible(true);
      if (owner.isFocused()) wc.focus();
      return true;
    } catch {
      return false;
    }
  }
  update(state: AnnotationSurfaceState) {
    this.state = state;
    const wc = this.view?.webContents;
    if (wc && !wc.isDestroyed()) wc.send("cba:annotation-surface-state", state);
  }
  present(bounds: BrowserPreviewRect | null) {
    const view = this.view;
    if (!view || view.webContents.isDestroyed()) return;
    if (bounds) view.setBounds(bounds);
    view.setVisible(!!bounds);
  }
  close(owner: BrowserWindow) {
    const view = this.view;
    this.view = undefined;
    if (!view) return;
    if (!owner.isDestroyed()) owner.contentView.removeChildView(view);
    if (!view.webContents.isDestroyed())
      view.webContents.close({ waitForBeforeUnload: false });
  }
}
