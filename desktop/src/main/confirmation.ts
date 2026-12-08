import { BrowserWindow } from "electron";
import path from "node:path";
import { pathToFileURL } from "node:url";
import type { ShellUI } from "../shared";

export type ConfirmationCopy = {
  message: string;
  detail: string;
  action: string;
  cancel?: string;
  locale?: string;
  warning?: boolean;
  theme?: ShellUI["theme"];
};

const active = new WeakSet<BrowserWindow>();

/** Present a main-owned decision in a window with no workbench IPC bridge. */
export async function askConfirmation(
  parent: BrowserWindow,
  copy: ConfirmationCopy,
): Promise<boolean> {
  if (parent.isDestroyed() || active.has(parent)) return false;
  const page = pathToFileURL(
    path.join(__dirname, "renderer", "confirmation.html"),
  ).href;
  const prompt = new BrowserWindow({
    parent,
    modal: true,
    show: false,
    width: 488,
    height: 224,
    useContentSize: true,
    resizable: false,
    minimizable: false,
    maximizable: false,
    fullscreenable: false,
    skipTaskbar: true,
    autoHideMenuBar: true,
    title:
      copy.locale === "en"
        ? "Clew Desktop · Confirm action"
        : copy.locale === "zh-Hant"
          ? "Clew Desktop · 確認操作"
          : "Clew Desktop · 确认操作",
    webPreferences: {
      preload: path.join(__dirname, "confirmation-preload.cjs"),
      partition: "cba-confirmation",
      contextIsolation: true,
      sandbox: true,
      nodeIntegration: false,
      webviewTag: false,
      devTools: false,
    },
  });
  active.add(parent);
  const wc = prompt.webContents;
  wc.session.setPermissionRequestHandler((_wc, _permission, cb) => cb(false));
  wc.session.setPermissionCheckHandler(() => false);
  wc.session.webRequest.onBeforeRequest((details, callback) =>
    callback({ cancel: details.url !== page }),
  );
  wc.setWindowOpenHandler(() => ({ action: "deny" }));
  wc.on("will-navigate", (event) => event.preventDefault());
  wc.on("will-attach-webview", (event) => event.preventDefault());

  return new Promise((resolve) => {
    let pending = true;
    let visible = false;
    const authorized = (
      event: Electron.IpcMainEvent | Electron.IpcMainInvokeEvent,
    ) =>
      pending &&
      !parent.isDestroyed() &&
      event.sender === wc &&
      event.senderFrame === wc.mainFrame &&
      event.senderFrame?.url === page;
    function finish(accepted = false) {
      if (!pending) return;
      pending = false;
      parent.removeListener("closed", cancel);
      if (!prompt.isDestroyed()) prompt.destroy();
      active.delete(parent);
      resolve(accepted);
    }
    const cancel = () => finish();
    wc.ipc.handle("cba-confirmation:copy", (event) => {
      if (!authorized(event)) throw Error("untrusted_caller");
      return copy;
    });
    wc.ipc.on("cba-confirmation:ready", (event) => {
      if (!authorized(event) || visible) return;
      visible = true;
      prompt.show();
    });
    wc.ipc.on("cba-confirmation:answer", (event, answer: unknown) => {
      if (authorized(event)) finish(visible && answer === true);
    });
    parent.once("closed", cancel);
    prompt.once("closed", cancel);
    wc.once("render-process-gone", cancel);
    wc.once("preload-error", cancel);
    void prompt.loadURL(page).catch(cancel);
  });
}
