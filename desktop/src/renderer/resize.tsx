import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
export function Divider({
  side,
  value,
  save,
  expand,
}: {
  side: "nav" | "review";
  value: number | undefined;
  save: (n: number) => void;
  expand?: () => void;
}) {
  const el = useRef<HTMLDivElement>(null),
    drag = useRef<{ x: number; width: number } | null>(null),
    [preview, setPreview] = useState<number | null>(null);
  const shell = () => el.current?.closest<HTMLElement>(".app");
  const bounds = () => {
    if (side === "nav")
      return [156, Math.max(156, Math.min(390, window.innerWidth - 540))];
    const root = shell();
    const width = root?.clientWidth || window.innerWidth;
    const sidebar =
      root?.querySelector(".sidebar")?.getBoundingClientRect().width ?? 0;
    const chatMinimum = root
      ? parseFloat(getComputedStyle(root).getPropertyValue("--review-chat-min"))
      : 352;
    return [250, Math.max(250, Math.min(4000, width - sidebar - chatMinimum))];
  };
  const clamp = (n: number) => {
    const [lo, hi] = bounds();
    return Math.max(lo, Math.min(hi, Math.round(n)));
  };
  const write = (n: number) => {
    shell()?.style.setProperty(
      side === "nav" ? "--usernav" : "--userreview",
      (side === "nav" ? clamp(n) : n) + "px",
    );
  };
  const writePreview = (n: number) => {
    if (side === "nav") write(n);
    else shell()?.style.setProperty("--previewreview", n + "px");
  };
  const clearPreview = () => shell()?.style.removeProperty("--previewreview");
  useLayoutEffect(() => {
    if (side !== "review") return;
    const root = shell();
    return () => {
      root?.style.removeProperty("--previewreview");
    };
  }, [side]);
  const current = () => {
    const g = el.current
      ?.closest(".app")
      ?.querySelector(side === "nav" ? ".sidebar" : ".right-workspace");
    return Math.round(
      g?.getBoundingClientRect().width || (side === "nav" ? 208 : 360),
    );
  };
  useEffect(() => {
    if (value === undefined) return;
    const sync = () => write(value);
    sync();
    window.addEventListener("resize", sync);
    return () => window.removeEventListener("resize", sync);
  }, [value]);
  const fromX = (x: number, start: { x: number; width: number }) =>
    side === "nav" ? x : start.width + start.x - x;
  // Leave a small overshoot so merely touching the last usable split width
  // does not put the user in full screen. No split preference is saved here:
  // the normal Exit Full Screen button restores the previous split width.
  const expands = (n: number, x: number, start: { x: number }) =>
    !!expand && x < start.x && n > bounds()[1] + 12;
  return (
    <div
      className={
        "splitter absolute z-sticky inset-y-0 w-[7px] cursor-col-resize touch-none select-none [@media(max-width:750px)]:hidden before:content-[''] before:block before:w-px before:h-full before:mx-auto hover:before:bg-focus focus-visible:before:bg-focus " +
        (side === "nav"
          ? "nav left-[calc(var(--navw)-3px)]"
          : "review right-[calc(var(--revieww)-3px)]")
      }
      role="separator"
      aria-label={side === "nav" ? "项目侧栏宽度" : "审阅面板宽度"}
      aria-orientation="vertical"
      aria-valuemin={bounds()[0]}
      aria-valuemax={bounds()[1]}
      aria-valuenow={preview ?? value ?? (side === "nav" ? 208 : 360)}
      tabIndex={0}
      ref={el}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        const width = current();
        drag.current = { x: e.clientX, width };
        e.currentTarget.setPointerCapture(e.pointerId);
        setPreview(width);
      }}
      onPointerMove={(e) => {
        const start = drag.current;
        if (!start) return;
        const wanted = fromX(e.clientX, start);
        if (expands(wanted, e.clientX, start)) {
          drag.current = null;
          clearPreview();
          if (e.currentTarget.hasPointerCapture(e.pointerId))
            e.currentTarget.releasePointerCapture(e.pointerId);
          expand?.();
          return;
        }
        const n = clamp(wanted);
        writePreview(n);
        setPreview(n);
      }}
      onPointerUp={(e) => {
        const start = drag.current;
        if (!start) return;
        drag.current = null;
        const wanted = fromX(e.clientX, start);
        clearPreview();
        if (e.currentTarget.hasPointerCapture(e.pointerId))
          e.currentTarget.releasePointerCapture(e.pointerId);
        setPreview(null);
        if (expands(wanted, e.clientX, start)) expand?.();
        else {
          const n = clamp(wanted);
          write(n);
          save(n);
        }
      }}
      onPointerCancel={() => {
        drag.current = null;
        clearPreview();
        setPreview(null);
        if (side === "nav" && value) write(value);
      }}
      onKeyDown={(e) => {
        if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) return;
        e.preventDefault();
        const [lo, hi] = bounds(),
          n =
            e.key === "Home"
              ? lo
              : e.key === "End"
                ? hi
                : clamp(
                    current() +
                      (e.key === "ArrowRight" ? 1 : -1) *
                        (side === "nav" ? 1 : -1) *
                        (e.shiftKey ? 32 : 12),
                  );
        write(n);
        save(n);
      }}
    />
  );
}
