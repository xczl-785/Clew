import { useEffect, useRef, useState } from "react";
import type {
  EditInputAnchor,
  EditInputCommit,
  EditInputDraft,
  EditInputReceipt,
  ImageAttachmentRef,
} from "../shared";
import { imageError, ImageDraftStrip } from "./ImageAttachments";
import { useImageDraftOwner, type ImageDraftSource } from "./image-draft-owner";
import { MAX_DRAFT_IMAGES } from "./image-drafts";
import { translate as t } from "./i18n";
import { Icon } from "./parts";
import { errText } from "./review";
import { IconButton, Textarea } from "./ui";

type Scope = { projectId: string; threadId: string };
const api = window.clew;

export function editInputFailure(error: unknown) {
  const code = errText(error);
  if (/edit_.*(stale|anchor|target)|edit_not_latest/.test(code))
    return t(
      "这已不是最后一条已发送消息。请重新打开要编辑的消息。",
      "This is no longer the last sent message. Reopen the message you want to edit.",
      "這已不是最後一條已傳送訊息。請重新開啟要編輯的訊息。",
    );
  if (
    /user_images_unsupported|model_images_unsupported|image_capability/.test(
      code,
    )
  )
    return t(
      "当前模型不支持图片。未重发，图片仍在编辑草稿中。",
      "The current model does not support images. Nothing was resent; the images remain in the edit.",
      "目前模型不支援圖片。未重新傳送，圖片仍在編輯草稿中。",
    );
  if (/edit_attachment_unavailable/.test(code))
    return t(
      "有原图片已不可读取，未重新发送。请移除该图或选入替代图片。",
      "An original attachment is unavailable. Nothing was resent. Remove it or add a replacement.",
      "有原圖片已無法讀取，未重新傳送。請移除該圖或選入替代圖片。",
    );
  if (/image|attachment/.test(code)) return imageError(error);
  if (/edit_.*skill/.test(code))
    return t(
      "此消息的技能引用无法安全重发。原消息未改变。",
      "The skill references cannot be safely resent. The original message is unchanged.",
      "此訊息的技能引用無法安全重傳。原訊息未改變。",
    );
  return t(
    `暂时无法继续编辑（${code}）。`,
    `Cannot continue editing (${code}).`,
    `暫時無法繼續編輯（${code}）。`,
  );
}

export const editUnknownMessage = () =>
  t(
    "尚不能确认修改是否提交。可以核对历史，不会自动重发。",
    "The edit is unconfirmed. You can check history; nothing will resend automatically.",
    "尚不能確認修改是否提交。可以核對歷史，不會自動重傳。",
  );

export const editNotCommittedMessage = () =>
  t(
    "未提交修改。原消息保留，可检查内容后手动重试。",
    "The edit was not committed. The original remains; review the draft before retrying.",
    "未提交修改。原訊息保留，可檢查內容後手動重試。",
  );

function IconAction({
  name,
  label,
  action,
  disabled,
}: {
  name: "check" | "close" | "image" | "refresh";
  label: string;
  action: () => void;
  disabled?: boolean;
}) {
  return (
    <IconButton
      className="copy-text message-icon size-[26px] shrink-0 justify-center disabled:opacity-[0.46]"
      type="button"
      onClick={action}
      aria-label={label}
      title={label}
      disabled={disabled}
    >
      <Icon n={name} size={15} />
    </IconButton>
  );
}

function RetainedImage({
  scope,
  image,
  position,
  remove,
  disabled,
}: {
  scope: Scope;
  image: ImageAttachmentRef;
  position: number;
  remove: () => void;
  disabled: boolean;
}) {
  const [preview, setPreview] = useState<string>();
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let current = true;
    void api
      .attachmentThumbnail(scope.projectId, scope.threadId, image.id)
      .then(
        (value) => {
          if (current) setPreview(value.preview);
        },
        () => {
          if (current) setFailed(true);
        },
      );
    return () => {
      current = false;
    };
  }, [scope.projectId, scope.threadId, image.id]);
  const alt = t(
    `原图片 ${position}`,
    `Original image ${position}`,
    `原圖片 ${position}`,
  );
  return (
    <div className="sent-edit-original flex max-w-[110px] flex-wrap content-start gap-1 [&>img]:size-[52px] [&>img]:object-contain [&>img]:rounded-control [&>img]:border [&>img]:border-subtle [&>[role=img]]:grid [&>[role=img]]:size-[52px] [&>[role=img]]:place-content-center [&>[role=img]]:rounded-control [&>[role=img]]:border [&>[role=img]]:border-subtle">
      {preview ? (
        <img src={preview} alt={alt} />
      ) : (
        <span role="img" aria-label={alt}>
          <Icon n="image" size={20} />
        </span>
      )}
      <IconAction
        name="close"
        action={remove}
        disabled={disabled}
        label={t(
          `移除原图片 ${position}`,
          `Remove original image ${position}`,
          `移除原圖片 ${position}`,
        )}
      />
      {failed && (
        <span
          className="sent-edit-status mt-1 mb-0 text-xs text-muted wrap-anywhere"
          role="status"
        >
          {t(
            "原图预览不可用",
            "Original preview unavailable",
            "原圖預覽不可用",
          )}
        </span>
      )}
    </div>
  );
}

