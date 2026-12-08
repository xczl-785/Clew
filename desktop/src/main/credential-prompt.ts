import { BrowserWindow } from "electron";
import path from "node:path";
import { pathToFileURL } from "node:url";

const SUBMIT = "cba-credential:submit";
const CANCEL = "cba-credential:cancel";
const SAFE_BYTES = 2560;

export function validProtectedSecret(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.trim().length > 0 &&
    Buffer.byteLength(value, "utf8") <= SAFE_BYTES &&
    !/[\p{Cc}\p{Cf}]/u.test(value)
  );
}

/** A different WebContents, no application IPC and no credentials in its URL. */
export async function askProtectedSecret(
  parent: BrowserWindow,
): Promise<string> {
  if (process.platform !== "win32" && process.platform !== "darwin")
    throw Error("protected_credential_unsupported");
  if (parent.isDestroyed()) throw Error("confirmation_cancelled");

  const page = pathToFileURL(
    path.join(__dirname, "renderer", "credential.html"),
  ).href;
  const prompt = new BrowserWindow({
    parent,
    modal: true,
    show: false,
    width: 455,
    height: 250,
    resizable: false,
    minimizable: false,
    maximizable: false,
    fullscreenable: false,
    skipTaskbar: true,
    autoHideMenuBar: true,
    title: "Clew Desktop · 本机凭据",
    backgroundColor: "#fafafa",
    webPreferences: {
      preload: path.join(__dirname, "credential-preload.cjs"),
      partition: "cba-protected-credential",
      contextIsolation: true,
      sandbox: true,
      nodeIntegration: false,
      webSecurity: true,
      webviewTag: false,
      devTools: false,
    },
  });
  const wc = prompt.webContents;
  const ss = wc.session;
  ss.setPermissionRequestHandler((_c, _p, callback) => callback(false));
  ss.setPermissionCheckHandler(() => false);
  // The in-memory partition is not used by the application window.
  ss.webRequest.onBeforeRequest((details, callback) =>
    callback({ cancel: details.url !== page }),
  );
  wc.setWindowOpenHandler(() => ({ action: "deny" }));
  wc.on("will-navigate", (event) => event.preventDefault());
  wc.on("will-attach-webview", (event) => event.preventDefault());

  return new Promise<string>((resolve, reject) => {
    let open = true;
    const authorized = (event: Electron.IpcMainInvokeEvent) =>
      open &&
      event.sender === wc &&
      event.senderFrame === wc.mainFrame &&
      event.senderFrame?.url === page;

    function finish(result?: string) {
      if (!open) return;
      open = false;
      // Per-WebContents handlers die with the window. The application page
      // has no handler, bridge, or reply capable of reading the input.
      if (!prompt.isDestroyed()) prompt.destroy();
      if (result === undefined) reject(Error("confirmation_cancelled"));
      else resolve(result);
    }
    wc.ipc.handle(CANCEL, (event) => {
      if (!authorized(event)) throw Error("untrusted_caller");
      finish();
    });
    wc.ipc.handle(SUBMIT, (event, value: unknown) => {
      if (!authorized(event)) throw Error("untrusted_caller");
      if (!validProtectedSecret(value)) throw Error("invalid_protected_secret");
      finish(value);
    });
    prompt.once("closed", () => finish());
    wc.once("render-process-gone", () => finish());
    prompt.once("ready-to-show", () => {
      if (!prompt.isDestroyed()) prompt.show();
    });
    void prompt.loadURL(page).catch(() => finish());
  });
}
