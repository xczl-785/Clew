import { useEffect, useId, useRef, useState } from "react";
import { MessageSquareText } from "lucide-react";
import { Button, Popover, PopoverTrigger, PopoverContent } from "./ui";
import { useI18n, useLanguage } from "./i18n";
import { Rich } from "./rich";
import type { DecodedBrowserAnnotations } from "./browser-annotation-delivery";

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
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const [open, setOpen] = useState(false);
  const keep = () => {
    clearTimeout(timer.current);
    setOpen(true);
  };
  const leave = () => {
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setOpen(false), 150);
  };
  useEffect(() => () => clearTimeout(timer.current), []);
  const count = value.annotations.length;
  return (
    <Popover open={open} onOpenChange={setOpen}>
      {!!value.text && (
        <div className="sent-browser-annotation-text mb-2 rounded-[18px] bg-message px-4 py-2.5">
          <Rich text={value.text} />
        </div>
      )}
      <div
        className="sent-browser-annotation-entry flex justify-end"
        onMouseEnter={keep}
        onMouseLeave={leave}
      >
        <PopoverTrigger asChild>
          <Button
            ref={anchor}
            type="button"
            className="sent-browser-annotation-chip min-h-8 gap-[5px] rounded-full border border-subtle bg-raised px-2.5 py-[5px] text-xs leading-5"
            aria-expanded={open}
            aria-controls={open ? id : undefined}
            onFocus={keep}
            onBlur={leave}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
                clearTimeout(timer.current);
                setOpen(false);
              }
            }}
          >
            <MessageSquareText aria-hidden="true" size={13} />
            {t(
              `${count} 条注释`,
              `${count} annotation${count === 1 ? "" : "s"}`,
              `${count} 條註解`,
            )}
          </Button>
        </PopoverTrigger>
      </div>
      {value.submittedAt && (
        <time
          className="sent-browser-annotation-time mt-[7px] block text-end text-[11px] leading-4 text-muted"
          dateTime={value.submittedAt}
          title={t("提交时间", "Submission time", "提交時間")}
        >
          {new Date(value.submittedAt).toLocaleTimeString(locale, {
            hour: "2-digit",
            minute: "2-digit",
          })}
        </time>
      )}
      <PopoverContent
        align="end"
        side="top"
        sideOffset={8}
        collisionPadding={8}
        onOpenAutoFocus={(e) => e.preventDefault()}
        onCloseAutoFocus={(e) => e.preventDefault()}
        id={id}
        role="region"
        aria-label={t("批注内容", "Annotation details", "註解內容")}
        className="sent-browser-annotation-popover max-h-[min(340px,calc(100dvh-16px))] w-[min(280px,calc(100vw-16px))] overflow-y-auto overscroll-contain rounded-2xl bg-raised px-3 py-0 text-primary [scrollbar-width:thin] [&_article]:py-3 [&_article+article]:border-t [&_article+article]:border-subtle [&_p]:mt-1.5 [&_p]:mb-0 [&_p]:text-sm [&_p]:leading-5 [&_p]:whitespace-pre-wrap [&_p]:wrap-anywhere"
        onMouseEnter={keep}
        onMouseLeave={leave}
      >
        {value.annotations.map((note) => (
          <article key={note.number}>
            <div className="sent-browser-annotation-meta flex min-w-0 items-center gap-1.5 text-[11px] leading-4 text-muted [&_code]:shrink-0 [&_code]:rounded [&_code]:bg-hover [&_code]:px-[5px] [&_code]:text-[10px] [&_span]:truncate">
              <code>{note.anchor.tag}</code>
              <span>{note.anchor.text}</span>
            </div>
            <p>{note.note}</p>
          </article>
        ))}
      </PopoverContent>
    </Popover>
  );
}
