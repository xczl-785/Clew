import { ipcRenderer } from "electron";

// This isolated preload never exposes a bridge or sends a result to the
// product renderer. No page script can access ipcRenderer.
window.addEventListener("DOMContentLoaded", () => {
  const form = document.querySelector("form");
  const key = document.querySelector<HTMLInputElement>("#api-key");
  const info = document.querySelector<HTMLElement>("#credential-error");
  if (!form || !key || !info) return;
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
