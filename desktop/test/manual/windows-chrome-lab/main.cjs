// Manual Windows-only native-frame probe. Never shipped with Clew Desktop.
if (process.platform !== "win32") throw Error("Requires a native Windows GUI");
const path = require("node:path");
const { app, BrowserWindow, Menu } = require("electron");

const mode = app.commandLine.getSwitchValue("cba-chrome-mode") || "plain";
const state = app.commandLine.getSwitchValue("user-data-dir");
if (!["plain", "overlay"].includes(mode) || !path.isAbsolute(state))
  throw Error(
    "Pass --cba-chrome-mode=plain|overlay and a private absolute --user-data-dir",
  );
app.setPath("userData", state);
let probeWindow;
app.whenReady().then(async () => {
  Menu.setApplicationMenu(
    Menu.buildFromTemplate([{ role: "editMenu" }, { role: "windowMenu" }]),
  );
  const win = (probeWindow = new BrowserWindow({
    title: "Clew Windows Chrome Lab",
    width: 960,
    height: 620,
    minWidth: 680,
    minHeight: 510,
    autoHideMenuBar: true,
    ...(mode === "overlay"
      ? { titleBarStyle: "hidden", titleBarOverlay: true }
      : {}),
    webPreferences: {
      sandbox: true,
      contextIsolation: true,
      nodeIntegration: false,
    },
  }));
  win.on("closed", () => {
    probeWindow = null;
  });
  win.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
  win.webContents.on("will-navigate", (event) => event.preventDefault());
  win.webContents.on("console-message", ({ message }) => {
    if (message.startsWith("CLEW_CHROME_LAB ")) console.log(message);
  });
  await win.loadFile(path.join(__dirname, "index.html"), { query: { mode } });
});
app.on("window-all-closed", () => app.quit());
