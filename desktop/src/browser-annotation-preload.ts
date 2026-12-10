import { ipcRenderer } from "electron";

window.addEventListener("DOMContentLoaded", () => {
  const form = document.querySelector("form")!;
  const input = document.querySelector("textarea")!;
  const submit = document.querySelector<HTMLButtonElement>("#submit")!;
  const cancel = document.querySelector<HTMLButtonElement>("#cancel")!;
  const status = document.querySelector("#status")!;
  input.addEventListener("input", () => {
    submit.disabled = !input.value.trim();
  });
  const finish = () => {
    if (input.value.trim())
      ipcRenderer.send(
        "cba:annotation-editor-finish",
        input.value.trim().slice(0, 600),
      );
  };
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    finish();
  });
  cancel.addEventListener("click", () =>
    ipcRenderer.send("cba:annotation-editor-finish", null),
  );
  window.addEventListener("keydown", (event) => {
    if (event.isComposing) return;
    if (event.key === "Escape") {
      event.preventDefault();
      ipcRenderer.send("cba:annotation-editor-finish", null);
    } else if (
      event.key === "Enter" &&
      !event.shiftKey &&
      document.activeElement === input
    ) {
      event.preventDefault();
      finish();
    }
  });
  ipcRenderer.on(
    "cba:annotation-editor-state",
    (
      _event,
      state: {
        locale: string;
        theme: "light" | "dark";
        imageUnavailable: boolean;
        note?: string;
      },
    ) => {
      document.documentElement.style.colorScheme =
        state.theme === "dark" ? "dark" : "light";
      const zh = state.locale.toLowerCase().startsWith("zh");
      const tw = /(?:tw|hant)/i.test(state.locale);
      input.placeholder = tw ? "新增批註…" : zh ? "添加批注…" : "Add a note…";
      const add = tw ? "儲存批註" : zh ? "保存批注" : "Save annotation";
      const stop = tw ? "取消批註" : zh ? "取消批注" : "Cancel annotation";
      submit.setAttribute("aria-label", add);
      submit.title = add;
      cancel.setAttribute("aria-label", stop);
      cancel.title = stop;
      if (state.imageUnavailable)
        status.textContent = tw
          ? "此處僅有文字"
          : zh
            ? "此处仅有文字"
            : "Text only for this selection";
      if (typeof state.note === "string") {
        input.value = state.note.slice(0, 600);
        submit.disabled = !input.value.trim();
      }
      input.focus();
    },
  );
});