export function EditSentMessage({
  scope,
  anchor,
  draftId,
  running,
  currentTarget,
  waiting,
  readDraft,
  submit,
  check,
  close,
}: {
  scope: Scope;
  anchor: EditInputAnchor;
  draftId: string;
  running: boolean;
  currentTarget: boolean;
  waiting: boolean;
  readDraft: () => Promise<EditInputDraft>;
  submit: (
    request: EditInputCommit,
    draftId: string,
  ) => Promise<EditInputReceipt>;
  check: (request: EditInputCommit) => Promise<EditInputReceipt>;
  close: () => void;
}) {
  const images = useImageDraftOwner(api, imageError);
  const rows = images.rows(draftId);
  const textarea = useRef<HTMLTextAreaElement>(null);
  const composing = useRef(false);
  const mounted = useRef(true);
  const inFlight = useRef(false);
  const [source, setSource] = useState<EditInputDraft>();
  const [text, change] = useState("");
  const [retainedIndexes, retain] = useState<number[]>([]);
  const [sending, setSending] = useState(false);
  const [uncertain, setUncertain] = useState<EditInputCommit>();
  const [error, setError] = useState("");
  const [load, reload] = useState(0);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      // Confirm owns the prepared bytes until the host has had a chance to
      // claim them. A view switch must not invalidate an already-clicked edit.
      if (!inFlight.current) images.discard(draftId);
    };
  }, [draftId, images]);

  useEffect(() => {
    let current = true;
    setError("");
    void readDraft().then(
      (result) => {
        if (!current) return;
        change(result.text);
        retain(result.attachments.map((_, index) => index));
        setSource(result);
      },
      (cause) => {
        if (current) setError(editInputFailure(cause));
      },
    );
    return () => {
      current = false;
    };
  }, [load]);

  useEffect(() => {
    textarea.current?.focus({ preventScroll: true });
  }, [source]);

  const blocked = sending || !!uncertain;
  const hasImages = retainedIndexes.length + rows.length;
  const add = (input: ImageDraftSource) => {
    if (!source || blocked || hasImages >= MAX_DRAFT_IMAGES) return;
    if (Array.isArray(input) && hasImages + input.length > MAX_DRAFT_IMAGES) {
      setError(imageError(Error("image_count")));
      return;
    }
    setError("");
    void images.prepare(
      draftId,
      { ...scope, editId: draftId },
      input,
      (message) => {
        if (mounted.current) setError(message);
      },
      MAX_DRAFT_IMAGES - retainedIndexes.length,
    );
  };
  const unavailable = source?.unavailableIndexes.some((index) =>
    retainedIndexes.includes(index),
  );
  const confirmable =
    source &&
    !unavailable &&
    currentTarget &&
    !waiting &&
    !blocked &&
    (!!text.trim() || hasImages > 0) &&
    rows.every((row) => row.status === "ready");
  const dispatch = async (reconcile?: EditInputCommit) => {
    if (inFlight.current || (!reconcile && !confirmable)) return;
    const request = reconcile ?? {
      anchor,
      operationId: crypto.randomUUID(),
      inputId: crypto.randomUUID(),
      text,
      retainedIndexes,
      imageKeys: rows.flatMap((row) => (row.image ? [row.image.key] : [])),
    };
    inFlight.current = true;
    setSending(true);
    setError("");
    try {
      const result = reconcile
        ? await check(request)
        : await submit(request, draftId);
      if (!mounted.current) return;
      if (result.status === "committed") close();
      else if (result.status === "unknown") {
        setUncertain(request);
        setError(editUnknownMessage());
      } else {
        setUncertain(undefined);
        setError(
          result.code
            ? editInputFailure(result.code)
            : editNotCommittedMessage(),
        );
      }
    } catch (e) {
      if (mounted.current) setError(editInputFailure(e));
    } finally {
      inFlight.current = false;
      if (mounted.current) setSending(false);
      else images.discard(draftId);
    }
  };

  return (
    <form
      className="message user sent-edit relative ms-auto mt-2 mb-7 min-w-0 rounded-[18px] bg-message box-border w-[min(100%,38rem)] max-w-full px-2.5 py-2 [&_.image-draft-strip]:p-0 [&_.image-draft-strip]:mb-2"
      data-testid="sent-message-edit"
      aria-busy={sending || undefined}
      onSubmit={(e) => {
        e.preventDefault();
      }}
      onKeyDown={(e) => {
        if (
          e.key === "Escape" &&
          !blocked &&
          !composing.current &&
          !e.nativeEvent.isComposing
        ) {
          e.preventDefault();
          e.stopPropagation();
          close();
        }
      }}
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes("Files")) e.preventDefault();
      }}
      onDrop={(e) => {
        if (!e.dataTransfer.types.includes("Files")) return;
        e.preventDefault();
        e.stopPropagation();
        if (!blocked) add(Array.from(e.dataTransfer.files));
      }}
    >
      {source && (
        <>
          {!!retainedIndexes.length && (
            <div className="sent-edit-originals mb-2 flex flex-wrap gap-2">
              {retainedIndexes.map((index) => (
                <RetainedImage
                  key={index}
                  scope={scope}
                  image={source.attachments[index]}
                  position={index + 1}
                  disabled={blocked}
                  remove={() =>
                    retain((current) => current.filter((i) => i !== index))
                  }
                />
              ))}
            </div>
          )}
          {unavailable && (
            <p
              role="status"
              className="sent-edit-status mt-1 mb-0 text-xs text-muted wrap-anywhere"
            >
              {editInputFailure("edit_attachment_unavailable")}
            </p>
          )}
          <ImageDraftStrip
            rows={rows}
            remove={(id) => images.remove(draftId, id)}
            disabled={blocked}
            testId="sent-edit-images"
          />
          <Textarea
            className="block w-full min-w-0 resize-y rounded-control border-subtle bg-surface px-[7px] py-1.5 text-[length:inherit] text-primary"
            data-testid="sent-message-edit-input"
            aria-label={t(
              "编辑已发送消息",
              "Edit sent message",
              "編輯已傳送訊息",
            )}
            ref={textarea}
            rows={Math.min(9, Math.max(2, text.split("\n").length))}
            value={text}
            readOnly={blocked}
            onChange={(e) => change(e.currentTarget.value)}
            onCompositionStart={() => {
              composing.current = true;
            }}
            onCompositionEnd={() => {
              composing.current = false;
            }}
            onBlur={() => {
              composing.current = false;
            }}
            onPaste={(e) => {
              const files = Array.from(e.clipboardData.items).flatMap(
                (item) => {
                  const file =
                    item.kind === "file" && item.type.startsWith("image/")
                      ? item.getAsFile()
                      : null;
                  return file ? [file] : [];
                },
              );
              if (!files.length) return;
              if (!e.clipboardData.getData("text/plain")) e.preventDefault();
              if (!blocked) add(files);
            }}
          />
        </>
      )}
      <div className="sent-edit-footer flex flex-wrap items-center justify-between gap-x-2.5 gap-y-1">
        <p
          role="status"
          className="sent-edit-status mt-1 mb-0 text-xs text-muted wrap-anywhere"
        >
          {sending
            ? running
              ? t(
                  "等待当前任务停止并确认提交…",
                  "Waiting for this task to stop and confirm the edit…",
                  "等待目前任務停止並確認提交…",
                )
              : t(
                  "等待确认提交…",
                  "Waiting for the edit to be confirmed…",
                  "等待確認提交…",
                )
            : !currentTarget && !uncertain
              ? t(
                  "已有更新的已发送消息。",
                  "A newer message has been sent.",
                  "已有更新的已傳送訊息。",
                )
              : !source && !error
                ? t(
                    "正在读取原消息…",
                    "Reading original message…",
                    "正在讀取原訊息…",
                  )
                : running && source && !uncertain
                  ? t(
                      "确认会停止当前任务并重新发送，不会回滚项目文件。",
                      "Confirming stops the current task and resends the message. Project files are not rolled back.",
                      "確認會停止目前任務並重新傳送，不會回復專案檔案。",
                    )
                  : ""}
        </p>
        <div className="sent-edit-actions ms-auto mt-1 flex gap-[3px]">
          {source && !uncertain && (
            <IconAction
              name="image"
              label={t("添加图片", "Add images", "新增圖片")}
              action={() => add("picker")}
              disabled={blocked || hasImages >= MAX_DRAFT_IMAGES}
            />
          )}
          <IconAction
            name="close"
            label={t("取消编辑", "Cancel edit", "取消編輯")}
            action={close}
            disabled={blocked}
          />
          {(!source && error) || uncertain ? (
            <IconAction
              name="refresh"
              label={
                uncertain
                  ? t("核对修改结果", "Check edit result", "核對修改結果")
                  : t(
                      "重新读取原消息",
                      "Retry reading original",
                      "重新讀取原訊息",
                    )
              }
              disabled={sending}
              action={() =>
                uncertain ? void dispatch(uncertain) : reload((n) => n + 1)
              }
            />
          ) : (
            <IconAction
              name="check"
              label={
                running
                  ? t("停止并重新发送", "Stop and resend", "停止並重新傳送")
                  : t("修改并重新发送", "Edit and resend", "修改並重新傳送")
              }
              disabled={!confirmable}
              action={() => void dispatch()}
            />
          )}
        </div>
      </div>
      {error && (
        <p
          role="alert"
          className="sent-edit-status mt-1 mb-0 text-xs text-muted wrap-anywhere"
        >
          {error}
        </p>
      )}
    </form>
  );
}
