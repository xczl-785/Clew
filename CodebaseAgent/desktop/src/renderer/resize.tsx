import React, { useEffect, useRef, useState } from "react";
export function Divider({
  side,
  value,
  save,
}: {
  side: "nav" | "review";
  value: number | undefined;
  save: (n: number) => void;
}) {
  const el = useRef<HTMLDivElement>(null),
    drag = useRef(false),
    [preview, setPreview] = useState<number | null>(null);
  const bounds = () =>
    side === "nav"
      ? [156, Math.max(156, Math.min(390, window.innerWidth - 540))]
      : [
          250,
          Math.max(250, Math.min(660, Math.floor(window.innerWidth * 0.52))),
        ];
  const clamp = (n: number) => {
    const [lo, hi] = bounds();
    return Math.max(lo, Math.min(hi, Math.round(n)));
  };
  const write = (n: number) => {
    el.current
      ?.closest<HTMLElement>(".app")
      ?.style.setProperty(
        side === "nav" ? "--usernav" : "--userreview",
        clamp(n) + "px",
      );
  };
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
  const fromX = (x: number) =>
    clamp(side === "nav" ? x : window.innerWidth - x);
  return (
    <div
      className={"splitter " + side}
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
        drag.current = true;
        e.currentTarget.setPointerCapture(e.pointerId);
        setPreview(current());
      }}
      onPointerMove={(e) => {
        if (drag.current) {
          const n = fromX(e.clientX);
          write(n);
          setPreview(n);
        }
      }}
      onPointerUp={(e) => {
        if (!drag.current) return;
        drag.current = false;
        const n = fromX(e.clientX);
        write(n);
        save(n);
        setPreview(null);
        if (e.currentTarget.hasPointerCapture(e.pointerId))
          e.currentTarget.releasePointerCapture(e.pointerId);
      }}
      onPointerCancel={() => {
        drag.current = false;
        setPreview(null);
        if (value) write(value);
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
