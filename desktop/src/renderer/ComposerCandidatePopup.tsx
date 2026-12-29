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
          className="ext-completion ext-candidate-card fixed z-popover m-0 flex flex-col overflow-hidden rounded-panel border border-control bg-surface p-[5px] shadow-float [&>.ext-toolbar]:flex [&>.ext-toolbar]:shrink-0 [&>.ext-toolbar]:items-center [&>.ext-toolbar]:justify-between [&>.ext-toolbar]:gap-[5px] [&>.ext-toolbar]:ps-[7px] [&>.ext-toolbar]:pe-[5px] [&>.ext-toolbar]:pb-[3px] [&>.ext-toolbar_small]:my-[0.15rem] [&>.ext-toolbar_small]:text-xs [&>.ext-toolbar_small]:font-medium [&>.ext-toolbar_small]:text-muted [&>.ext-toolbar_button]:min-h-[22px] [&>.ext-toolbar_button]:whitespace-nowrap [&>.ext-toolbar_button]:px-[0.35rem] [&>.ext-toolbar_button]:py-[0.1rem] [&>.ext-toolbar_button]:text-[0.7rem] [&>.ext-toolbar_button]:text-muted [&>.ext-toolbar_button[aria-pressed=true]]:bg-active [&>.ext-toolbar_button[aria-pressed=true]]:text-primary [&>[role=status]]:my-[0.15rem] [&>[role=status]]:shrink-0 [&>[role=status]]:px-[7px] [&>[role=status]]:pt-[3px] [&>[role=status]]:pb-[5px] [&>[role=status]]:text-xs [&>[role=status]]:text-muted [&>ul]:m-0 [&>ul]:min-h-0 [&>ul]:list-none [&>ul]:overflow-auto [&>ul]:overscroll-contain [&>ul]:px-px [&>ul]:py-0 [&>ul]:[scrollbar-width:thin] [&>ul>li]:flex [&>ul>li]:min-h-[25px] [&>ul>li]:cursor-pointer [&>ul>li]:items-center [&>ul>li]:gap-1.5 [&>ul>li]:rounded [&>ul>li]:px-1.5 [&>ul>li]:py-[3px] [&>ul>li]:text-primary [&>ul>li:hover]:bg-hover [&>ul>li[aria-selected=true]]:bg-workbench-selected [&>ul>li>svg]:shrink-0 [&_strong]:text-sm [&_strong]:font-medium [&_strong]:leading-[18px] [&_small]:text-xs [&_small]:leading-[17px] [&_small]:text-muted [&_.ext-candidate-copy]:grid [&_.ext-candidate-copy]:min-w-0 [&_.ext-candidate-copy]:flex-1 [&_.ext-candidate-copy]:gap-px [&_.ext-candidate-copy]:whitespace-pre-wrap [&_.ext-candidate-copy]:wrap-anywhere [&_.ext-candidate-path]:flex [&_.ext-candidate-path]:items-baseline [&_.ext-candidate-path]:gap-2 [&_.ext-candidate-path]:whitespace-nowrap [&_.ext-candidate-path>strong]:min-w-0 [&_.ext-candidate-path>strong]:truncate [&_.ext-candidate-path>small]:min-w-0 [&_.ext-candidate-path>small]:truncate"
          data-testid={test}
          style={{ visibility: "hidden" }}
        >
          {children}
        </div>,
        host,
      )
    : null;
}
