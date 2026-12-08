import "./windows-chrome.css";

type Overlay = EventTarget & {
  visible: boolean;
  getTitlebarAreaRect(): Pick<DOMRectReadOnly, "x" | "y" | "width" | "height">;
};

function installWindowsChrome() {
  // The window host alone selects this mode. The usual page (and therefore
  // macOS, Linux and the native-titlebar fallback) never gets these styles.
  if (
    new URLSearchParams(window.location.search).get("cba-window") !== "overlay"
  )
    return;
  const root = document.documentElement;
  const overlay = (navigator as Navigator & { windowControlsOverlay?: Overlay })
    .windowControlsOverlay;
  function layout() {
    if (document.fullscreenElement) {
      root.dataset.cbaWindowChrome = "fullscreen";
      return;
    }
    const rect = overlay?.getTitlebarAreaRect();
    const right = rect ? window.innerWidth - rect.x - rect.width : 0;
    // For unusual geometry (left-side buttons, large obstructions, reports
    // missing at startup), keep app controls below the full caption region.
    const usable =
      overlay?.visible &&
      rect &&
      [rect.x, rect.y, rect.width, rect.height, right].every(Number.isFinite) &&
      rect.x >= 0 &&
      rect.x <= 8 &&
      rect.y >= 0 &&
      rect.width > 0 &&
      rect.height > 0 &&
      rect.y + rect.height <= 72 &&
      right > 0 &&
      right <= 176;
    root.dataset.cbaWindowChrome = usable ? "inline" : "inset";
  }
  layout();
  overlay?.addEventListener("geometrychange", layout);
  window.addEventListener("resize", layout);
  document.addEventListener("fullscreenchange", layout);
}

installWindowsChrome();
