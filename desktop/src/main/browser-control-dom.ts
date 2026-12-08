/**
 * Fixed, main-frame-only program. It runs in the existing sandboxed guest's
 * isolated world, not in the workbench or the web page's main JS world.
 * The only argument interpolated is JSON data validated by the host.
 */
export type BrowserControlAction =
  | { action: "observe" }
  | { action: "refresh" }
  | { action: "screenshot" }
  | { action: "click"; reference: number }
  | { action: "type"; reference: number; text: string }
  | { action: "set_range"; reference: number; value: number }
  | { action: "select_option"; reference: number; index: number }
  | {
      action: "canvas_wheel";
      reference: number;
      x: number;
      y: number;
      delta_y: number;
    }
  | { action: "scroll"; direction: "up" | "down" };
type ProgramCall =
  | { kind: "clear" | "invalidate"; token: string }
  | { kind: "marker"; token: string }
  | {
      kind: "check" | "perform";
      token: string;
      origin: string;
      zone: "local" | "public";
      ordinaryDocument?: string;
      referenceStart: number;
      action: BrowserControlAction;
      visible: boolean;
    };
type Position = { x: number; y: number };
type RangeInfo = {
  min: number;
  max: number;
  step: number | "any";
  value: number;
};
type OptionInfo = {
  index: number;
  element: HTMLOptionElement;
  label: string;
  value: string;
};
type Ref = {
  element: Element;
  role: string;
  label: string;
  href?: string;
  range?: RangeInfo;
  options?: OptionInfo[];
  optionsLimited?: boolean;
};
type GuestState = {
  owner: string;
  page: string;
  refs: Map<number, Ref>;
  marker?: AbortController;
  capture?: {
    observer: MutationObserver;
    changed: () => boolean;
    viewport: string;
  };
};

