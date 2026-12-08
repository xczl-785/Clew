import { useLayoutEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";

/** The editor keeps keyboard focus; this popup is not a modal or another input. */
export function ComposerCandidatePopup({
  inputRef,
  test,
  children,
}: {
  inputRef: { current: HTMLTextAreaElement | null };
  test: string;
  children: ReactNode;
}) {
  const anchor = inputRef.current?.form;
  // Stay inside the workbench's modal/inert boundary, outside the clipped dock.
  const host = anchor?.closest(".app") ?? document.body;
  const popup = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const panel = popup.current;
    if (!anchor || !panel) return;
    const header = anchor
      .closest(".conversation")
      ?.querySelector(".thread-head");
    const place = () => {
      const rect = anchor.getBoundingClientRect();
      const viewport = window.visualViewport;
      const left = (viewport?.offsetLeft ?? 0) + 8;
      const right = left + (viewport?.width ?? innerWidth) - 16;
      const top =
        Math.max(
          viewport?.offsetTop ?? 0,
          header?.getBoundingClientRect().bottom ??
            host.getBoundingClientRect().top,
        ) + 8;
      const width = Math.min(rect.width, 560, right - left);
      const bottom = rect.top - 6;
      const maxHeight = Math.min(280, bottom - top);
      panel.style.visibility =
        width > 0 && maxHeight > 0 ? "visible" : "hidden";
      panel.style.left =
        Math.max(left, Math.min(rect.left, right - width)) + "px";
      panel.style.bottom = innerHeight - bottom + "px";
      panel.style.width = Math.max(0, width) + "px";
      panel.style.maxHeight = Math.max(0, maxHeight) + "px";
    };
    place();
    const observe = new ResizeObserver(place);
    observe.observe(anchor);
    observe.observe(host);
    if (header) observe.observe(header);
    window.addEventListener("resize", place);
    document.addEventListener("scroll", place, true);
    window.visualViewport?.addEventListener("resize", place);
    window.visualViewport?.addEventListener("scroll", place);
    return () => {
      observe.disconnect();
      window.removeEventListener("resize", place);
      document.removeEventListener("scroll", place, true);
      window.visualViewport?.removeEventListener("resize", place);
      window.visualViewport?.removeEventListener("scroll", place);
    };
  }, [anchor, host]);
  return anchor
    ? createPortal(
        <div
          ref={popup}
          className="ext-completion ext-candidate-card"
          data-testid={test}
          style={{ visibility: "hidden" }}
        >
          {children}
        </div>,
        host,
      )
    : null;
}
