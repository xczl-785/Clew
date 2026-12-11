import type { BrowserAnnotationAnchor, BrowserPreviewRect } from "../shared";
import { browserWorld, secretField } from "./browser-control-dom";

type AnnotationCall =
  | { kind: "clear" }
  | {
      kind: "pick";
      href: string;
      number: number;
      x: number;
      y: number;
      lock: boolean;
    }
  | { kind: "step"; href: string; number: number; parent: boolean }
  | { kind: "commit"; href: string; number: number; note: string }
  | { kind: "remove"; href: string; number: number }
  | { kind: "restore"; href: string; number: number }
  | { kind: "display"; href: string; visible: boolean; hidden: boolean }
  | { kind: "layout"; href: string }
  | { kind: "clear-candidate"; href: string }
  | { kind: "verify"; href: string }
  | { kind: "painted"; href: string };

export type AnnotationLayout = {
  markers: { number: number; rect: BrowserPreviewRect }[];
  current?: BrowserPreviewRect;
};

function annotationProgram(
  input: AnnotationCall,
  secretField: (el: Element) => boolean,
) {
  const isolated = globalThis as typeof globalThis & {
    __clewAnnotation?: {
      host: HTMLDivElement;
      label: HTMLDivElement;
      element?: Element;
      children: Element[];
      rect?: string;
      visible: boolean;
      hidden: boolean;
      marks: Map<
        number,
        { element: Element; host: HTMLDivElement; label: HTMLDivElement }
      >;
    };
  };
  let state = isolated.__clewAnnotation;
  if (input.kind === "clear") {
    state?.host.remove();
    state?.marks.forEach((mark) => mark.host.remove());
    delete isolated.__clewAnnotation;
    return null;
  }
  if (window.top !== window || location.href !== input.href) return null;
  const blocked = (element: Element): boolean => {
    if (
      element.closest(
        'iframe,frame,object,embed,video,form,input,textarea,select,option,[contenteditable],[autocomplete="one-time-code" i],[autocomplete^="cc-" i]',
      )
    )
      return true;
    let node: Element | null = element;
    for (let depth = 0; node && depth < 24; node = node.parentElement, depth++)
      if (secretField(node)) return true;
    return !!node;
  };
  const geometry = (element: Element) => {
    if (
      !element.checkVisibility({
        opacityProperty: true,
        visibilityProperty: true,
        contentVisibilityAuto: true,
      })
    )
      return;
    const r = element.getBoundingClientRect();
    const x = Math.max(0, r.left),
      y = Math.max(0, r.top);
    const w = Math.min(innerWidth, r.right) - x,
      h = Math.min(innerHeight, r.bottom) - y;
    return w >= 2 && h >= 2
      ? {
          x: Math.round(x),
          y: Math.round(y),
          width: Math.round(w),
          height: Math.round(h),
        }
      : undefined;
  };
  const positionMarks = () => {
    const markers: AnnotationLayout["markers"] = [];
    state?.marks.forEach((mark, number) => {
      const rect =
        mark.element.isConnected && !blocked(mark.element)
          ? geometry(mark.element)
          : undefined;
      mark.host.style.setProperty(
        "display",
        rect && state?.visible && !state.hidden ? "block" : "none",
        "important",
      );
      if (!rect) return;
      markers.push({ number, rect });
      for (const [key, value] of Object.entries({
        left: rect.x,
        top: rect.y,
        width: rect.width,
        height: rect.height,
      }))
        mark.host.style.setProperty(key, value + "px", "important");
    });
    return markers;
  };
  const numberStyle =
    "position:absolute;right:-18px;top:-10px;width:26px;height:26px;box-sizing:border-box;border:2px solid white;border-radius:50%;background:#2788ef;color:white;text-align:center;font:600 12px/22px system-ui";
  if (input.kind === "layout") {
    const markers = positionMarks();
    const current =
      state?.element?.isConnected && !blocked(state.element)
        ? geometry(state.element)
        : undefined;
    if (state && current)
      for (const [key, value] of Object.entries({
        left: current.x,
        top: current.y,
        width: current.width,
        height: current.height,
      }))
        state.host.style.setProperty(key, value + "px", "important");
    return {
      markers,
      ...(current ? { current } : {}),
    } satisfies AnnotationLayout;
  }
  if (input.kind === "display") {
    if (state) {
      state.visible = input.visible;
      state.hidden = input.hidden;
      if (!input.visible) {
        state.host.style.setProperty("display", "none", "important");
        state.host.remove();
        state.marks.forEach((mark) => mark.host.remove());
      } else {
        if (!state.host.isConnected)
          document.documentElement.append(state.host);
        state.marks.forEach((mark) => {
          if (!mark.host.isConnected)
            document.documentElement.append(mark.host);
        });
      }
    }
    positionMarks();
    return true;
  }
  if (input.kind === "clear-candidate") {
    if (state) {
      state.element = undefined;
      state.host.style.setProperty("display", "none", "important");
    }
    return true;
  }
  if (input.kind === "remove") {
    state?.marks.get(input.number)?.host.remove();
    state?.marks.delete(input.number);
    return true;
  }
  if (input.kind === "restore") {
    const mark = state?.marks.get(input.number);
    const rect =
      mark?.element.isConnected && !blocked(mark.element)
        ? geometry(mark.element)
        : undefined;
    if (!state || !mark || !rect) return null;
    state.element = mark.element;
    state.rect = JSON.stringify(rect);
    state.host.style.setProperty("display", "block", "important");
    state.label.style.cssText = numberStyle;
    state.label.textContent = String(input.number);
    positionMarks();
    return rect;
  }
  if (input.kind === "commit") {
    if (
      !state?.element?.isConnected ||
      blocked(state.element) ||
      !geometry(state.element)
    )
      return false;
    state.marks.get(input.number)?.host.remove();
    const host = document.createElement("div"),
      label = document.createElement("div");
    host.attachShadow({ mode: "closed" }).append(label);
    host.style.cssText =
      "all:initial!important;position:fixed!important;pointer-events:none!important;z-index:2147483646!important";
    label.style.cssText = numberStyle;
    label.textContent = String(input.number);
    document.documentElement.append(host);
    state.marks.set(input.number, { element: state.element, host, label });
    state.host.style.setProperty("display", "none", "important");
    positionMarks();
    return true;
  }
  if (input.kind === "verify" || input.kind === "painted") {
    const el = state?.element;
    const valid = () =>
      location.href === input.href &&
      !!el &&
      el.isConnected &&
      !blocked(el) &&
      state?.host.isConnected &&
      JSON.stringify(geometry(el)) === state.rect;
    if (input.kind === "painted")
      return new Promise<boolean>((resolve) => {
        const fail = setTimeout(() => resolve(false), 180);
        requestAnimationFrame(() =>
          requestAnimationFrame(() => {
            clearTimeout(fail);
            resolve(!!valid());
          }),
        );
      });
    return !!valid();
  }
  if (!state) {
    const host = document.createElement("div");
    // Match the isolation and CSP-safe styling of the Agent's marker, but use
    // an independent node: the screenshot verifier hides the Agent marker only.
    const root = host.attachShadow({ mode: "closed" });
    const label = document.createElement("div");
    root.append(label);
    host.style.setProperty("all", "initial", "important");
    host.style.setProperty("position", "fixed", "important");
    host.style.setProperty("pointer-events", "none", "important");
    host.style.setProperty("z-index", "2147483647", "important");
    host.style.setProperty("outline", "2px solid #2788ef", "important");
    label.style.cssText =
      "position:absolute;max-width:100%;background:#176ac0;color:white;font:12px/1.4 system-ui;white-space:nowrap;overflow:hidden";
    document.documentElement.append(host);
    state = isolated.__clewAnnotation = {
      host,
      label,
      children: [],
      marks: new Map(),
      visible: true,
      hidden: false,
    };
  }
  let element = state.element;
  if (input.kind === "pick") {
    // A click locks the highlighted parent/child when the pointer is still
    // inside it. Otherwise use the actual hit under the click.
    const hit = document.elementFromPoint(input.x, input.y);
    if (!(input.lock && element?.contains(hit))) {
      element = hit ?? undefined;
      state.children = [];
    }
    if (hit && blocked(hit)) element = undefined;
  } else if (element) {
    if (input.parent) {
      if (
        element.parentElement &&
        element.parentElement !== document.documentElement
      ) {
        state.children.push(element);
        element = element.parentElement;
      }
    } else element = state.children.pop() ?? element;
  }
  const rect = element && !blocked(element) ? geometry(element) : undefined;
  if (!element || !rect) {
    state.element = undefined;
    state.host.style.setProperty("display", "none", "important");
    return null;
  }
  state.element = element;
  state.rect = JSON.stringify(rect);
  const safeToken = (value: string) =>
    /^[a-z_][\w-]{0,39}$/i.test(value) ? value : "";
  const tag = safeToken(element.tagName.toLowerCase());
  if (!tag) return null;
  const id = safeToken(element.id);
  const classes = [...element.classList]
    .slice(0, 12)
    .map(safeToken)
    .filter(Boolean)
    .slice(0, 3);
  const label = tag + (id ? "#" + id : classes[0] ? "." + classes[0] : "");
  state.host.style.setProperty("display", "block", "important");
  for (const [key, value] of Object.entries({
    top: rect.y,
    left: rect.x,
    width: rect.width,
    height: rect.height,
  }))
    state.host.style.setProperty(key, value + "px", "important");
  const locked = input.kind === "pick" && input.lock;
  state.label.style.top = "0";
  state.label.style.left = locked ? "50%" : "0";
  state.label.style.transform = locked
    ? rect.y > 12
      ? "translate(-50%, -50%)"
      : "translateX(-50%)"
    : "none";
  state.label.style.padding = "2px 6px";
  state.label.style.borderRadius = locked ? "11px 11px 11px 4px" : "0 0 4px 0";
  state.label.style.outline = locked ? "1px solid #fff" : "none";
  state.label.textContent = locked
    ? String(input.number)
    : label + " · " + rect.width + "×" + rect.height;
  if (locked) state.label.style.cssText = numberStyle;
  else
    state.label.style.cssText =
      "position:absolute;left:0;top:0;max-width:100%;background:#176ac0;color:white;font:12px/1.4 system-ui;white-space:nowrap;overflow:hidden;padding:2px 6px;border-radius:0 0 4px 0";
  if (!locked) return null;
  const ancestors: string[] = [];
  for (
    let node: Element | null = element, depth = 0;
    node && depth < 5;
    node = node.parentElement, depth++
  ) {
    const name = safeToken(node.tagName.toLowerCase());
    if (!name) break;
    const ownId = safeToken(node.id);
    if (ownId) {
      ancestors.unshift("#" + ownId);
      break;
    }
    let index = 1;
    for (
      let sibling = node.previousElementSibling;
      sibling && index < 1000;
      sibling = sibling.previousElementSibling
    )
      index++;
    ancestors.unshift(name + ":nth-child(" + index + ")");
  }
  const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
  let text = "";
  for (let i = 0; i < 32 && text.length < 180; ++i) {
    const node = walker.nextNode();
    if (!node) break;
    const p = node.parentElement;
    if (
      !p ||
      blocked(p) ||
      p.closest("script,style,noscript,template,[hidden],[aria-hidden=true]") ||
      !geometry(p)
    )
      continue;
    text += " " + (node.nodeValue ?? "").slice(0, 180);
  }
  text = text.replace(/\s+/g, " ").trim().slice(0, 180);
  if (
    /(?:password|secret|token|api.?key|验证码|密码|令牌|密钥)\s*[:=：]/iu.test(
      text,
    )
  )
    text = "";
  const style = getComputedStyle(element);
  return {
    tag,
    ...(id ? { id } : {}),
    classes,
    selector: ancestors.join(" > "),
    rect,
    text,
    styles: {
      display: style.display.slice(0, 40),
      fontSize: style.fontSize.slice(0, 40),
      color: style.color.slice(0, 48),
      padding: style.padding.slice(0, 48),
    },
  } satisfies BrowserAnnotationAnchor;
}

export function runBrowserAnnotation(
  contents: Pick<Electron.WebContents, "executeJavaScriptInIsolatedWorld">,
  input: AnnotationCall,
): Promise<
  | BrowserAnnotationAnchor
  | BrowserPreviewRect
  | AnnotationLayout
  | boolean
  | null
> {
  return contents.executeJavaScriptInIsolatedWorld(
    browserWorld,
    [
      {
        code:
          "(" +
          annotationProgram.toString() +
          ")(" +
          JSON.stringify(input)
            .replace(/\u2028/g, "\\u2028")
            .replace(/\u2029/g, "\\u2029") +
          "," +
          secretField.toString() +
          ")",
      },
    ],
    false,
  );
}