function browserProgram(input: ProgramCall) {
  "use strict";
  const realm = globalThis as typeof globalThis & {
    __cba_browser_actions_v1?: GuestState;
  };
  let state = realm.__cba_browser_actions_v1;
  if (!("action" in input)) {
    if (state?.owner === input.token) {
      state.marker?.abort();
      if (input.kind === "clear") delete realm.__cba_browser_actions_v1;
      if (input.kind !== "marker") {
        state.capture?.observer.disconnect();
        state.capture = undefined;
      }
      if (input.kind === "invalidate") state.refs.clear();
    }
    return { status: "cleared" };
  }
  if (window.top !== window || location.origin !== input.origin)
    return { status: "page_changed" };
  if (state?.owner !== input.token) {
    state?.marker?.abort();
    state?.capture?.observer.disconnect();
    state = realm.__cba_browser_actions_v1 = {
      owner: input.token,
      page: location.href,
      refs: new Map(),
    };
  }
  const current = state;
  // Browser navigation events and action IPC can cross. Also invalidate
  // within the actual document before using a ref after a synchronous SPA URL change.
  if (current.page !== location.href) {
    current.page = location.href;
    current.refs.clear();
    current.marker?.abort();
  }
  const action = input.action;
  const origin = input.origin;
  const compact = (value: string, max: number) =>
    value
      .slice(0, max * 4)
      .replace(/\s+/gu, " ")
      .trim()
      .slice(0, max);

  function inert(element: Element) {
    return !!element.closest(
      '[hidden],[inert],[aria-hidden="true"],[popover]:not(:popover-open),dialog:not([open])',
    );
  }
  function inView(element: Element, exact: boolean): Position | null {
    if (
      !element.isConnected ||
      inert(element) ||
      !element.checkVisibility({
        opacityProperty: true,
        visibilityProperty: true,
        contentVisibilityAuto: true,
      })
    )
      return null;
    const style = getComputedStyle(element);
    if (
      style.visibility !== "visible" ||
      style.display === "none" ||
      Number(style.opacity) === 0
    )
      return null;
    // A wrapping link can have an empty bounding-box midpoint between
    // lines. Choose an actual visible fragment, not somebody else's pixel.
    const fragments = element.getClientRects();
    for (let i = 0; i < Math.min(fragments.length, 12); i++) {
      const rect = fragments[i]!;
      const left = Math.max(0, rect.left);
      const top = Math.max(0, rect.top);
      const right = Math.min(innerWidth, rect.right);
      const bottom = Math.min(innerHeight, rect.bottom);
      if (right - left < 2 || bottom - top < 2) continue;
      const point = { x: (left + right) / 2, y: (top + bottom) / 2 };
      if (exact) {
        const hit = document.elementFromPoint(point.x, point.y);
        if (!hit || !element.contains(hit)) continue;
      }
      return point;
    }
    return null;
  }
  function visibleText(root: Element, max: number) {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    let out = "";
    for (let count = 0; count < 30 && out.length < max * 2; count++) {
      const node = walker.nextNode();
      if (!node) break;
      const parent = node.parentElement;
      if (
        parent &&
        !parent.closest(
          "script,style,textarea,select,option,[contenteditable]",
        ) &&
        inView(parent, false)
      )
        out += " " + (node.nodeValue ?? "").slice(0, max);
    }
    return compact(out, max);
  }
  function secretField(el: Element) {
    // Never read field values. Reject writing to explicit credential-like
    // controls as well as any specialized/hidden/password/file input.
    const hints = [
      el.getAttribute("name"),
      el.id,
      el.getAttribute("autocomplete"),
      el.getAttribute("aria-label"),
      el.getAttribute("placeholder"),
    ]
      .map((value) => value?.slice(0, 130) ?? "")
      .join(" ");
    return /pass(?:word|phrase|code)|secret|token|(?:api|access)[-_ ]?key|one[-_ ]?time|credit|card-?number|credit|cv[cv]|验证码|密码|密钥|令牌/iu.test(
      hints,
    );
  }
  const publicPage = input.zone === "public";
  function publicPath(url: URL) {
    try {
      return !/(?:^|[^\p{L}\p{N}])(?:account|admin|api|auth|billing|checkout|credential|delete|download|login|logout|oauth|password|payment|remove|session|settings|sign[-_]?in|sign[-_]?out|token|upload)(?:[^\p{L}\p{N}]|$)/iu.test(
        decodeURIComponent(url.pathname),
      );
    } catch {
      return false;
    }
  }
  function linkDestination(el: HTMLAnchorElement) {
    try {
      const url = new URL(el.href);
      return url.origin === origin &&
        !url.username &&
        !url.password &&
        !el.hasAttribute("download") &&
        (!el.target || el.target === "_self") &&
        (!publicPage ||
          (!url.search &&
            !el.hasAttribute("ping") &&
            !el.closest("form") &&
            publicPath(url)))
        ? url
        : null;
    } catch {
      return null;
    }
  }
  if (
    publicPage &&
    action.action !== "screenshot" &&
    ((!publicPath(new URL(location.href)) &&
      input.ordinaryDocument !== location.href) ||
      document.querySelector(
        'input[type="password"],input[type="file"],input[autocomplete="one-time-code"],input[autocomplete^="cc-"]',
      ))
  )
    return { status: "restricted_page" };
  if (action.action === "screenshot") {
    const previous = current.capture;
    const changed =
      previous &&
      (previous.changed() || previous.observer.takeRecords().length > 0);
    previous?.observer.disconnect();
    current.capture = undefined;
    const viewport = [
      location.href,
      innerWidth,
      innerHeight,
      scrollX,
      scrollY,
    ].join("\n");
    // Host verifies source, credentials, current GET and native presentation.
    // Keep separate documents/media and editable or sensitive surfaces out of
    // pixels; the mere presence of a drawing or discrete display control is
    // not evidence of a credential flow or of an independent document.
    if (document.readyState !== "complete") return { status: "page_loading" };
    if (!publicPath(new URL(location.href)))
      return { status: "restricted_page", reason: "address_policy" };
    if (document.querySelector("iframe,frame,object,embed,video"))
      return { status: "restricted_page", reason: "embedded_or_media_surface" };
    if (
      document.querySelector(
        'form,input:not([type="range" i]),textarea,dialog[open],[contenteditable],[autocomplete="one-time-code" i],[autocomplete^="cc-" i]',
      ) ||
      Array.from(document.querySelectorAll("input,select")).some(secretField)
    )
      return {
        status: "restricted_page",
        reason: "editable_or_sensitive_surface",
      };
    if (input.kind === "perform")
      return {
        status:
          previous && !changed && previous.viewport === viewport
            ? "ready"
            : "page_changed",
      };
    let mutated = false;
    const observer = new MutationObserver(() => {
      mutated = true;
    });
    observer.observe(document, {
      subtree: true,
      childList: true,
      attributes: true,
      characterData: true,
    });
    current.capture = { observer, changed: () => mutated, viewport };
    return { status: "ready" };
  }
  if (action.action === "refresh") {
    if (document.readyState === "loading") return { status: "page_loading" };
    if (
      document.querySelector(
        'input[type="password"],input[type="file"],input[autocomplete="one-time-code"],input[autocomplete^="cc-"]',
      ) ||
      Array.from(
        document.querySelectorAll("input,textarea,[contenteditable]"),
      ).some(secretField)
    )
      return { status: "restricted_page" };
    return { status: "ready" };
  }
  if (
    publicPage &&
    (action.action === "type" ||
      action.action === "set_range" ||
      action.action === "select_option" ||
      action.action === "canvas_wheel")
  )
    return { status: "public_read_only" };

  function rangeInfo(el: HTMLInputElement): RangeInfo | undefined {
    const attr = (name: string, fallback: number) => {
      const raw = el.getAttribute(name);
      if (
        !raw ||
        !/^-?(?:[0-9]+(?:\.[0-9]+)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?$/.test(raw)
      )
        return fallback;
      const value = Number(raw);
      return Number.isFinite(value) ? value : fallback;
    };
    const min = attr("min", 0);
    const max = attr("max", 100);
    const step = attr("step", 1);
    const value = el.valueAsNumber;
    if (min > max || !Number.isFinite(value)) return;
    return {
      min,
      max,
      step: el.step.toLowerCase() === "any" ? "any" : step > 0 ? step : 1,
      value,
    };
  }

  function ordinaryValueControl(el: Element) {
    return (
      !secretField(el) &&
      !el.matches('[autocomplete="one-time-code" i],[autocomplete^="cc-" i]')
    );
  }

  function selectOptions(el: HTMLSelectElement): OptionInfo[] {
    const options: OptionInfo[] = [];
    for (let index = 0; index < Math.min(12, el.options.length); index++) {
      const item = el.options[index]!;
      if (
        item.hidden ||
        item.matches(":disabled,[aria-disabled=true]") ||
        inert(item)
      )
        continue;
      const label = compact(item.label, 60);
      if (label && !secretField(item) && !disallowedLabel(label))
        options.push({ index, element: item, label, value: item.value });
    }
    return options;
  }

  function disallowedLabel(label: string) {
    return /dangerous|sign[ -]?(?:in|out)|log[ -]?(?:in|out)|register account|delete|remove all|place order|buy now|charge payment|pay now|登录|登錄|注册|註冊|删除|刪除|清空|付款|下单|下單/iu.test(
      label,
    );
  }

  function control(el: Element, exact: boolean) {
    if (!inView(el, exact) || el.matches(":disabled,[aria-disabled=true]"))
      return null;
    const explicit = el.getAttribute("role");
    let role: string;
    let range: RangeInfo | undefined;
    let options: OptionInfo[] | undefined;
    let optionsLimited: boolean | undefined;
    if (publicPage && !(el instanceof HTMLAnchorElement)) return null;
    if (el instanceof HTMLInputElement) {
      if (el.readOnly || !ordinaryValueControl(el)) return null;
      if (el.type === "range") {
        range = rangeInfo(el);
        if (!range) return null;
        role = "slider";
      } else if (["text", "search"].includes(el.type)) role = "textbox";
      else return null;
    } else if (el instanceof HTMLSelectElement) {
      if (el.multiple || el.size > 1 || !ordinaryValueControl(el)) return null;
      options = selectOptions(el);
      if (!options.length) return null;
      optionsLimited = el.options.length > 12;
      role = "combobox";
    } else if (el instanceof HTMLCanvasElement) {
      if (secretField(el)) return null;
      role = "canvas";
    } else if (el instanceof HTMLButtonElement) {
      // Do not treat submitting/resetting a form as an ordinary widget action.
      if (el.form && el.type !== "button") return null;
      role = "button";
    } else if (
      // Native toggle only. Other elements can still qualify through the
      // existing explicit ARIA button branch below.
      el instanceof HTMLElement &&
      el.localName === "summary" &&
      el.parentElement instanceof HTMLDetailsElement &&
      el.parentElement.querySelector(":scope > summary") === el
    ) {
      role = "button";
    } else if (el instanceof HTMLAnchorElement && el.hasAttribute("href")) {
      if (!linkDestination(el)) return null;
      role = "link";
    } else if (explicit === "button" && el instanceof HTMLElement) {
      role = "button";
    } else return null;
    const label = compact(
      el.getAttribute("aria-label") ||
        (el instanceof HTMLInputElement || el instanceof HTMLSelectElement
          ? Array.from(el.labels ?? [])
              .slice(0, 2)
              .map((label) => visibleText(label, 80))
              .join(" ") ||
            (el.getAttribute("placeholder") ?? "")
          : el instanceof HTMLCanvasElement
            ? el.getAttribute("title") || "Canvas"
            : visibleText(el, 100)),
      100,
    );
    if (!label || disallowedLabel(label)) return null;
    return {
      role,
      label,
      href: el instanceof HTMLAnchorElement ? el.href : undefined,
      range,
      options,
      optionsLimited,
    };
  }

  function paintPointer(point: Position) {
    current.marker?.abort();
    const life = (current.marker = new AbortController());
    const pin = document.createElement("span");
    pin.setAttribute("aria-hidden", "true");
    pin.setAttribute("data-cba-agent-pointer", "");
    // Decorative only: guest CSS should not make it capture input. No path,
    // content, reference, secret, or grant identifier is written to the DOM.
    const fixed = {
      all: "initial",
      position: "fixed",
      left: point.x + "px",
      top: point.y + "px",
      width: "26px",
      height: "28px",
      display: "block",
      "z-index": "2147483647",
      "pointer-events": "none",
      contain: "strict",
    };
    for (const [k, v] of Object.entries(fixed))
      pin.style.setProperty(k, v, "important");
    const root = pin.attachShadow({ mode: "closed" });
    const ns = "http://www.w3.org/2000/svg";
    const svg = document.createElementNS(ns, "svg");
    svg.setAttribute("width", "26");
    svg.setAttribute("height", "28");
    svg.setAttribute("viewBox", "0 0 26 28");
    svg.style.pointerEvents = "none";
    const arrow = document.createElementNS(ns, "path");
    arrow.setAttribute("d", "M2 2v20l5-5 4 8 4-2-4-8h8Z");
    arrow.setAttribute("fill", "#6366f1");
    arrow.setAttribute("stroke", "#fff");
    arrow.setAttribute("stroke-width", "1.6");
    arrow.setAttribute("stroke-linejoin", "round");
    svg.append(arrow);
    root.append(svg);
    document.documentElement.append(pin);
    const dismiss = () => life.abort();
    const timeout = setTimeout(dismiss, 900);
    life.signal.addEventListener(
      "abort",
      () => {
        clearTimeout(timeout);
        pin.remove();
      },
      { once: true },
    );
    window.addEventListener("scroll", dismiss, {
      capture: true,
      signal: life.signal,
    });
    window.addEventListener("resize", dismiss, { signal: life.signal });
  }

  if (action.action === "observe") {
    if (!document.body || document.readyState === "loading")
      return { status: "page_loading" };
    current.refs.clear();
    const walker = document.createTreeWalker(
      document.body,
      NodeFilter.SHOW_ELEMENT,
    );
    const controls: {
      reference: number;
      role: string;
      label: string;
      range?: RangeInfo;
      options?: { index: number; label: string; selected: boolean }[];
      options_limited?: boolean;
    }[] = [];
    const visible: string[] = [];
    let visited = 0;
    let controlsBytes = 0;
    let limited = false;
    const encoder = new TextEncoder();
    let nextReference = input.referenceStart;
    for (; visited < 1200; visited++) {
      const next = walker.nextNode();
      if (!next) break;
      if (!(next instanceof Element)) continue;
      if (
        controls.length < 24 &&
        next.matches("button,a[href],input,select,canvas,summary,[role=button]")
      ) {
        const found = control(next, true);
        if (found) {
          const item = {
            reference: nextReference,
            role: found.role,
            label: found.label,
            ...(found.range ? { range: found.range } : {}),
            ...(found.options
              ? {
                  options: found.options.map(({ index, label, element }) => ({
                    index,
                    label,
                    selected: element.selected,
                  })),
                  options_limited: found.optionsLimited,
                }
              : {}),
          };
          const bytes = encoder.encode(JSON.stringify(item)).byteLength + 1;
          // Reserve room for the existing eight text snippets in the 12KiB
          // host receipt. Never make an omitted reference actionable.
          if (controlsBytes + bytes <= 7_500) {
            controlsBytes += bytes;
            current.refs.set(nextReference++, { element: next, ...found });
            controls.push(item);
          } else limited = true;
        }
      } else if (
        visible.length < 8 &&
        next.matches("h1,h2,h3,p,[role=status],[role=alert],output") &&
        inView(next, false)
      ) {
        const content = visibleText(next, 150);
        if (
          content &&
          !visible.includes(content) &&
          !/(?:password|secret|token|(?:api|access)[-_ ]?key|密钥|密鑰|密码|密碼|验证码|驗證碼)\s*[:=：]/iu.test(
            content,
          )
        )
          visible.push(content);
      }
    }
    return {
      status: "observed",
      controls,
      visible,
      limited: limited || visited === 1200 || controls.length === 24,
    };
  }
  if (action.action === "scroll") {
    if (input.kind === "check") return { status: "ready" };
    current.marker?.abort();
    current.refs.clear();
    const amount = Math.max(80, Math.floor(innerHeight * 0.65));
    window.scrollBy(0, action.direction === "down" ? amount : -amount);
    return { status: "action_issued", observation_required: true };
  }

  const ref = current.refs.get(action.reference);
  if (!ref?.element.isConnected) return { status: "stale_reference" };
  const { element } = ref;
  const identity = control(element, false);
  if (
    !identity ||
    identity.role !== ref.role ||
    identity.label !== ref.label ||
    identity.href !== ref.href
  )
    return { status: "stale_reference" };
  if (action.action === "canvas_wheel") {
    if (!(element instanceof HTMLCanvasElement) || identity.role !== "canvas")
      return { status: "unsupported_target" };
    const bounds = element.getBoundingClientRect();
    const point = {
      x: bounds.left + bounds.width * action.x,
      y: bounds.top + bounds.height * action.y,
    };
    if (document.elementFromPoint(point.x, point.y) !== element)
      return { status: "target_obscured" };
    if (input.kind === "check") return { status: "ready" };
    current.refs.clear();
    if (input.visible) paintPointer(point);
    // One wheel event scoped to the observed element. No trusted user gesture,
    // focus, pointer press or default workbench/document scroll.
    element.dispatchEvent(
      new WheelEvent("wheel", {
        bubbles: true,
        cancelable: true,
        composed: true,
        view: window,
        clientX: point.x,
        clientY: point.y,
        deltaY: action.delta_y,
        deltaMode: 0,
      }),
    );
    return { status: "action_issued", observation_required: true };
  }
  const point = inView(element, true);
  if (!point) return { status: "target_obscured" };
  let valueControl: (() => void) | undefined;
  if (action.action === "set_range") {
    if (
      !(element instanceof HTMLInputElement) ||
      identity.role !== "slider" ||
      !identity.range ||
      !ref.range
    )
      return { status: "unsupported_target" };
    if (
      identity.range.min !== ref.range.min ||
      identity.range.max !== ref.range.max ||
      identity.range.step !== ref.range.step
    )
      return { status: "stale_reference" };
    // Reuse Chromium's own range and step sanitization without writing to the
    // live element. Auto-clamp/round is not the value the Agent requested.
    const probe = document.createElement("input");
    probe.type = "range";
    for (const name of ["min", "max", "step", "value"])
      if (element.hasAttribute(name))
        probe.setAttribute(name, element.getAttribute(name)!);
    probe.valueAsNumber = action.value;
    if (probe.valueAsNumber !== action.value || !probe.validity.valid)
      return { status: "invalid_range_value" };
    const setter = Object.getOwnPropertyDescriptor(
      HTMLInputElement.prototype,
      "valueAsNumber",
    )?.set;
    if (!setter) return { status: "unsupported_target" };
    valueControl = () => setter.call(element, action.value);
  } else if (action.action === "select_option") {
    if (!(element instanceof HTMLSelectElement) || identity.role !== "combobox")
      return { status: "unsupported_target" };
    const observed = ref.options?.find((entry) => entry.index === action.index);
    if (!observed) return { status: "unknown_option" };
    const valid = identity.options?.find(
      (entry) => entry.index === action.index,
    );
    if (
      !valid ||
      valid.element !== observed.element ||
      valid.value !== observed.value ||
      valid.label !== observed.label
    )
      return { status: "stale_reference" };
    const setter = Object.getOwnPropertyDescriptor(
      HTMLSelectElement.prototype,
      "selectedIndex",
    )?.set;
    if (!setter) return { status: "unsupported_target" };
    valueControl = () => setter.call(element, action.index);
  } else if (action.action === "type") {
    if (
      !(element instanceof HTMLInputElement) ||
      identity.role !== "textbox" ||
      (element.maxLength >= 0 && action.text.length > element.maxLength)
    )
      return { status: "unsupported_target" };
    const setter = Object.getOwnPropertyDescriptor(
      HTMLInputElement.prototype,
      "value",
    )?.set;
    if (!setter) return { status: "unsupported_target" };
    valueControl = () => setter.call(element, action.text);
  } else if (
    !(element instanceof HTMLElement) ||
    !["button", "link"].includes(identity.role)
  )
    return { status: "unsupported_target" };
  if (input.kind === "check") return { status: "ready" };
  current.refs.clear();

  if (publicPage) {
    const destination =
      element instanceof HTMLAnchorElement ? linkDestination(element) : null;
    if (!destination) return { status: "public_read_only" };
    // Don't fire a site's click/input handler. In-document fragments are a
    // read/navigation aid only. Other destinations go back to the trusted
    // host for URL policy and native navigation, never through page scripts.
    if (input.visible) paintPointer(point);
    if (
      destination.pathname === location.pathname &&
      !location.search &&
      destination.hash
    ) {
      try {
        const section = document.getElementById(
          decodeURIComponent(destination.hash.slice(1)),
        );
        if (!section) return { status: "unsupported_target" };
        if (input.visible) paintPointer(point);
        section.scrollIntoView();
        return { status: "action_issued", observation_required: true };
      } catch {
        return { status: "unsupported_target" };
      }
    }
    if (input.visible) paintPointer(point);
    return { status: "navigate_link", url: destination.href };
  }

  // Use the exact element and present its hit only at dispatch. No mouse
  // injection, native focus changes, synthetic drag trajectory or key hooks.
  if (input.visible) paintPointer(point);
  if (action.action === "click") (element as HTMLElement).click();
  else if (valueControl) {
    valueControl();
    element.dispatchEvent(
      new Event("input", { bubbles: true, composed: true }),
    );
    if (element.isConnected)
      element.dispatchEvent(new Event("change", { bubbles: true }));
  }
  return { status: "action_issued", observation_required: true };
}

const browserCode = "(" + browserProgram.toString() + ")";
const browserWorld = 847;

// The host supplies the verified response URL and its prior ordinary anchor.
// Exact absolute href avoids a document's <base>; replace the fragment
// in place instead of adding a second history entry after the document GET.
export function restoreBrowserFragment(
  contents: Pick<Electron.WebContents, "executeJavaScriptInIsolatedWorld">,
  documentHref: string,
  fragment: string,
): Promise<boolean> {
  const code = `(() => {
      if (location.href !== ${JSON.stringify(documentHref)}) return false;
      location.replace(${JSON.stringify(documentHref + fragment)});
      return true;
    })()`;
  return contents.executeJavaScriptInIsolatedWorld(
    browserWorld,
    [{ code }],
    false,
  );
}

export function runBrowserProgram(
  contents: Pick<Electron.WebContents, "executeJavaScriptInIsolatedWorld">,
  input: ProgramCall,
): Promise<{ status: string; [key: string]: unknown }> {
  const code =
    browserCode +
    "(" +
    JSON.stringify(input)
      .replace(/\u2028/g, "\\u2028")
      .replace(/\u2029/g, "\\u2029") +
    ")";
  return contents.executeJavaScriptInIsolatedWorld(
    browserWorld,
    [{ code }],
    false,
  );
}
