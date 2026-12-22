import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { ImageAttachmentRef, ImageAttachmentPreview } from "../shared";
import { Icon } from "./parts";
import {
  galleryDimensions,
  galleryStep,
  galleryZoom,
  thumbnailReadBusy,
} from "./image-viewer-state";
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
  if (/image_dimensions/.test(code))
    return t(
      "图片尺寸过大，请缩小后再添加。",
      "This image is too large in pixels. Resize it and try again.",
      "圖片尺寸過大，請縮小後再加入。",
    );
  if (
    /unsupported|format|decode|animated|invalid_image|image_invalid|not_normalized/.test(
      code,
    )
  )
    return t(
      "无法处理这张图片。支持静态 PNG、JPEG、WebP、BMP 和 GIF 首帧。",
      "Cannot prepare this image. Use a static PNG, JPEG, WebP, BMP or the first frame of a GIF.",
      "無法處理這張圖片。支援靜態 PNG、JPEG、WebP、BMP 和 GIF 首幀。",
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
  testId = "composer-images",
}: {
  rows: readonly ImageDraftRow[];
  remove: (id: string) => void;
  disabled?: boolean;
  testId?: string;
}) {
  if (!rows.length) return null;
  return (
    <div
      className="image-draft-strip"
      aria-label={t("待发送图片", "Image attachments", "待傳送圖片")}
      data-testid={testId}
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

type HistoryScope = { project: string; thread: string };
const imageLabel = (position: number, count: number) =>
  t(
    `图片 ${position}，共 ${count} 张`,
    `Image ${position} of ${count}`,
    `圖片 ${position}，共 ${count} 張`,
  );

type ImageLoad =
  | { phase: "loading" }
  | { phase: "ready"; source: string }
  | { phase: "error"; reason: string };

function HistoryThumb({
  project,
  thread,
  image,
  label,
  open,
}: HistoryScope & {
  image: ImageAttachmentRef;
  label: string;
  open: (source: HTMLButtonElement) => void;
}) {
  const button = useRef<HTMLButtonElement>(null);
  const [load, setLoad] = useState<ImageLoad>({ phase: "loading" });
  useEffect(() => {
    const target = button.current;
    if (!target) return;
    let disposed = false;
    let visible = false;
    let inFlight = false;
    let retry: ReturnType<typeof setTimeout> | undefined;
    const request = () => {
      if (disposed || !visible || inFlight) return;
      inFlight = true;
      void window.clew.attachmentThumbnail(project, thread, image.id).then(
        (value) => {
          if (disposed) return;
          observer.disconnect();
          setLoad({ phase: "ready", source: value.preview });
        },
        (error) => {
          if (disposed) return;
          if (thumbnailReadBusy(error)) {
            inFlight = false;
            // A full local read queue is not a missing file. Retry only while
            // visible; leaving the viewport or its conversation drops the wait.
            if (visible) retry = setTimeout(request, 350);
            return;
          }
          observer.disconnect();
          setLoad({ phase: "error", reason: imageError(error) });
        },
      );
    };
    const observer = new IntersectionObserver((entries) => {
      if (!entries.length) return;
      visible = entries.at(-1)!.isIntersecting;
      clearTimeout(retry);
      if (visible) request();
    });
    observer.observe(target);
    return () => {
      disposed = true;
      clearTimeout(retry);
      observer.disconnect();
    };
  }, [project, thread, image.id]);
  const unavailable = t(
    "缩略图不可用",
    "Thumbnail unavailable",
    "縮圖無法使用",
  );
  return (
    <button
      type="button"
      ref={button}
      className="history-image-tile"
      data-testid="history-image"
      data-load={load.phase}
      aria-label={load.phase === "error" ? `${label} · ${unavailable}` : label}
      aria-haspopup="dialog"
      title={load.phase === "error" ? `${unavailable} · ${load.reason}` : label}
      onClick={(event) => open(event.currentTarget)}
    >
      {load.phase === "ready" ? (
        <img
          className="history-image-thumbnail"
          src={load.source}
          alt=""
          draggable={false}
          onError={() => setLoad({ phase: "error", reason: unavailable })}
        />
      ) : (
        <span aria-hidden="true">
          <Icon n="image" size={20} />
        </span>
      )}
    </button>
  );
}

function GalleryPage({
  project,
  thread,
  image,
  label,
  zoom,
  onReady,
}: HistoryScope & {
  image: ImageAttachmentRef;
  label: string;
  zoom: number;
  onReady: (ready: boolean) => void;
}) {
  const surface = useRef<HTMLDivElement>(null);
  const [frame, setFrame] = useState({ width: 0, height: 0 });
  const [load, setLoad] = useState<ImageLoad>({ phase: "loading" });
  useEffect(() => {
    let disposed = false;
    void window.clew.attachmentPreview(project, thread, image.id).then(
      (value) => {
        if (!disposed) setLoad({ phase: "ready", source: value.preview });
      },
      (error) => {
        if (!disposed) setLoad({ phase: "error", reason: imageError(error) });
      },
    );
    return () => {
      disposed = true;
    };
  }, [project, thread, image.id]);
  useLayoutEffect(() => {
    const el = surface.current;
    if (!el) return;
    const resize = () =>
      setFrame({ width: el.clientWidth, height: el.clientHeight });
    const observer = new ResizeObserver(resize);
    observer.observe(el);
    resize();
    return () => observer.disconnect();
  }, []);
  const measured = frame.width > 0 && frame.height > 0;
  const size = measured ? galleryDimensions(frame, image, zoom) : image;
  useLayoutEffect(() => {
    if (!surface.current) return;
    // A deliberate magnification starts on the image center; wheel/touchpad
    // afterwards just scroll this surface, never dismiss the viewer.
    const el = surface.current;
    el.scrollLeft = (el.scrollWidth - el.clientWidth) / 2;
    el.scrollTop = (el.scrollHeight - el.clientHeight) / 2;
  }, [zoom]);
  return (
    <div
      className="history-image-stage"
      data-testid="history-image-stage"
      ref={surface}
    >
      <div className="history-image-frame">
        {load.phase === "ready" && measured ? (
          <img
            data-testid="history-image-viewer-image"
            className="history-image-preview"
            src={load.source}
            alt={label}
            draggable={false}
            style={{ width: size.width, height: size.height }}
            onLoad={() => onReady(true)}
            onError={() => {
              onReady(false);
              setLoad({
                phase: "error",
                reason: imageError(Error("image_read_failed")),
              });
            }}
          />
        ) : (
          <p className="history-image-status" role="status">
            {load.phase === "error"
              ? load.reason
              : t("正在读取图片…", "Loading image…", "正在讀取圖片…")}
          </p>
        )}
      </div>
    </div>
  );
}

function HistoryImageViewer({
  project,
  thread,
  images,
  first,
  source,
  close,
  reattach,
  focusComposer,
}: HistoryScope & {
  images: readonly ImageAttachmentRef[];
  first: number;
  source: HTMLButtonElement;
  close: () => void;
  reattach?: (id: string) => Promise<boolean>;
  focusComposer?: () => void;
}) {
  const [index, select] = useState(first);
  const [zoom, setZoom] = useState(1);
  const [ready, setReady] = useState(false);
  const [attaching, setAttaching] = useState(false);
  const [attachError, setAttachError] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  const closeButton = useRef<HTMLButtonElement>(null);
  const outsidePress = useRef(false);
  const returnFocus = useRef<(() => void) | undefined>(undefined);
  const dismiss = (after?: () => void) => {
    returnFocus.current =
      after ??
      (() => {
        if (source.isConnected) source.focus({ preventScroll: true });
      });
    close();
  };
  const isBackdrop = (event: React.MouseEvent<HTMLDialogElement>) => {
    const bounds = event.currentTarget.getBoundingClientRect();
    return (
      event.target === event.currentTarget &&
      (event.clientX < bounds.left ||
        event.clientX >= bounds.right ||
        event.clientY < bounds.top ||
        event.clientY >= bounds.bottom)
    );
  };
  const label = imageLabel(index + 1, images.length);
  const image = images[index];
  useLayoutEffect(() => {
    const node = dialog.current;
    if (!node) return;
    node.showModal();
    closeButton.current?.focus({ preventScroll: true });
    return () => {
      node.close();
      returnFocus.current?.();
    };
  }, [source]);
  const move = (by: -1 | 1) => {
    const next = galleryStep(index, by, images.length);
    if (attaching || next === index) return;
    setAttachError(false);
    setReady(false);
    setZoom(1);
    select(next);
  };
  const zoomBy = (by: -1 | 1) => {
    if (ready) setZoom((old) => galleryZoom(old, by));
  };
  const attach = async () => {
    if (!reattach || !ready || attaching) return;
    setAttachError(false);
    setAttaching(true);
    const attached = await reattach(image.id).catch(() => false);
    if (!dialog.current?.open) return;
    if (attached) dismiss(focusComposer);
    else {
      setAttachError(true);
      setAttaching(false);
    }
  };
  const zoomOut = t("缩小", "Zoom out", "縮小");
  const zoomIn = t("放大", "Zoom in", "放大");
  const prev = t("上一张", "Previous image", "上一張");
  const next = t("下一张", "Next image", "下一張");
  const closeLabel = t("关闭图片", "Close image", "關閉圖片");
  return createPortal(
    <dialog
      className="history-image-viewer"
      data-testid="history-image-viewer"
      ref={dialog}
      aria-label={t("图片查看器", "Image viewer", "圖片檢視器")}
      onCancel={(event) => {
        event.preventDefault();
        dismiss();
      }}
      onPointerDown={(event) => {
        outsidePress.current = event.button === 0 && isBackdrop(event);
      }}
      onPointerCancel={() => {
        outsidePress.current = false;
      }}
      onClick={(event) => {
        if (outsidePress.current && isBackdrop(event)) dismiss();
        outsidePress.current = false;
      }}
      onKeyDown={(event) => {
        // The native dialog owns Escape/Tab and isolates app-level shortcuts.
        event.stopPropagation();
        if (
          event.altKey ||
          event.ctrlKey ||
          event.metaKey ||
          event.shiftKey ||
          event.nativeEvent.isComposing
        )
          return;
        if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
          event.preventDefault();
          move(event.key === "ArrowLeft" ? -1 : 1);
        }
      }}
    >
      <header className="history-image-viewer-toolbar">
        <span className="history-image-counter" aria-live="polite">
          {label}
        </span>
        <div className="history-image-tools">
          <button
            className="ib"
            type="button"
            title={zoomOut}
            aria-label={zoomOut}
            data-testid="history-image-zoom-out"
            aria-disabled={!ready || galleryZoom(zoom, -1) === zoom}
            onClick={() => zoomBy(-1)}
          >
            <svg
              viewBox="0 0 24 24"
              width="18"
              height="18"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.7"
              strokeLinecap="round"
              aria-hidden="true"
            >
              <path d="M6 12h12" />
            </svg>
          </button>
          <span className="history-image-scale" aria-hidden="true">
            {Math.round(zoom * 100)}%
          </span>
          <button
            className="ib"
            type="button"
            title={zoomIn}
            aria-label={zoomIn}
            data-testid="history-image-zoom-in"
            aria-disabled={!ready || galleryZoom(zoom, 1) === zoom}
            onClick={() => zoomBy(1)}
          >
            <Icon n="plus" size={18} />
          </button>
          {reattach && (
            <button
              type="button"
              className="history-image-reattach"
              data-testid="history-image-reattach"
              aria-disabled={!ready || attaching}
              title={t(
                "加入下一条草稿，不立即发送",
                "Attach to the next draft, without sending",
                "加入下一則草稿，不立即傳送",
              )}
              onClick={() => void attach()}
            >
              {attaching
                ? t("正在附加…", "Attaching…", "正在附加…")
                : t("再次附加", "Attach again", "再次附加")}
            </button>
          )}
          <button
            className="ib"
            type="button"
            title={closeLabel}
            aria-label={closeLabel}
            data-testid="history-image-close"
            onClick={() => dismiss()}
            ref={closeButton}
          >
            <Icon n="close" size={19} />
          </button>
        </div>
      </header>
      {attachError && (
        <p className="history-image-attach-error" role="status">
          {t(
            "未能附加图片。可关闭查看器检查草稿后重试。",
            "Could not attach the image. Close the viewer to check the draft before retrying.",
            "未能附加圖片。可關閉檢視器檢查草稿後重試。",
          )}
        </p>
      )}
      <div className="history-image-viewer-content">
        <GalleryPage
          key={image.id}
          project={project}
          thread={thread}
          image={image}
          label={label}
          zoom={zoom}
          onReady={setReady}
        />
        {images.length > 1 && (
          <>
            <button
              className="ib history-image-prev"
              type="button"
              title={prev}
              aria-label={prev}
              data-testid="history-image-prev"
              aria-disabled={attaching || index === 0}
              onClick={() => move(-1)}
            >
              <Icon n="back" size={19} />
            </button>
            <button
              className="ib history-image-next"
              type="button"
              title={next}
              aria-label={next}
              data-testid="history-image-next"
              aria-disabled={attaching || index === images.length - 1}
              onClick={() => move(1)}
            >
              <Icon n="forward" size={19} />
            </button>
          </>
        )}
      </div>
    </dialog>,
    // Keep the portal outside the transcript, but inside the workbench root so
    // the existing Windows caption region also yields to the native dialog.
    document.getElementById("root")!,
  );
}

export function HistoryImages({
  project,
  thread,
  images,
  reattach,
  focusComposer,
}: HistoryScope & {
  images: ImageAttachmentRef[];
  reattach?: (id: string) => Promise<boolean>;
  focusComposer?: () => void;
}) {
  const [opened, setOpened] = useState<{
    index: number;
    source: HTMLButtonElement;
  }>();
  const group = images.slice(0, 4);
  return (
    <>
      <div
        className="history-image-strip"
        data-testid="history-image-strip"
        role="group"
        aria-label={t(
          "本条消息的图片",
          "Images in this message",
          "這則訊息的圖片",
        )}
      >
        {group.map((image, index) => (
          <HistoryThumb
            key={image.id}
            project={project}
            thread={thread}
            image={image}
            label={imageLabel(index + 1, group.length)}
            open={(source) => setOpened({ index, source })}
          />
        ))}
      </div>
      {opened && (
        <HistoryImageViewer
          project={project}
          thread={thread}
          images={group}
          first={opened.index}
          source={opened.source}
          close={() => setOpened(undefined)}
          reattach={reattach}
          focusComposer={focusComposer}
        />
      )}
    </>
  );
}
