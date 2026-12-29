import { ChevronRight, Reply, Terminal, Layers } from "lucide-react";
import {
  Button,
  IconButton,
  Disclosure,
  DisclosureTrigger,
  DisclosureContent,
  cn,
} from "./ui";
import type { PeerLink } from "./peer-transcript";
import { windowsPathSpelling } from "../path-spelling";
import { tr, useI18n } from "./i18n";
import { useExecutionText } from "./execution-copy";
import React, { memo, useId, useLayoutEffect, useRef, useState } from "react";
import type { Item, Approval } from "./session";
import { Rich, CopyText } from "./rich";
import {
  approvalContext,
  approvalHostScope,
  scopePathDisplay,
} from "./approval";
export { Rich };
import { detail } from "./session";
import { toolPresentation } from "./activity";
import { decodeBrowserAnnotations } from "./browser-annotation-delivery";
import { SentBrowserAnnotations } from "./SentBrowserAnnotations";
import type { TurnReview } from "./TurnReview";
import "./dialogs-polish.css";
import {
  ActivityDetails,
  elapsedLabel,
  toolStatusLabel,
} from "./ActivityDetails";

export type IconName =
  | "side"
  | "right-side"
  | "expand"
  | "collapse"
  | "compose"
  | "pencil"
  | "folder"
  | "folder-open"
  | "file-tree"
  | "search"
  | "settings"
  | "plus"
  | "down"
  | "right"
  | "diff"
  | "send"
  | "stop"
  | "refresh"
  | "back"
  | "branch"
  | "file"
  | "image"
  | "trash"
  | "comment"
  | "close"
  | "terminal"
  | "globe"
  | "forward"
  | "check"
  | "lock"
  | "permission-ask"
  | "permission-auto"
  | "permission-full"
  | "more"
  | "arrow"
  | "layers"
  | "sun"
  | "moon"
  | "screen"
  | "release"
  | "reply";
