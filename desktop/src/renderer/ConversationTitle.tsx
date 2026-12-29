import { useLayoutEffect, useRef, useState } from "react";

const ellipsis = "…";
const graphemes = new Intl.Segmenter(undefined, { granularity: "grapheme" });

function middleEllipsis(title: string, fits: (label: string) => boolean) {
  const characters = Array.from(
    graphemes.segment(title),
    ({ segment }) => segment,
  );
  let low = 2;
  let high = characters.length - 1;
  let best = fits(ellipsis) ? ellipsis : "";
  while (low <= high) {
    const kept = Math.floor((low + high) / 2);
    const head = characters.slice(0, Math.ceil(kept / 2)).join("");
    const tail = characters.slice(-Math.floor(kept / 2)).join("");
    const candidate = head + ellipsis + tail;
    if (fits(candidate)) {
      best = candidate;
      low = kept + 1;
    } else {
      high = kept - 1;
    }
  }
  return best;
}

/** Only the compact presentation changes; the title and accessible name stay complete. */
export function ConversationTitle({ title }: { title: string }) {
  const heading = useRef<HTMLHeadingElement>(null);
  const intrinsic = useRef<HTMLSpanElement>(null);
  const probe = useRef<HTMLSpanElement>(null);
  const [label, setLabel] = useState(title);
  useLayoutEffect(() => {
    const element = heading.current;
    const full = intrinsic.current;
    const ruler = probe.current;
    if (!element || !full || !ruler) return;
    const fit = () => {
      const available = element.getBoundingClientRect().width;
      if (full.getBoundingClientRect().width <= available) {
        setLabel(title);
        return;
      }
      // Measure shaped text in the same font and zoom, including fallback glyphs.
      setLabel(
        middleEllipsis(title, (value) => {
          ruler.textContent = value;
          return ruler.getBoundingClientRect().width <= available;
        }),
      );
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(element);
    observer.observe(full);
    return () => observer.disconnect();
  }, [title]);

  return (
    <h1
      ref={heading}
      className="conversation-title relative m-0 min-w-0 max-w-[30em] flex-[0_1_auto] overflow-hidden text-base font-semibold leading-5 whitespace-nowrap text-workbench-text"
      title={title}
      aria-label={title}
    >
      <span
        ref={intrinsic}
        className="conversation-title-intrinsic invisible block w-max [font:inherit] tracking-[inherit] text-inherit text-clip"
        aria-hidden="true"
      >
        {title}
      </span>
      <span
        className="conversation-title-label absolute inset-0 [font:inherit] tracking-[inherit] text-inherit text-clip"
        aria-hidden="true"
      >
        {label}
      </span>
      <span
        ref={probe}
        className="conversation-title-probe invisible absolute top-0 left-0 block w-max [font:inherit] tracking-[inherit] text-inherit text-clip"
        aria-hidden="true"
      />
    </h1>
  );
}
