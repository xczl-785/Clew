import {
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { createPortal } from "react-dom";
import { useI18n, useLanguage } from "./i18n";
import { Rich } from "./rich";
import type { DecodedBrowserAnnotations } from "./browser-annotation-delivery";
import "./sent-browser-annotations.css";

/** A read-only projection of actual user text. Image rendering stays with HistoryImages. */
export function SentBrowserAnnotations({
  value,
}: {
  value: DecodedBrowserAnnotations;
}) {
  const t = useI18n();
  const { locale } = useLanguage();
  const id = useId();
  const anchor = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const [open, setOpen] = useState(false);
  const [geometry, setGeometry] = useState<CSSProperties>();
  const keep = () => {
    clearTimeout(timer.current);
    setOpen(true);
  };
  const leave = () => {
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setOpen(false), 150);
  };
  useEffect(() => () => clearTimeout(timer.current), []);
  useLayoutEffect(() => {
    if (!open) return;
    const place = () => {
      const target = anchor.current,
        card = panel.current;
      if (!target || !card) return;
      const rect = target.getBoundingClientRect(),
        width = Math.min(280, innerWidth - 16),
        height = Math.min(card.scrollHeight + 2, 340, innerHeight - 16);
      const top =
        rect.top >= height + 16 ? rect.top - height - 8 : rect.bottom + 8;
      setGeometry({
        position: "fixed",
        width,
        left: Math.max(8, Math.min(rect.left, innerWidth - width - 8)),
        top: Math.max(8, Math.min(top, innerHeight - height - 8)),
        maxHeight: Math.min(340, innerHeight - 16),
      });
    };
    place();
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  }, [open, value]);
  const count = value.annotations.length;
  return (
    <>
      {!!value.text && (
        <div className="sent-browser-annotation-text">
          <Rich text={value.text} />
        </div>
      )}
      <div
        className="sent-browser-annotation-entry"
        onMouseEnter={keep}
        onMouseLeave={leave}
      >
        <button
          ref={anchor}
          type="button"
          className="sent-browser-annotation-chip"
          aria-expanded={open}
          aria-controls={open ? id : undefined}
          onFocus={keep}
          onBlur={leave}
          onClick={() => setOpen(!open)}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              event.stopPropagation();
              clearTimeout(timer.current);
              setOpen(false);
            }
          }}
        >
          <svg
            aria-hidden="true"
            width="13"
            height="13"
            viewBox="0 0 16 16"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.2"
            strokeLinecap="round"
            strokeLinejoin="round"
          >
            <path d="M3 2.5h10a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1H8l-3 2.5v-2.5H3a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1Z" />
            <path d="M5 5.5h6M5 8h4" />
          </svg>
          {t(
            `${count} 条注释`,
            `${count} annotation${count === 1 ? "" : "s"}`,
            `${count} 條註解`,
          )}
        </button>
      </div>
      {value.submittedAt && (
        <time
          className="sent-browser-annotation-time"
          dateTime={value.submittedAt}
          title={t("提交时间", "Submission time", "提交時間")}
        >
          {new Date(value.submittedAt).toLocaleTimeString(locale, {
            hour: "2-digit",
            minute: "2-digit",
          })}
        </time>
      )}
      {open &&
        createPortal(
          <div
            ref={panel}
            id={id}
            role="region"
            aria-label={t("批注内容", "Annotation details", "註解內容")}
            className="sent-browser-annotation-popover"
            style={
              geometry ?? {
                position: "fixed",
                visibility: "hidden",
                width: 280,
              }
            }
            onMouseEnter={keep}
            onMouseLeave={leave}
          >
            {value.annotations.map((note) => (
              <article key={note.number}>
                <div className="sent-browser-annotation-meta">
                  <code>{note.anchor.tag}</code>
                  <span>{note.anchor.text}</span>
                </div>
                <p>{note.note}</p>
              </article>
            ))}
          </div>,
          document.body,
        )}
    </>
  );
}
