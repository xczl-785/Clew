import { ipcRenderer } from "electron";
import type {
  AnnotationSurfaceAction,
  AnnotationSurfaceState,
} from "./main/browser-annotation-editor";

window.addEventListener("DOMContentLoaded", () => {
  const byId = <T extends HTMLElement>(id: string) =>
    document.getElementById(id) as T;
  const editor = byId<HTMLElement>("editor"),
    input = document.querySelector("textarea")!,
    submit = byId<HTMLButtonElement>("submit"),
    markers = byId<HTMLDivElement>("markers"),
    preview = byId<HTMLButtonElement>("preview"),
    toolbar = byId<HTMLDivElement>("toolbar");
  let state: AnnotationSurfaceState | undefined,
    editorKey: string | undefined,
    hovered: number | undefined;
  let pendingMove: { x: number; y: number } | undefined,
    drag: { x: number; y: number; left: number; top: number } | undefined,
    toolbarPosition: { x: number; y: number } | undefined;
  const send = (value: AnnotationSurfaceAction) =>
    ipcRenderer.send("cba:annotation-surface-action", value);
  const allowedBackground = (target: EventTarget | null) =>
    target === document.body ||
    target === document.documentElement ||
    target === markers;
  const placeToolbar = () => {
    if (!toolbarPosition) return;
    const x = Math.max(
        12,
        Math.min(innerWidth - toolbar.offsetWidth - 12, toolbarPosition.x),
      ),
      y = Math.max(
        12,
        Math.min(innerHeight - toolbar.offsetHeight - 12, toolbarPosition.y),
      );
    toolbar.style.left = x + "px";
    toolbar.style.top = y + "px";
    toolbar.style.bottom = "auto";
  };
  const showPreview = () => {
    const note = state?.drafts.find((d) => d.number === hovered),
      mark = state?.layout.markers.find((m) => m.number === hovered);
    preview.hidden = !note || !mark || !!state?.editing || !!state?.hidden;
    if (preview.hidden || !note || !mark || !state) return;
    preview.textContent = note.note || "";
    const x = Math.max(
      6,
      Math.min(
        mark.rect.x * state.zoom + mark.rect.width * state.zoom - 8,
        innerWidth - 32,
      ),
    );
    preview.style.left = Math.max(6, Math.min(x, innerWidth - 246)) + "px";
    preview.style.top =
      Math.max(
        4,
        Math.min(
          mark.rect.y * state.zoom + 14,
          innerHeight - preview.offsetHeight - 8,
        ),
      ) + "px";
  };
  const render = (next: AnnotationSurfaceState) => {
    state = next;
    document.body.style.cursor = next.active ? "crosshair" : "default";
    document.documentElement.style.colorScheme = next.theme;
    const zh = next.locale.toLowerCase().startsWith("zh"),
      tw = /(?:tw|hant)/i.test(next.locale);
    const copy = (zhText: string, en: string, hant = zhText) =>
      zh ? (tw ? hant : zhText) : en;
    toolbar.hidden = !next.active && !next.editing;
    byId("count").textContent =
      copy("正在批注", "Annotating", "正在批註") + " · " + next.drafts.length;
    byId("finish").textContent = copy("发送", "Send", "傳送");
    byId("cancel").textContent = copy("取消", "Cancel");
    submit.textContent = copy("保存", "Save", "儲存");
    input.placeholder = copy(
      "描述你希望如何调整这里…",
      "Describe how you want to change this…",
      "描述你希望如何調整這裡…",
    );
    byId("no-image").textContent = copy("无图", "No image", "無圖");
    const captureLabel = copy(
      "截取屏幕截图（暂未实现）",
      "Capture screenshot (not implemented yet)",
      "擷取螢幕截圖（暫未實作）",
    );
    byId("capture").title = captureLabel;
    byId("capture").setAttribute("aria-label", captureLabel);
    for (const id of ["hide", "clear", "finish", "stop"])
      (byId(id) as HTMLButtonElement).disabled =
        !!next.editing ||
        ((id === "clear" || id === "finish") && !next.drafts.length);
    byId("hide").setAttribute("aria-pressed", String(next.hidden));
    byId("hide").title = copy(
      next.hidden ? "显示标记" : "隐藏标记",
      next.hidden ? "Show markers" : "Hide markers",
      next.hidden ? "顯示標記" : "隱藏標記",
    );
    markers.hidden = next.hidden;
    for (const old of markers.querySelectorAll<HTMLButtonElement>(".mark"))
      if (
        !next.layout.markers.some(
          (mark) => String(mark.number) === old.dataset.number,
        )
      )
        old.remove();
    for (const mark of next.layout.markers) {
      let button = markers.querySelector<HTMLButtonElement>(
        '[data-number="' + mark.number + '"]',
      );
      if (!button) {
        button = document.createElement("button");
        button.className = "mark";
        button.textContent = String(mark.number);
        button.dataset.number = String(mark.number);
        button.addEventListener("pointerenter", () => {
          hovered = mark.number;
          showPreview();
        });
        button.addEventListener("pointerleave", (event) => {
          if (event.relatedTarget !== preview) {
            hovered = undefined;
            showPreview();
          }
        });
        button.addEventListener("focus", () => {
          hovered = mark.number;
          showPreview();
        });
        button.addEventListener("click", () =>
          send({ action: "edit", number: mark.number }),
        );
        markers.append(button);
      }
      button.disabled = !!next.editing;
      button.setAttribute(
        "aria-label",
        copy("批注", "Annotation", "批註") + " " + mark.number,
      );
      button.style.left =
        Math.max(
          4,
          Math.min(
            innerWidth - 30,
            (mark.rect.x + mark.rect.width) * next.zoom - 8,
          ),
        ) + "px";
      button.style.top = Math.max(4, mark.rect.y * next.zoom - 10) + "px";
    }
    editor.hidden = !next.editing;
    if (next.editing) {
      const selection = next.editing.selection,
        rect = next.layout.current || selection.anchor.rect;
      const width = Math.min(320, innerWidth - 24),
        height = editor.offsetHeight;
      editor.style.width = width + "px";
      editor.style.left =
        Math.max(12, Math.min(rect.x * next.zoom, innerWidth - width - 12)) +
        "px";
      editor.style.top =
        Math.max(
          12,
          Math.min(
            (rect.y + rect.height) * next.zoom + 10,
            innerHeight - height - 12,
          ),
        ) + "px";
      byId("target").querySelector("code")!.textContent = selection.anchor.tag;
      byId("target").querySelector("span")!.textContent =
        selection.anchor.text || selection.anchor.tag;
      byId("number").textContent = next.editing.removable
        ? "#" + selection.number
        : copy("新批注", "New note", "新批註");
      byId("delete").hidden = !next.editing.removable;
      byId("no-image").hidden = !selection.imageUnavailable;
      if (editorKey !== next.editing.key) {
        editorKey = next.editing.key;
        input.value = selection.note || "";
        input.focus();
      }
      submit.disabled = !input.value.trim();
    } else editorKey = undefined;
    showPreview();
    placeToolbar();
  };
  ipcRenderer.on(
    "cba:annotation-surface-state",
    (_event, next: AnnotationSurfaceState) => render(next),
  );
  input.addEventListener("input", () => {
    submit.disabled = !input.value.trim();
  });
  document.querySelector("form")!.addEventListener("submit", (event) => {
    event.preventDefault();
    if (input.value.trim())
      send({ action: "save", note: input.value.trim().slice(0, 600) });
  });
  byId("cancel").addEventListener("click", () => send({ action: "cancel" }));
  byId("delete").addEventListener("click", () =>
    send({ action: "remove", number: state?.editing?.selection.number }),
  );
  for (const action of ["hide", "clear", "finish", "stop"] as const)
    byId(action).addEventListener("click", () => send({ action }));
  preview.addEventListener("click", () => {
    if (hovered !== undefined) send({ action: "edit", number: hovered });
  });
  preview.addEventListener("pointerleave", (event) => {
    if (
      !(event.relatedTarget instanceof Element) ||
      !event.relatedTarget.closest(".mark")
    ) {
      hovered = undefined;
      showPreview();
    }
  });
  document.addEventListener("pointermove", (event) => {
    if (allowedBackground(event.target) && state?.active && !state.editing)
      pendingMove = { x: event.clientX, y: event.clientY };
  });
  document.addEventListener(
    "click",
    (event) => {
      if (state?.editing && !editor.contains(event.target as Node)) {
        event.preventDefault();
        event.stopImmediatePropagation();
        send({ action: "cancel" });
        return;
      }
      if (allowedBackground(event.target) && state?.active)
        send({ action: "pick", x: event.clientX, y: event.clientY });
    },
    true,
  );
  document.addEventListener(
    "wheel",
    (event) => {
      event.preventDefault();
      if (!state?.editing)
        send({
          action: "scroll",
          x: event.clientX,
          y: event.clientY,
          deltaX: -event.deltaX,
          deltaY: -event.deltaY,
        });
    },
    { passive: false },
  );
  document.addEventListener("keydown", (event) => {
    if (event.isComposing) return;
    if (event.key === "Escape") {
      event.preventDefault();
      send({ action: state?.editing ? "cancel" : "stop" });
    } else if (
      state?.editing &&
      event.key === "Enter" &&
      (event.ctrlKey || event.metaKey)
    ) {
      event.preventDefault();
      if (input.value.trim())
        send({ action: "save", note: input.value.trim().slice(0, 600) });
    } else if (
      !state?.editing &&
      (event.key === "ArrowUp" || event.key === "ArrowDown") &&
      event.target === document.body
    ) {
      event.preventDefault();
      send({ action: event.key === "ArrowUp" ? "parent" : "child" });
    }
  });
  const handle = byId("drag");
  handle.addEventListener("pointerdown", (event) => {
    if (state?.editing) return;
    const r = toolbar.getBoundingClientRect();
    drag = { x: event.clientX, y: event.clientY, left: r.left, top: r.top };
    handle.setPointerCapture(event.pointerId);
  });
  handle.addEventListener("pointermove", (event) => {
    if (!drag) return;
    toolbarPosition = {
      x: drag.left + event.clientX - drag.x,
      y: drag.top + event.clientY - drag.y,
    };
    placeToolbar();
  });
  for (const name of ["pointerup", "pointercancel"] as const)
    handle.addEventListener(name, () => {
      drag = undefined;
    });
  handle.addEventListener("keydown", (event) => {
    if (!event.key.startsWith("Arrow")) return;
    event.preventDefault();
    const r = toolbar.getBoundingClientRect(),
      step = event.shiftKey ? 20 : 5;
    toolbarPosition = {
      x:
        r.left +
        (event.key === "ArrowLeft"
          ? -step
          : event.key === "ArrowRight"
            ? step
            : 0),
      y:
        r.top +
        (event.key === "ArrowUp"
          ? -step
          : event.key === "ArrowDown"
            ? step
            : 0),
    };
    placeToolbar();
  });
  window.addEventListener("resize", () => {
    if (state) render(state);
  });
  window.addEventListener("blur", () => {
    drag = undefined;
  });
  setInterval(() => {
    if (pendingMove) {
      send({ action: "hover", ...pendingMove });
      pendingMove = undefined;
    }
    if (document.visibilityState === "visible") send({ action: "layout" });
  }, 100);
});
