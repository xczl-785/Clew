import { windowRootLayout } from "./workbench-layout";
import "./styles/index.css";
// Keep the existing stylesheet cascade independent of how views are split.
import "./rich.css";
import "./sent-browser-annotations.css";
import "./dialogs-polish.css";
import "./activity.css";
import "./review-polish.css";
import "./image-attachments.css";
import "./edit-sent-message.css";
import "./browser-annotation-attachment.css";
import "./extensions.css";
import "./composer-choice-popovers.css";
import "./context-meter.css";
import "./composer-toolbar.css";
import "./protected-key-field.css";
import "./model-management.css";
import "./mcp-settings.css";
import "./markdown-rules-editor.css";
import "./global-rules-settings.css";
import "./settings-pane.css";
import "@xterm/xterm/css/xterm.css";
import "./workspace-files.css";
import "./right-workspace.css";
import "./conversation-find.css";
import "./usage.css";
import "./style.css";
import "./workspace-polish.css";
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
