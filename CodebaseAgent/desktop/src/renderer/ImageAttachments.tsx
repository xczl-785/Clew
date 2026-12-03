import React, { useEffect, useRef, useState } from "react";
import type { ImageAttachmentRef, ImageAttachmentPreview } from "../shared";
import { Icon } from "./parts";
import { translate as t } from "./i18n";
import type { ImageDraftRow } from "./image-drafts";
import "./image-attachments.css";

export function imageError(error: unknown): string {
  const code = error instanceof Error ? error.message : String(error);
  if (
    /source_too_large|too_many|image_count|image_limit|size_limit|too_large/.test(
      code,
    )
  )
    return t(
      "图片超出限制。每次最多 4 张，每张原图不超过 16 MiB。",
      "Image limit exceeded. Attach up to 4 images, each source at most 16 MiB.",
      "圖片超出限制。每次最多 4 張，每張原圖不超過 16 MiB。",
    );
  if (
    /unsupported|format|decode|animated|invalid_image|image_invalid|not_normalized|dimensions|pixels/.test(
      code,
    )
  )
    return t(
      "无法处理这张图片。请使用尺寸合理的静态 PNG 或 JPEG。",
      "Cannot prepare this image. Use a reasonably sized static PNG or JPEG.",
      "無法處理這張圖片。請使用尺寸合理的靜態 PNG 或 JPEG。",
    );
  if (/missing|not_found|unavailable|corrupt|image_read_failed/.test(code))
    return t(
      "图片文件不可用。文字记录不受影响，可重新选择原图。",
      "Image is unavailable. Text history is unaffected; you can select the source again.",
      "圖片檔案無法使用。文字紀錄不受影響，可重新選擇原圖。",
    );
  return t(
    "图片未能准备或读取。请重试，原草稿未丢失。",
    "Could not prepare or read the image. Retry; your draft is preserved.",
    "圖片未能準備或讀取。請重試，原草稿未遺失。",
  );
}
export function ImageDraftStrip({
  rows,
  remove,
  disabled,
}: {
  rows: readonly ImageDraftRow[];
  remove: (id: string) => void;
  disabled?: boolean;
}) {
  if (!rows.length) return null;
  return (
    <div
      className="image-draft-strip"
      aria-label={t("待发送图片", "Image attachments", "待傳送圖片")}
      data-testid="composer-images"
    >
      {rows.map((row, i) => (
        <div
          className={
            "image-draft-tile" + (row.status === "failed" ? " failed" : "")
          }
          key={row.id}
        >
          {row.image ? (
            <img
              src={row.image.preview}
              alt={t(`图片 ${i + 1}`, `Image ${i + 1}`, `圖片 ${i + 1}`)}
            />
          ) : (
            <span className="image-draft-placeholder" aria-hidden="true">
              <Icon n="image" size={22} />
            </span>
          )}
          <div className="image-draft-caption" title={row.error || row.name}>
            <span>
              {row.status === "preparing"
                ? t("正在准备…", "Preparing…", "正在準備…")
                : row.status === "sending"
                  ? t("正在提交…", "Submitting…", "正在提交…")
                  : row.status === "failed"
                    ? t("未能准备", "Preparation failed", "未能準備")
                    : row.image
                      ? `${row.image.ref.width} × ${row.image.ref.height}`
                      : ""}
            </span>
          </div>
          <button
            type="button"
            className="image-remove"
            disabled={disabled || row.status === "sending"}
            title={
              row.status === "preparing"
                ? t("取消准备", "Cancel preparation", "取消準備")
                : t("移除图片", "Remove image", "移除圖片")
            }
            aria-label={t(
              `移除图片 ${i + 1}`,
              `Remove image ${i + 1}`,
              `移除圖片 ${i + 1}`,
            )}
            onClick={() => remove(row.id)}
          >
            <Icon n="close" size={13} />
          </button>
          {row.error && (
            <span className="image-draft-error" role="status">
              {row.error}
            </span>
          )}
        </div>
      ))}
    </div>
  );
}

/** Fetch only the selected durable attachment, never every page of history. */
function HistoryImage({
  project,
  thread,
  image,
  position,
  reattach,
}: {
  project: string;
  thread: string;
  image: ImageAttachmentRef;
  position: number;
  reattach?: (id: string) => void;
}) {
  const [value, setValue] = useState<ImageAttachmentPreview>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [expanded, expand] = useState(false);
  const current = useRef(0);
  useEffect(
    () => () => {
      current.current++;
    },
    [project, thread, image.id],
  );
  const show = async () => {
    if (busy) return;
    if (value) {
      expand(!expanded);
      return;
    }
    const generation = ++current.current;
    setBusy(true);
    setError("");
    try {
      const result = await window.cba.attachmentPreview(
        project,
        thread,
        image.id,
      );
      if (generation !== current.current) return;
      setValue(result);
      expand(true);
    } catch (e) {
      if (generation === current.current) setError(imageError(e));
    } finally {
      if (generation === current.current) setBusy(false);
    }
  };
  return (
    <div className="history-image" data-testid="history-image">
      <div className="history-image-actions">
        <button
          type="button"
          className="history-image-open"
          onClick={() => void show()}
          disabled={busy}
          aria-expanded={expanded}
        >
          <Icon n="image" size={16} />
          <span>
            {t(`图片 ${position}`, `Image ${position}`, `圖片 ${position}`)}
          </span>
          <small>
            {image.width} × {image.height}
          </small>
          <span>
            {busy
              ? t("读取中…", "Loading…", "讀取中…")
              : expanded
                ? t("收起", "Collapse", "收起")
                : t("查看", "View", "檢視")}
          </span>
        </button>
        {reattach && (
          <button
            type="button"
            className="link"
            data-testid="history-image-reattach"
            onClick={() => reattach(image.id)}
            title={t(
              "将此图片加入下一条草稿，不立即发送",
              "Attach to the next draft, without sending",
              "將此圖片加入下一則草稿，不立即傳送",
            )}
          >
            {t("再次附加", "Attach again", "再次附加")}
          </button>
        )}
      </div>
      {expanded && value && (
        <img
          className="history-image-preview"
          src={value.preview}
          alt={t(`图片 ${position}`, `Image ${position}`, `圖片 ${position}`)}
        />
      )}
      {error && (
        <p className="image-note" role="status">
          {error}
        </p>
      )}
    </div>
  );
}
export function HistoryImages({
  project,
  thread,
  images,
  reattach,
}: {
  project: string;
  thread: string;
  images: ImageAttachmentRef[];
  reattach?: (id: string) => void;
}) {
  return (
    <div
      className="history-images"
      aria-label={t(
        "本条消息的图片",
        "Images in this message",
        "這則訊息的圖片",
      )}
    >
      {images.slice(0, 4).map((image, i) => (
        <HistoryImage
          key={`${project}:${thread}:${image.id}`}
          project={project}
          thread={thread}
          image={image}
          position={i + 1}
          reattach={reattach}
        />
      ))}
    </div>
  );
}