const icons: Record<IconName, React.ReactNode> = {
  trash: <path d="M4 7h16M9 7V4h6v3M6 7l1 14h10l1-14M10 11v6m4-6v6" />,
  comment: (
    <>
      <path d="M5 4h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2h-7l-5 4v-4H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Z" />
      <path d="M7 9h10M7 13h6" />
    </>
  ),
  image: (
    <>
      <rect x="3" y="3" width="18" height="18" rx="3" />
      <circle cx="8" cy="8" r="1.5" />
      <path d="m3 16 5-5 4 4 3-3 6 6" />
    </>
  ),
  "file-tree": (
    <>
      <path d="M5 4v13a1 1 0 0 0 1 1h4M5 8h5M5 13h5" />
      <path d="M14 8h6m-6 5h4m-4 5h6" />
    </>
  ),
  "right-side": (
    <>
      <rect x="3" y="4" width="18" height="16" rx="3" />
      <path d="M15 4v16" />
    </>
  ),
  expand: <path d="M8 4H4v4m12-4h4v4M4 16v4h4m12-4v4h-4" />,
  collapse: <path d="M4 8h4V4m12 4h-4V4M4 16h4v4m12-4h-4v4" />,
  side: (
    <>
      <rect x="3" y="4" width="18" height="16" rx="3" />
      <path d="M9 4v16" />
    </>
  ),
  pencil: <path d="m4 15-1 6 6-1L21 8l-5-5L4 15Zm9-9 5 5" />,
  compose: (
    <>
      <path d="M12 4H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-6" />
      <path d="m10 14 1-4 8-8 3 3-8 8z" />
    </>
  ),
  folder: (
    <path d="M3 7V5a1 1 0 0 1 1-1h6l2 3h8a1 1 0 0 1 1 1v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z" />
  ),
  "folder-open": (
    <path d="M3 18V5a1 1 0 0 1 1-1h6l2 3h7a1 1 0 0 1 1 1v3M3 18l2.3-6.3a1 1 0 0 1 .9-.7h14.4a1 1 0 0 1 1 1.4l-2.2 6a2 2 0 0 1-1.9 1.6H5a2 2 0 0 1-2-2Z" />
  ),
  search: (
    <>
      <circle cx="10.5" cy="10.5" r="6.5" />
      <path d="m16 16 5 5" />
    </>
  ),
  settings: (
    <>
      <path d="m9 4 1-2h4l1 2 2 1 2-.2 2 3-1 2v3l1 2-2 3-2-.2-2 1-1 2h-4l-1-2-2-1-2 .2-2-3 1-2v-3l-1-2 2-3 2 .2z" />
      <circle cx="12" cy="11.5" r="3" />
    </>
  ),
  plus: <path d="M12 5v14M5 12h14" />,
  down: <path d="m7 10 5 5 5-5" />,
  right: <path d="m10 6 6 6-6 6" />,
  diff: (
    <>
      <rect x="3" y="4" width="18" height="16" rx="3" />
      <path d="M14 4v16M6 10h5M8.5 7.5v5M16 11h3" />
    </>
  ),
  send: <path d="M12 19V5m-6 6 6-6 6 6" />,
  stop: <rect x="6" y="6" width="12" height="12" rx="2" />,
  refresh: (
    <>
      <path d="M20 9a8 8 0 1 0 .2 6M20 4v5h-5" />
    </>
  ),
  back: <path d="m13 5-7 7 7 7M7 12h13" />,
  forward: <path d="m11 5 7 7-7 7M17 12H4" />,
  globe: (
    <>
      <circle cx="12" cy="12" r="9" />
      <ellipse cx="12" cy="12" rx="4" ry="9" />
      <path d="M3 12h18" />
    </>
  ),
  branch: (
    <>
      <circle cx="6" cy="5" r="2" />
      <circle cx="17" cy="7" r="2" />
      <circle cx="6" cy="19" r="2" />
      <path d="M6 7v10m0-3c7 0 11-1 11-5" />
    </>
  ),
  file: (
    <>
      <path d="M5 3h9l5 5v13H5zM14 3v6h5" />
    </>
  ),
  close: <path d="m6 6 12 12M18 6 6 18" />,
  terminal: (
    <>
      <path d="m5 6 6 6-6 6m8 0h6" />
    </>
  ),
  check: <path d="m4 12 5 5 11-11" />,
  lock: (
    <>
      <rect x="5" y="10" width="14" height="11" rx="2" />
      <path d="M8 10V7a4 4 0 0 1 8 0v3" />
    </>
  ),
  "permission-ask": (
    <path d="M12 22s7-3.3 7-9V5l-7-3-7 3v8c0 5.7 7 9 7 9Zm-2-12a2 2 0 1 1 3 1.7c-.7.4-1 1-1 1.8m0 3h.01" />
  ),
  "permission-auto": (
    <path d="M12 22s7-3.3 7-9V5l-7-3-7 3v8c0 5.7 7 9 7 9Zm-3-10 2 2 4-4" />
  ),
  "permission-full": (
    <path d="M12 22s7-3.3 7-9V5l-7-3-7 3v8c0 5.7 7 9 7 9Zm0-15v6m0 3h.01" />
  ),
  more: (
    <>
      <circle cx="5" cy="12" r="1" />
      <circle cx="12" cy="12" r="1" />
      <circle cx="19" cy="12" r="1" />
    </>
  ),
  arrow: <path d="m7 17 10-10M7 7h10v10" />,
  layers: (
    <>
      <path d="m3 8 9-5 9 5-9 5Zm0 5 9 5 9-5" />
    </>
  ),
  sun: (
    <>
      <circle cx="12" cy="12" r="4" />
      <path d="M12 2v2m0 16v2M2 12h2m16 0h2M5 5l2 2m10 10 2 2M5 19l2-2M17 7l2-2" />
    </>
  ),
  moon: <path d="M20 14A8 8 0 0 1 10 4a8.5 8.5 0 1 0 10 10Z" />,
  screen: (
    <>
      <rect x="3" y="4" width="18" height="13" rx="2" />
      <path d="M12 17v3m-5 1h10" />
    </>
  ),
  release: (
    <>
      <path d="M10 4H5v16h5m6-13 5 5-5 5M9 12h12" />
    </>
  ),
  reply: <path d="m8 5-5 6 5 5m-5-5h10c5 0 7 3 7 7" />,
};
export function Icon({
  n,
  size = 17,
  className,
}: {
  n: IconName;
  size?: number;
  className?: string;
}) {
  return (
    <svg
      className={className}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.65"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {icons[n]}
    </svg>
  );
}
export function Mark({ large = false }: { large?: boolean }) {
  return (
    <span aria-hidden="true" className={"mark" + (large ? " mark-large" : "")}>
      <svg viewBox="0 0 28 28" fill="none">
        <path
          d="m11.5 7-7 7 7 7m5-14 7 7-7 7m-.4-13-4.3 12"
          stroke="currentColor"
          strokeWidth="2.1"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
    </span>
  );
}
export function IB({
  n,
  label,
  onClick,
  active,
  test,
  disabled = false,
}: {
  n: IconName;
  label: string;
  onClick: () => void;
  active?: boolean;
  test?: string;
  disabled?: boolean;
}) {
  return (
    <IconButton
      className={cn(
        "ib h-8 w-8 rounded-control text-workbench-icon hover:text-workbench-text hover:bg-workbench-hover aria-pressed:bg-workbench-selected aria-pressed:text-workbench-text focus-visible:ring-offset-1 [&>svg]:size-4",
        active && "active",
      )}
      aria-label={label}
      aria-pressed={active}
      title={label}
      onClick={onClick}
      data-testid={test}
      disabled={disabled}
    >
      <Icon n={n} />
    </IconButton>
  );
}
export function Dialog({
  label,
  close,
  children,
  size,
  description,
  onEscape,
}: {
  label: string;
  close: () => void;
  children: React.ReactNode;
  size?: "compact" | "regular" | "wide";
  description?: string;
  onEscape?: () => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const outsidePress = useRef(false);
  const headingId = useId();
  const descriptionId = useId();
  useLayoutEffect(() => {
    const d = ref.current;
    if (!d || d.open) return;
    const previous = document.activeElement;
    d.showModal();
    const first = d.querySelector<HTMLElement>(
      "[data-dialog-focus], .search-box input:not(:disabled), .name-form input:not(:disabled)",
    );
    (first ?? title.current)?.focus({ preventScroll: true });
    return () => {
      d.close();
      if (
        document.activeElement === document.body &&
        previous instanceof HTMLElement &&
        previous.isConnected &&
        !d.contains(previous)
      )
        previous.focus({ preventScroll: true });
    };
  }, []);
  const isBackdrop = (e: React.MouseEvent<HTMLDialogElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    return (
      e.target === e.currentTarget &&
      (e.clientX < r.left ||
        e.clientX > r.right ||
        e.clientY < r.top ||
        e.clientY > r.bottom)
    );
  };
  return (
    <dialog
      className="desktop-dialog"
      data-dialog-size={size}
      ref={ref}
      aria-labelledby={headingId}
      aria-describedby={description ? descriptionId : undefined}
      onCancel={(e) => {
        e.preventDefault();
        (onEscape ?? close)();
      }}
      onPointerDown={(e) => {
        outsidePress.current = e.button === 0 && isBackdrop(e);
      }}
      onClick={(e) => {
        if (outsidePress.current && isBackdrop(e)) close();
        outsidePress.current = false;
      }}
    >
      <header className="dialog-title">
        <div className="desktop-dialog-heading">
          <h2 id={headingId} ref={title} tabIndex={-1}>
            {label}
          </h2>
          {description && <p id={descriptionId}>{description}</p>}
        </div>
        <IB n="close" label={tr("关闭")} onClick={close} />
      </header>
      <div className="desktop-dialog-body">{children}</div>
    </dialog>
  );
}
function SubagentFeedback({
  item,
  transcript,
}: {
  item: Item;
  transcript: boolean;
}) {
  const t = useI18n();
  const [open, setOpen] = useState(false);
  const status =
    item.feedback === "completed"
      ? t("已完成", "Completed", "已完成")
      : item.feedback === "failed"
        ? t("失败", "Failed", "失敗")
        : item.feedback === "cancelled"
          ? t("已停止", "Stopped", "已停止")
          : undefined;
  const markdown = item.feedback === "completed" || item.feedback === "message";
  return (
    <Disclosure
      className="activity subagent-feedback my-[7px] text-xs text-muted"
      data-testid="subagent-feedback"
      data-feedback={item.feedback || undefined}
      open={open}
      onOpenChange={setOpen}
    >
      <DisclosureTrigger
        asChild
        className="flex w-fit items-center gap-[7px] border-0 bg-transparent p-0 text-xs font-normal text-muted hover:bg-transparent [&>small]:whitespace-nowrap [&>small]:text-[11px] [[data-feedback=failed]_&>small]:text-danger"
      >
        <button type="button">
          <Reply size={14} aria-hidden="true" />
          <span>
            {transcript
              ? t("子代理消息", "Subagent message", "子代理訊息")
              : t("协作消息", "Collaboration message", "協作訊息")}
          </span>
          {status && <small>{status}</small>}
          <ChevronRight
            size={12}
            aria-hidden="true"
            className="shrink-0 group-data-[state=open]:rotate-90"
          />
        </button>
      </DisclosureTrigger>
      {open && (
        <DisclosureContent className="subagent-feedback-body ms-3 min-w-0 border-s border-solid border-subtle py-1 pb-2 ps-2.5 pe-0 text-primary [overflow-wrap:anywhere] [&>pre]:m-0 [&>pre]:whitespace-pre-wrap [&>pre]:[overflow-wrap:anywhere]">
          {markdown ? <Rich text={item.text} /> : <pre>{item.text}</pre>}
        </DisclosureContent>
      )}
    </Disclosure>
  );
}
export const Message = memo(function Message({
  item,
  transcript = false,
  hideElapsed = false,
  onTurnReview,
  onPeerThreadOpen,
  peerSourceTitle,
  actions,
}: {
  item: Item;
  transcript?: boolean;
  hideElapsed?: boolean;
  onTurnReview?: (value: TurnReview) => void;
  onPeerThreadOpen?: (thread: string, workspace: string) => void;
  peerSourceTitle?: string;
  actions?: React.ReactNode;
}) {
  const t = useI18n();
  const annotations =
    item.kind === "user" ? decodeBrowserAnnotations(item.text) : null;
  if (item.kind === "peer_thread")
    return (
      <PeerThreadMessage
        item={item}
        open={onPeerThreadOpen}
        sourceTitle={peerSourceTitle}
      />
    );
  if (item.kind === "subagent_feedback")
    return <SubagentFeedback item={item} transcript={transcript} />;
  const presentation = toolPresentation(item, t);
  if (transcript && item.kind === "process")
    return (
      <article className="message process my-3 min-w-0 border-0 p-0 text-muted [@media(max-width:750px)_and_(max-height:550px)]:[.review-on_&]:my-2">
        <Rich text={item.text} />
      </article>
    );
  return item.kind === "tool" || item.kind === "process" ? (
    <Disclosure
      className={cn(
        "activity message-activity my-[7px] min-w-0 text-xs text-muted [.transcript_&]:my-1",
        item.error && "error",
      )}
      data-tool-state={item.activity?.state}
    >
      <DisclosureTrigger
        asChild
        className="flex w-fit max-w-full items-center justify-start gap-[7px] border-0 bg-transparent p-0 text-xs font-normal text-muted [.transcript_&]:ms-[-5px] [.transcript_&]:min-h-7 [.transcript_&]:w-full [.transcript_&]:gap-1.5 [.transcript_&]:rounded-[6px] [.transcript_&]:px-[5px] [.transcript_&]:py-[3px] [.transcript_&]:leading-[18px] hover:bg-hover"
      >
        <button type="button">
          {item.kind === "tool" ? (
            <Terminal size={15} aria-hidden="true" className="shrink-0" />
          ) : (
            <Layers size={15} aria-hidden="true" className="shrink-0" />
          )}
          <span className="message-activity-title [.transcript_&]:flex [.transcript_&]:min-w-0 [.transcript_&]:items-baseline [.transcript_&]:gap-[7px] [.transcript_&]:overflow-hidden [.transcript_&]:whitespace-nowrap [.transcript_&>span:first-child]:shrink-0 max-[740px]:flex-wrap max-[740px]:gap-x-1.5 max-[740px]:gap-y-0.5">
            {item.kind === "tool" && transcript ? (
              <>
                <span>{presentation.label}</span>
                {presentation.technical && (
                  <span className="message-tool-name shrink-0 text-[10px] opacity-75">
                    {presentation.technical}
                  </span>
                )}
              </>
            ) : item.kind === "tool" ? (
              item.text
            ) : (
              tr("工作过程")
            )}
          </span>
          {item.activity ? (
            <small
              className={cn(
                "ms-auto shrink-0 whitespace-nowrap text-[11px]",
                item.error ||
                  ["failure", "rejected", "aborted"].includes(
                    item.activity.state,
                  )
                  ? "text-danger"
                  : item.activity.state === "awaiting_approval"
                    ? "text-warn"
                    : "text-muted",
              )}
            >
              {toolStatusLabel(item.activity, t)}
            </small>
          ) : (
            item.error && (
              <small className="ms-auto shrink-0 text-[11px] text-danger">
                {tr("失败")}
              </small>
            )
          )}
          <ChevronRight
            size={12}
            aria-hidden="true"
            className="shrink-0 group-data-[state=open]:rotate-90"
          />
        </button>
      </DisclosureTrigger>
      <DisclosureContent
        forceMount
        className="message-activity-body border-s border-solid border-subtle px-3 py-2 text-primary data-[state=closed]:hidden [.transcript_&]:ms-[7px] [.transcript_&]:ps-3 [.transcript_&]:pe-0 [.transcript_&]:pt-1 [.transcript_&]:pb-2"
      >
        {item.kind === "tool" ? (
          <ActivityDetails item={item} onTurnReview={onTurnReview} />
        ) : (
          <Rich text={item.text} />
        )}
      </DisclosureContent>
    </Disclosure>
  ) : item.kind === "status" ? (
    item.statusFact === "context-compacted" ? (
      <p className="fact" data-testid="context-compacted">
        {t("上下文已压缩", "Context compacted", "上下文已壓縮")}
      </p>
    ) : (
      <p className="fact">{item.text}</p>
    )
  ) : (
    <>
      {transcript && !hideElapsed && item.elapsedMs !== undefined && (
        <p className="turn-duration mt-[18px] mb-3 flex items-center gap-3 text-xs text-muted after:h-px after:flex-1 after:bg-workbench-rule">
          {elapsedLabel(item.elapsedMs, t)}
        </p>
      )}
      <article
        aria-label={item.kind === "user" ? "你" : "Clew"}
        className={cn(
          "message group/message my-4 min-w-0 [.transcript_&]:my-5 [@media(max-width:750px)_and_(max-height:550px)]:[.review-on_&]:my-2",
          item.kind,
          item.kind === "user" &&
            "relative ms-auto w-fit max-w-[88%] rounded-[14px] bg-message px-3.5 py-[9px] [.transcript_&]:mt-2 [.transcript_&]:mb-7 [.transcript_&]:bg-workbench-hover [.transcript_&]:max-w-[78%] [.transcript_&]:rounded-[18px] [.transcript_&]:px-4 [.transcript_&]:py-2.5 max-[740px]:[.transcript_&]:max-w-[90%] [@media(max-width:750px)_and_(max-height:550px)]:[.review-on_&]:mb-[22px]",
          item.kind === "assistant" && "text-primary",
          annotations &&
            "browser-annotation-message [.transcript_&]:bg-transparent [.transcript_&]:p-0",
        )}
        data-pending-steer={item.pendingSteer ? "true" : undefined}
      >
        {annotations ? (
          <SentBrowserAnnotations value={annotations} />
        ) : (
          !!item.text && <Rich text={item.text} />
        )}
        {!transcript && item.elapsedMs !== undefined && (
          <p className="message-elapsed mt-2 text-xs leading-[1.6] text-muted">
            {elapsedLabel(item.elapsedMs, t)}
          </p>
        )}
        {!item.pendingSteer && (
          <div className="message-actions flex opacity-0 transition-opacity duration-[120ms] group-hover/message:opacity-100 group-focus-within/message:opacity-100 focus-within:opacity-100 [@media(hover:none)]:opacity-100 motion-reduce:transition-none [.user_&]:justify-end [.transcript_.user_&]:absolute [.transcript_.user_&]:end-0 [.transcript_.user_&]:top-full [.transcript_.user_&]:h-6 [.transcript_.user_&]:gap-0 [.transcript_.user_&_.copy-text]:min-h-6 [.transcript_.user_&_.copy-text]:min-w-6 [.transcript_.user_&_.copy-text]:justify-center [.transcript_.assistant_&]:mt-1">
            {!!item.text && (
              <CopyText text={item.text} label={tr("复制消息")} compact />
            )}
            {actions}
          </div>
        )}
      </article>
      {item.pendingSteer && (
        <p
          className="steer-pending-status mt-[-10px] mb-3 text-end text-xs text-muted"
          role="status"
        >
          {t("等待加入本轮", "Waiting to join this turn", "等待加入本輪")}
        </p>
      )}
    </>
  );
});
function HostScope({ value }: { value: unknown }) {
  const tx = useExecutionText();
  const t = useI18n();
  const { readwrite, network, unrestricted } = approvalHostScope(value);
  return (
    <section className="approval-scope" data-testid="approval-host-scope">
      <h4>{tx("宿主权限范围")}</h4>
      {network || unrestricted || readwrite.length > 0 ? (
        <>
          <p>{tx("以下是本次申请的权限。此申请尚未批准。")}</p>
          {(network || unrestricted) && (
            <ul>
              {unrestricted && <li>{tx("请求不受限执行")}</li>}
              {network && <li>{tx("请求网络访问")}</li>}
            </ul>
          )}
          {readwrite.length > 0 && (
            <>
              <div className="approval-scope-label">
                {tx("可读写路径")}（{readwrite.length}）
              </div>
              <pre aria-label={tx("可读写路径")}>
                {readwrite
                  .map((path) =>
                    scopePathDisplay(
                      path,
                      t(
                        "〔控制字符已转义〕 ",
                        "[Control characters escaped] ",
                        "〔控制字元已跳脫〕 ",
                      ),
                    ),
                  )
                  .join("\n")}
              </pre>
            </>
          )}
        </>
      ) : (
        <p>{tx("宿主未列出本次申请的额外资源范围，不代表操作已获授权。")}</p>
      )}
    </section>
  );
}
export function ApprovalCard({
  title,
  label,
  role = "group",
  busy,
  children,
  actions,
}: {
  title: string;
  label?: string;
  role?: "group" | "region";
  busy: boolean;
  children: React.ReactNode;
  actions: React.ReactNode;
}) {
  const tx = useExecutionText();
  return (
    <section
      className="approval approval-card"
      role={role}
      aria-label={label ?? tx("待审批的操作")}
      aria-busy={busy}
    >
      <div className="approval-content">
        <div className="approval-heading">
          <h3>
            <span className="approval-mark">
              <Icon n="lock" size={16} />
            </span>
            <bdi dir="auto">{title}</bdi>
          </h3>
          <span className="approval-waiting">{tx("待审批")}</span>
        </div>
        {children}
      </div>
      <div className="approval-actions">{actions}</div>
    </section>
  );
}

export function Ask({
  a,
  answer,
  disabled,
}: {
  a: Approval;
  answer: (d: "once" | "deny" | "abort") => void;
  disabled: boolean;
}) {
  const tx = useExecutionText();
  const t = useI18n();
  const context = approvalContext(a, t);
  return (
    <ApprovalCard
      title={context.target || tx("允许这次操作？")}
      busy={disabled}
      actions={
        <>
          <button
            type="button"
            disabled={disabled}
            data-testid="approve-once"
            onClick={() => answer("once")}
          >
            {tx("允许一次")}
          </button>
          <button
            type="button"
            disabled={disabled}
            data-testid="approve-deny"
            onClick={() => answer("deny")}
          >
            {tx("拒绝")}
          </button>
          <button
            type="button"
            disabled={disabled}
            onClick={() => answer("abort")}
            className="plain"
          >
            {tx("结束本轮")}
          </button>
        </>
      }
    >
      <p className="approval-tool">
        {tx("工具：")}
        <code dir="ltr">{a.tool}</code>
      </p>
      {context.rights.length > 0 && (
        <ul className="approval-rights" aria-label={tx("请求的权限")}>
          {context.rights.map((right) => (
            <li key={right}>{right}</li>
          ))}
        </ul>
      )}
      {a.reason && (
        <p
          className="approval-reason"
          tabIndex={a.reason.length > 220 ? 0 : undefined}
        >
          <strong>{tx("原因：")}</strong>
          {a.reason}
        </p>
      )}
      <details className="approval-card-details">
        <summary>
          <Icon n="right" size={12} />
          {tx("操作详情")}
        </summary>
        <div
          className="approval-card-detail-body"
          tabIndex={0}
          aria-label={tx("操作详情正文")}
        >
          <HostScope value={a.scope} />
          {a.arguments != null && a.arguments !== false && (
            <section>
              <h4>{tx("操作参数")}</h4>
              <pre>{detail(a.arguments)}</pre>
            </section>
          )}
          {(
            [
              ["额外权限", a.extra],
              ["命令策略", a.policy],
            ] as const
          ).map(([label, value]) =>
            value != null && value !== false ? (
              <section key={label}>
                <h4>{tx(label)}</h4>
                <pre>{detail(value)}</pre>
              </section>
            ) : null,
          )}
        </div>
      </details>
    </ApprovalCard>
  );
}

export function PeerThreadMessage({
  item,
  sourceTitle,
  open,
}: {
  item: Item;
  sourceTitle?: string;
  open?: (thread: string, workspace: string) => void;
}) {
  const t = useI18n();
  const source = item.source_thread_id,
    workspace = item.source_workspace;
  const title =
    sourceTitle ||
    (item.source_title && item.source_title !== source
      ? item.source_title
      : "") ||
    t("协作会话", "Collaboration thread", "對話協作");
  const origin = t("来自会话", "From thread", "來自對話");
  const detail = [workspace ? windowsPathSpelling(workspace) : "", source]
    .filter(Boolean)
    .join(" · ");
  return (
    <div
      className="peer-message-rail mt-3"
      data-testid="peer-thread-message"
      aria-label={t(
        "其他会话来信",
        "Message from another thread",
        "其他對話來信",
      )}
    >
      <header className="peer-message-origin flex min-h-[17px] items-baseline justify-end gap-[5px] whitespace-nowrap text-xs leading-[17px] text-muted [&>bdi]:truncate">
        <span>{origin}：</span>
        {source && workspace && open ? (
          <button
            type="button"
            className="link min-w-0 truncate p-0 text-start text-accent"
            aria-label={t("打开来源会话", "Open source thread", "開啟來源對話")}
            title={detail}
            onClick={() => open(source, workspace)}
          >
            <bdi dir="auto">{title}</bdi>
          </button>
        ) : (
          <bdi dir="auto" title={detail}>
            {title}
          </bdi>
        )}
        {source && (
          <span className="peer-message-id shrink-0" title={source}>
            #{source.slice(-8)}
          </span>
        )}
        {item.passive && (
          <span>
            {t(
              "留言 · 尚未送入运行轮",
              "Message · not yet sampled",
              "留言 · 尚未送入執行輪",
            )}
          </span>
        )}
        {item.is_result && (
          <span>{t("结果回执", "Result receipt", "結果回執")}</span>
        )}
      </header>
      <article className="message user peer-message group/message relative ms-auto mt-1 mb-7 w-fit max-w-[78%] rounded-[18px] bg-workbench-hover px-4 py-2.5 max-[740px]:max-w-[90%]">
        <Rich text={item.text} />
        {!!item.text && (
          <div className="message-actions absolute end-0 top-full flex h-6 justify-end opacity-0 transition-opacity duration-[120ms] group-hover/message:opacity-100 group-focus-within/message:opacity-100 focus-within:opacity-100 [@media(hover:none)]:opacity-100 motion-reduce:transition-none [&_.copy-text]:min-h-6 [&_.copy-text]:min-w-6 [&_.copy-text]:justify-center">
            <CopyText text={item.text} label={tr("复制消息")} compact />
          </div>
        )}
      </article>
    </div>
  );
}

export function PeerDestination({
  link,
  title,
  open,
}: {
  link: PeerLink;
  title: string;
  open: (thread: string, workspace: string) => void;
}) {
  const t = useI18n(),
    { target, reply } = link;
  const state =
    reply?.state === "completed"
      ? t("已完成", "Completed", "已完成")
      : reply?.state === "failed"
        ? t("任务失败", "Task failed", "任務失敗")
        : reply?.state === "cancelled"
          ? t("任务已停止", "Task stopped", "任務已停止")
          : reply?.state === "recent"
            ? t("最近答复", "Recent reply", "最近答覆")
            : t(
                "已投递 · 暂无结果",
                "Delivered · no result yet",
                "已投遞 · 暫無結果",
              );
  return (
    <Button
      type="button"
      variant="secondary"
      className="peer-destination mt-2 mb-4 flex h-auto w-[min(100%,36rem)] justify-start gap-2.5 rounded-panel border-subtle bg-raised px-3 py-2.5 text-start text-primary hover:bg-message"
      data-testid="peer-target-open"
      aria-label={
        t("打开目标会话", "Open target thread", "開啟目標對話") + " · " + title
      }
      title={windowsPathSpelling(target.repo) + " · " + target.threadId}
      onClick={() => open(target.threadId, target.repo)}
    >
      <Reply size={16} aria-hidden="true" className="shrink-0 text-muted" />
      <span className="peer-destination-text grid min-w-0 gap-0.5 [&>*]:truncate [&>small]:text-muted">
        <strong>{title}</strong>
        <small>{reply?.text ? `${state} · ${reply.text}` : state}</small>
      </span>
    </Button>
  );
}
