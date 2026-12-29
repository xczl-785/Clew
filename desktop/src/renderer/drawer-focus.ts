import { useLayoutEffect, useRef, useSyncExternalStore } from "react";

// Keep in step with the shell drawer breakpoint. Review is not modal.
const query = "(max-width: 750px)";
const isNarrow = () => window.matchMedia(query).matches;
const subscribe = (update: () => void) => {
  const media = window.matchMedia(query);
  media.addEventListener("change", update);
  return () => media.removeEventListener("change", update);
};
const focusable =
  "button, a[href], input, select, textarea, summary, [tabindex]";
function usable(candidate: HTMLElement | null): candidate is HTMLElement {
  return (
    !!candidate?.isConnected &&
    !candidate.matches(":disabled") &&
    !candidate.closest("[inert], [hidden]") &&
    candidate.getClientRects().length > 0 &&
    getComputedStyle(candidate).visibility === "visible"
  );
}

export function useDrawerFocus(nav: boolean) {
  const shell = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const prior = useRef<HTMLElement | null>(null);
  const narrow = useSyncExternalStore(subscribe, isNarrow);
  const open = narrow && nav;

  useLayoutEffect(() => {
    if (!open) {
      // Remember the position before React applies inert, including resizing
      // the native window while the conversation still owns focus.
      const remember = (e: FocusEvent) => {
        if (e.target instanceof HTMLElement && e.target !== document.body)
          prior.current = e.target;
      };
      document.addEventListener("focusin", remember);
      return () => document.removeEventListener("focusin", remember);
    }
    const root = shell.current;
    const navPanel = root?.querySelector<HTMLElement>("nav.nav-workbench");
    if (!root || !navPanel) return;
    const close = trigger.current;
    const from = prior.current;
    const previousTabIndex = navPanel.getAttribute("tabindex");
    navPanel.tabIndex = -1;
    const isFront = (target: EventTarget | null) =>
      target === close || (target instanceof Node && navPanel.contains(target));
    const inDialog = () =>
      !!document.querySelector(
        'dialog:modal, [data-ui="dialog-content"][data-state="open"], [data-ui="dropdown-content"][data-state="open"], [data-ui="select-content"][data-state="open"]',
      );
    const stops = () =>
      [close, ...navPanel.querySelectorAll<HTMLElement>(focusable)].filter(
        (el): el is HTMLElement => usable(el) && el.tabIndex >= 0,
      );
    // Start on the navigation landmark, not an actionable button. A stray
    // Enter while the drawer opens has nothing to trigger.
    const intoDrawer = () => navPanel.focus({ preventScroll: true });
    if (
      !inDialog() &&
      !(
        document.activeElement instanceof Node &&
        navPanel.contains(document.activeElement)
      )
    )
      intoDrawer();

    const boundFocus = (e: FocusEvent) => {
      if (!inDialog() && !isFront(e.target)) intoDrawer();
    };
    const cycle = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || e.key !== "Tab" || inDialog())
        return;
      const all = stops();
      const index = all.indexOf(document.activeElement as HTMLElement);
      if (
        index < 0 ||
        (e.shiftKey && index === 0) ||
        (!e.shiftKey && index === all.length - 1)
      ) {
        e.preventDefault();
        (e.shiftKey ? all.at(-1) : all[0])?.focus({ preventScroll: true });
      }
    };
    document.addEventListener("focusin", boundFocus, true);
    window.addEventListener("keydown", cycle);
    return () => {
      document.removeEventListener("focusin", boundFocus, true);
      window.removeEventListener("keydown", cycle);
      if (previousTabIndex === null) navPanel.removeAttribute("tabindex");
      else navPanel.setAttribute("tabindex", previousTabIndex);
      requestAnimationFrame(() => {
        if (
          !root.isConnected ||
          root.hasAttribute("data-nav-drawer") ||
          inDialog()
        )
          return;
        const active = document.activeElement;
        // A deliberate sidebar action (such as New conversation) may already
        // have focused its new destination. Do not pull focus back from it.
        if (active && active !== document.body && !isFront(active)) return;
        const fallback = usable(from) ? from : close;
        if (usable(fallback)) fallback.focus({ preventScroll: true });
      });
    };
  }, [open]);

  return { open, shell, trigger };
}
