import { useEffect, useRef, useState } from "react";
import { Image, MessageSquareText, Pencil, Trash2, X } from "lucide-react";
import {
  Button,
  IconButton,
  Popover,
  PopoverTrigger,
  PopoverContent,
} from "./ui";
import { useI18n } from "./i18n";
import type { AnnotationDraftRow } from "./annotation-draft-owner";

export function BrowserAnnotationAttachment({
  rows,
  disabled,
  edit,
  remove,
  detach,
}: {
  rows: readonly AnnotationDraftRow[];
  disabled: boolean;
  edit: (row: AnnotationDraftRow) => void;
  remove: (row: AnnotationDraftRow) => void;
  detach: () => void;
}) {
  const t = useI18n();
  const anchor = useRef<HTMLDivElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const [open, setOpen] = useState(false);
  const show = () => {
    clearTimeout(timer.current);
    setOpen(true);
  };
  const hide = () => {
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setOpen(false), 100);
  };
  useEffect(() => () => clearTimeout(timer.current), []);
  useEffect(() => {
    setOpen(false);
  }, [rows.length === 0]);
  if (!rows.length) return null;
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <div
        className="browser-annotation-attachment relative flex w-fit items-center rounded-[9px] border border-subtle bg-raised pe-6"
        ref={anchor}
        onMouseEnter={show}
        onMouseLeave={hide}
        onFocus={show}
        onBlur={(e) => {
          if (
            !anchor.current?.contains(e.relatedTarget) &&
            !panel.current?.contains(e.relatedTarget)
          )
            hide();
        }}
      >
        <PopoverTrigger asChild>
          <Button
            type="button"
            variant="ghost"
            className="browser-annotation-chip h-auto gap-1.5 px-2 py-[5px] text-xs"
            aria-expanded={open}
            onKeyDown={(event) => {
              if (event.key === "ArrowDown" && open) {
                event.preventDefault();
                panel.current
                  ?.querySelector<HTMLButtonElement>("button:not(:disabled)")
                  ?.focus();
              }
            }}
          >
            <MessageSquareText size={14} />
            {t(
              `${rows.length} 条注释`,
              `${rows.length} annotation(s)`,
              `${rows.length} 條註解`,
            )}
          </Button>
        </PopoverTrigger>
        <IconButton
          type="button"
          className="browser-annotation-detach absolute end-[3px] h-[22px] w-[19px] text-muted"
          disabled={disabled}
          aria-label={t(
            "移除批注附件，保留网页草稿",
            "Detach annotations and keep page drafts",
            "移除批註附件，保留網頁草稿",
          )}
          onClick={detach}
        >
          <X size={12} />
        </IconButton>
      </div>
      <PopoverContent
        ref={panel}
        role="group"
        aria-label={t("待发送批注", "Annotation attachments", "待傳送批註")}
        className="browser-annotation-attachment-panel box-border max-h-[min(340px,55vh,var(--radix-popover-content-available-height))] w-[370px] max-w-[min(calc(100vw-24px),var(--radix-popover-content-available-width))] overflow-auto rounded-[14px] bg-raised px-3 py-1 [&_article+article]:border-t [&_article+article]:border-subtle"
        side="top"
        align="start"
        collisionPadding={12}
        collisionBoundary={
          anchor.current?.closest(".conversation") ?? undefined
        }
        onOpenAutoFocus={(event) => event.preventDefault()}
        onCloseAutoFocus={(event) => event.preventDefault()}
        onEscapeKeyDown={(event) => {
          event.preventDefault();
          clearTimeout(timer.current);
          // Focus first: the trigger's focus opens the panel on ordinary entry.
          anchor.current?.querySelector("button")?.focus();
          setOpen(false);
        }}
        onMouseEnter={show}
        onMouseLeave={hide}
        onFocus={() => clearTimeout(timer.current)}
        onBlur={(e) => {
          if (
            !panel.current?.contains(e.relatedTarget) &&
            !anchor.current?.contains(e.relatedTarget)
          )
            hide();
        }}
      >
        {rows.map((row) => (
          <article key={row.key} className="flex gap-2.5 py-3">
            <div className="browser-annotation-thumb relative grid h-[34px] w-[42px] shrink-0 place-items-center rounded-[5px] border border-subtle bg-surface text-muted">
              {row.draft.image ? (
                <img
                  className="size-full rounded object-cover"
                  src={"data:image/png;base64," + row.draft.image}
                  alt={t("网页截图", "Page screenshot", "網頁截圖")}
                />
              ) : (
                <Image size={20} />
              )}
              <span className="absolute -bottom-[3px] -end-[3px] grid size-3.5 place-items-center rounded-full border border-canvas bg-action text-[9px] text-action-foreground">
                {row.draft.number}
              </span>
            </div>
            <div className="browser-annotation-copy min-w-0 flex-1 [&_small]:block [&_small]:text-[11px] [&_small]:text-warn">
              <header className="flex min-w-0 items-center gap-1.5 text-[11px] text-muted">
                <code className="shrink-0 rounded bg-hover px-[5px] text-[10px]">
                  {row.draft.anchor.tag}
                </code>
                <span className="truncate">{row.draft.anchor.text}</span>
              </header>
              <p className="mt-1.5 wrap-anywhere whitespace-pre-wrap text-xs leading-[19px]">
                {row.draft.note}
              </p>
              {!row.available && (
                <small>
                  {t(
                    "来源页面已不可编辑",
                    "Source page is unavailable for editing",
                    "來源網頁已無法編輯",
                  )}
                </small>
              )}
              {row.draft.imageUnavailable && (
                <small>{t("无图", "No image", "無圖")}</small>
              )}
            </div>
            <div className="browser-annotation-row-actions flex shrink-0">
              <IconButton
                type="button"
                className="ib size-6"
                disabled={disabled || !row.available}
                title={t("返回网页编辑", "Edit on page", "返回網頁編輯")}
                aria-label={t("编辑批注", "Edit annotation", "編輯批註")}
                onClick={() => {
                  setOpen(false);
                  edit(row);
                }}
              >
                <Pencil size={14} />
              </IconButton>
              <IconButton
                type="button"
                className="ib size-6"
                disabled={disabled}
                title={t("删除批注", "Delete annotation", "刪除批註")}
                aria-label={t("删除批注", "Delete annotation", "刪除批註")}
                onClick={() => remove(row)}
              >
                <Trash2 size={14} />
              </IconButton>
            </div>
          </article>
        ))}
      </PopoverContent>
    </Popover>
  );
}
