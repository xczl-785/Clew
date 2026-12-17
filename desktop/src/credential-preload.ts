import { ipcRenderer } from "electron";

// This isolated preload never exposes a bridge or sends a result to the
// product renderer. No page script can access ipcRenderer.
window.addEventListener("DOMContentLoaded", () => {
  const form = document.querySelector("form");
  const key = document.querySelector<HTMLInputElement>("#api-key");
  const info = document.querySelector<HTMLElement>("#credential-error");
  if (!form || !key || !info) return;
  const pat = location.hash === "#inline-pat";
  const bearer = location.hash === "#inline-bearer";
  if (pat || bearer || location.hash === "#inline") {
    key.required = false;
    key.placeholder = bearer ? "Bearer token" : pat ? "PAT" : "sk-...";
    key.setAttribute(
      "aria-label",
      bearer ? "Bearer token" : pat ? "PAT" : "API Key",
    );
    let last = false;
    const report = () => {
      const next = key.value.trim().length > 0;
      if (next !== last) {
        last = next;
        ipcRenderer.send("cba-credential:inline-state", next);
      }
    };
    key.addEventListener("input", report);
    key.addEventListener("keydown", (event) => {
      if (event.key !== "Tab") return;
      event.preventDefault();
      ipcRenderer.send("cba-credential:inline-tab", event.shiftKey);
    });
    // Never place the secret on clipboard/drag data via this private field.
    for (const name of ["copy", "cut", "dragstart"])
      key.addEventListener(name, (event) => event.preventDefault());
    form.addEventListener("submit", (event) => event.preventDefault());
    ipcRenderer.on(
      "cba-credential:inline-command",
      (_event, command: unknown) => {
        if (!command || typeof command !== "object") return;
        const value = command as {
          kind?: unknown;
          nonce?: unknown;
          theme?: unknown;
        };
        if (value.kind === "read" && typeof value.nonce === "string") {
          key.disabled = true;
          ipcRenderer.send(
            "cba-credential:inline-reply",
            value.nonce,
            key.value,
          );
        } else if (value.kind === "clear") {
          key.value = "";
          key.disabled = false;
          report();
        } else if (value.kind === "unlock") {
          key.disabled = false;
        } else if (value.kind === "focus") {
          key.focus();
        } else if (
          value.kind === "theme" &&
          (value.theme === "light" ||
            value.theme === "dark" ||
            value.theme === "system")
        ) {
          document.documentElement.dataset.theme = value.theme;
        }
      },
    );
    window.addEventListener("pagehide", () => {
      key.value = "";
    });
    document.documentElement.dataset.mode = "inline";
    ipcRenderer.send("cba-credential:inline-state", false);
    return;
  }
  let sending = false;
  const cancel = () => {
    key.value = "";
    void ipcRenderer.invoke("cba-credential:cancel").catch(() => {});
  };
  document.querySelector("#cancel")?.addEventListener("click", cancel);
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      cancel();
    }
  });
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    if (sending) return;
    sending = true;
    const secret = key.value;
    key.value = "";
    void ipcRenderer.invoke("cba-credential:submit", secret).catch(() => {
      sending = false;
      info.textContent = "密钥未接收，请检查后重试。";
      key.focus();
    });
  });
  key.focus();
});
