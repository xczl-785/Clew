import { windowRootLayout } from "./workbench-layout";
import "./styles/index.css";
// Keep the existing stylesheet cascade independent of how views are split.
import "./mcp-settings.css";
import "@xterm/xterm/css/xterm.css";
import "./style.css";
import "./windows-chrome";
import { createRoot } from "react-dom/client";
import { App } from "./App";

declare const __CLEW_UI_KIT__: boolean;
const container = document.getElementById("root")!;
container.className = windowRootLayout;
const root = createRoot(container);
if (__CLEW_UI_KIT__ && window.location.hash === "#ui-kit") {
  // Constant-folded out of packaged builds, including the showcase module.
  void import("./ui/UiKitPreview").then(({ UiKitPreview }) =>
    root.render(<UiKitPreview />),
  );
} else root.render(<App />);
