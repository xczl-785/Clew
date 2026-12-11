type StateListener = (event: unknown, state: unknown) => void;
const listeners = new Set<StateListener>();
window.addEventListener("message", (event) => {
  if (event.source !== parent || event.origin !== location.origin) return;
  if (event.data?.channel !== "clew-preview-surface-state") return;
  for (const listener of listeners) listener(undefined, event.data.value);
});

/** Preview build alias only. Production preload continues to import Electron. */
export const ipcRenderer = {
  on(channel: string, listener: StateListener) {
    if (channel !== "cba:annotation-surface-state")
      throw Error("Unsupported preview surface subscription");
    listeners.add(listener);
    return ipcRenderer;
  },
  send(channel: string, value: unknown) {
    if (channel !== "cba:annotation-surface-action")
      throw Error("Unsupported preview surface action");
    parent.postMessage(
      { channel: "clew-preview-surface-action", value },
      location.origin,
    );
  },
};

window.addEventListener("DOMContentLoaded", () => {
  parent.postMessage(
    { channel: "clew-preview-surface-ready" },
    location.origin,
  );
});
