import path from "node:path";
import { pathToFileURL } from "node:url";
import { randomUUID } from "node:crypto";
import { type BrowserWindow, WebContentsView } from "electron";
import type { BrowserPreviewRect } from "../shared";

/** Native sibling of the untrusted Guest. Keep the editor inside its bounds. */
export function annotationEditorBounds(
  guest: BrowserPreviewRect,
  anchor: BrowserPreviewRect,
  zoom: number,
): BrowserPreviewRect | undefined {
  const inset = 6;
  const gap = 8;
  const width = Math.min(294, guest.width - 2 * inset);
  const height = 66;
  if (width < 140 || guest.height < height + 2 * inset) return;
  const left = anchor.x * zoom;
  const right = (anchor.x + anchor.width) * zoom;
  const top = anchor.y * zoom;
  const bottom = (anchor.y + anchor.height) * zoom;
  const clamp = (value: number, last: number) =>
    Math.max(inset, Math.min(last, Math.round(value)));
  let x: number;
  let y: number;
  if (right + gap + width <= guest.width - inset) {
    x = right + gap;
    y = (top + bottom - height) / 2;
  } else if (left - gap - width >= inset) {
    x = left - gap - width;
    y = (top + bottom - height) / 2;
  } else {
    x = left;
    y =
      bottom + gap + height <= guest.height - inset
        ? bottom + gap
        : top - gap - height;
  }
  return {
    x: guest.x + clamp(x, guest.width - width - inset),
    y: guest.y + clamp(y, guest.height - height - inset),
    width,
    height,
  };
}

export class BrowserAnnotationEditor {
  private view?: WebContentsView;

  async mount(
    owner: BrowserWindow,
    bounds: BrowserPreviewRect,
    locale: string,
    theme: "light" | "dark",
    imageUnavailable: boolean,
    current: () => boolean,
    done: (note?: string) => void,
    note?: string,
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
    const wc = view.webContents;
    const profile = wc.session;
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
    wc.ipc.on("cba:annotation-editor-finish", (event, payload: unknown) => {
      if (
        this.view !== view ||
        !current() ||
        wc.isDestroyed() ||
        event.sender !== wc ||
        event.senderFrame !== wc.mainFrame ||
        event.senderFrame?.url !== page
      )
        return;
      if (payload === null) {
        done();
        return;
      }
      if (
        typeof payload === "string" &&
        payload.length <= 600 &&
        payload.trim()
      )
        done(payload.trim());
    });
    wc.once("destroyed", () => {
      profile.removeAllListeners("will-download");
      profile.webRequest.onBeforeRequest(null);
    });
    wc.once("render-process-gone", () => {
      if (this.view === view) done();
    });
    view.setBackgroundColor("#00000000");
    view.setBounds(bounds);
    view.setVisible(false);
    owner.contentView.addChildView(view);
    try {
      await wc.loadURL(page);
      if (this.view !== view || !current() || wc.isDestroyed()) return false;
      wc.send("cba:annotation-editor-state", {
        locale,
        theme,
        imageUnavailable,
        note,
      });
      view.setVisible(true);
      // Never bring the OS window to front. A user click in the already
      // focused window may transfer focus between its child views.
      if (owner.isFocused()) wc.focus();
      return true;
    } catch {
      return false;
    }
  }

  close(owner: BrowserWindow) {
    const view = this.view;
    this.view = undefined;
    if (!view) return;
    if (!owner.isDestroyed()) owner.contentView.removeChildView(view);
    const wc = view.webContents;
    if (!wc.isDestroyed()) wc.close({ waitForBeforeUnload: false });
  }
}
