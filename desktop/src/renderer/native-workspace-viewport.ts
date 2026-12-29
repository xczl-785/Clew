import { useLayoutEffect, useRef, type RefObject } from "react";
import type { BrowserPreviewRect } from "../shared";

/** Electron content views are siblings, not layers inside the React page. */
export function useNativeWorkspaceViewport(
  ref: RefObject<HTMLDivElement | null>,
  active: boolean,
  identity: string,
  present: (bounds: BrowserPreviewRect | null) => Promise<unknown>,
  onError: () => void,
) {
  const presentRef = useRef(present);
  presentRef.current = present;
  const errorRef = useRef(onError);
  errorRef.current = onError;
  useLayoutEffect(() => {
    if (!active || !ref.current) return;
    const node = ref.current;
    const panel = node.closest(".right-workspace");
    const send = presentRef.current;
    let last: string | undefined;
    let raf = 0;
    let live = true;
    const update = () => {
      const r = node.getBoundingClientRect();
      const blocked =
        !node.isConnected ||
        !!node.closest("[inert], [hidden]") ||
        [
          ...document.querySelectorAll(
            'dialog[open], [data-ui="dialog-content"][data-state="open"]',
          ),
        ].some((d) => d !== panel);
      const bounds =
        !blocked && r.width > 1 && r.height > 1
          ? { x: r.x, y: r.y, width: r.width, height: r.height }
          : null;
      const key = JSON.stringify(bounds);
      if (key === last) return;
      last = key;
      void send(bounds).catch(() => {
        if (live) errorRef.current();
      });
    };
    const repaint = () => {
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(update);
    };
    const size = new ResizeObserver(update);
    const changes = new MutationObserver(update);
    size.observe(node);
    changes.observe(document.body, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ["open", "hidden", "inert", "data-state"],
    });
    window.addEventListener("resize", repaint);
    update();
    return () => {
      live = false;
      size.disconnect();
      changes.disconnect();
      window.removeEventListener("resize", repaint);
      cancelAnimationFrame(raf);
      void send(null).catch(() => {});
    };
  }, [active, identity, ref]);
}
