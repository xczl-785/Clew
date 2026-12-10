import type { BrowserAnnotationAnchor } from "../shared";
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
  | { kind: "verify"; href: string }
  | { kind: "painted"; href: string };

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
    };
  };
  let state = isolated.__clewAnnotation;
  if (input.kind === "clear") {
    state?.host.remove();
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
    state = isolated.__clewAnnotation = { host, label, children: [] };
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
): Promise<BrowserAnnotationAnchor | boolean | null> {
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
