import { ipcRenderer } from "electron";
import type { ConfirmationCopy } from "./main/confirmation";

window.addEventListener("DOMContentLoaded", async () => {
  const answer = (accepted: boolean) =>
    ipcRenderer.send("cba-confirmation:answer", accepted);
  try {
    const copy: ConfirmationCopy = await ipcRenderer.invoke(
      "cba-confirmation:copy",
    );
    const title = document.querySelector<HTMLElement>("#confirmation-title")!;
    const detail = document.querySelector<HTMLElement>("#confirmation-detail")!;
    const cancel = document.querySelector<HTMLButtonElement>(
      "#confirmation-cancel",
    )!;
    const accept = document.querySelector<HTMLButtonElement>(
      "#confirmation-accept",
    )!;
    document.documentElement.dataset.theme = copy.theme ?? "system";
    document.documentElement.dataset.tone = copy.warning
      ? "warning"
      : "default";
    if (copy.locale) document.documentElement.lang = copy.locale;
    if (copy.cancel) cancel.textContent = copy.cancel;
    title.textContent = copy.message;
    detail.textContent = copy.detail;
    accept.textContent = copy.action;
    cancel.addEventListener("click", (event) => {
      if (event.isTrusted) answer(false);
    });
    accept.addEventListener("click", (event) => {
      if (event.isTrusted) answer(true);
    });
    document.addEventListener("keydown", (event) => {
      if (event.isTrusted && event.key === "Escape") {
        event.preventDefault();
        answer(false);
      }
    });
    cancel.focus();
    ipcRenderer.send("cba-confirmation:ready");
  } catch {
    answer(false);
  }
});
