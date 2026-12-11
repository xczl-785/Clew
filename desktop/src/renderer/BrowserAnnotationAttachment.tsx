import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Icon } from "./parts";
import { useI18n } from "./i18n";
import type { AnnotationDraftRow } from "./annotation-draft-owner";
import "./browser-annotation-attachment.css";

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
  const [position, setPosition] = useState({ left: 0, bottom: 0, width: 320 });
  const show = () => {
    clearTimeout(timer.current);
    const a = anchor.current?.getBoundingClientRect();
    const conversation = anchor.current
      ?.closest(".conversation")
      ?.getBoundingClientRect();
    if (!a || !conversation) return;
    const width = Math.min(370, conversation.width - 24);
    setPosition({
      width,
      left: Math.max(
        conversation.left + 12,
        Math.min(a.left, conversation.right - width - 12),
      ),
      bottom: innerHeight - a.top + 6,
    });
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
    <div
      className="browser-annotation-attachment"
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
      <button
        type="button"
        className="browser-annotation-chip"
        aria-expanded={open}
        onClick={() => (open ? setOpen(false) : show())}
      >
        <Icon n="comment" size={14} />
        {t(
          `${rows.length} 条注释`,
          `${rows.length} annotation(s)`,
          `${rows.length} 條註解`,
        )}
      </button>
      <button
        type="button"
        className="browser-annotation-detach"
        disabled={disabled}
        aria-label={t(
          "移除批注附件，保留网页草稿",
          "Detach annotations and keep page drafts",
          "移除批註附件，保留網頁草稿",
        )}
        onClick={detach}
      >
        <Icon n="close" size={12} />
      </button>
      {open &&
        createPortal(
          <div
            ref={panel}
            role="group"
            aria-label={t("待发送批注", "Annotation attachments", "待傳送批註")}
            className="browser-annotation-attachment-panel"
            style={position}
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
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                e.preventDefault();
                setOpen(false);
                anchor.current?.querySelector("button")?.focus();
              }
            }}
          >
            {rows.map((row) => (
              <article key={row.key}>
                <div className="browser-annotation-thumb">
                  {row.draft.image ? (
                    <img
                      src={"data:image/png;base64," + row.draft.image}
                      alt={t("网页截图", "Page screenshot", "網頁截圖")}
                    />
                  ) : (
                    <Icon n="image" size={20} />
                  )}
                  <span>{row.draft.number}</span>
                </div>
                <div className="browser-annotation-copy">
                  <header>
                    <code>{row.draft.anchor.tag}</code>
                    <span>{row.draft.anchor.text}</span>
                  </header>
                  <p>{row.draft.note}</p>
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
                <div className="browser-annotation-row-actions">
                  <button
                    type="button"
                    className="ib"
                    disabled={disabled || !row.available}
                    title={t("返回网页编辑", "Edit on page", "返回網頁編輯")}
                    aria-label={t("编辑批注", "Edit annotation", "編輯批註")}
                    onClick={() => {
                      setOpen(false);
                      edit(row);
                    }}
                  >
                    <Icon n="pencil" size={14} />
                  </button>
                  <button
                    type="button"
                    className="ib"
                    disabled={disabled}
                    title={t("删除批注", "Delete annotation", "刪除批註")}
                    aria-label={t("删除批注", "Delete annotation", "刪除批註")}
                    onClick={() => remove(row)}
                  >
                    <Icon n="trash" size={14} />
                  </button>
                </div>
              </article>
            ))}
          </div>,
          document.body,
        )}
    </div>
  );
}
