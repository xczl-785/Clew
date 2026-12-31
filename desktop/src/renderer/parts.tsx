import {
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  ArrowUpRight,
  Check,
  ChevronDown,
  ChevronRight,
  CodeXml,
  Ellipsis,
  File,
  FileDiff,
  Folder,
  FolderOpen,
  GitBranch,
  Globe,
  Image,
  Layers,
  ListTree,
  Lock,
  LogOut,
  Maximize,
  MessageSquare,
  Minimize,
  Monitor,
  Moon,
  PanelLeft,
  PanelRight,
  Pencil,
  Plus,
  RefreshCw,
  Reply,
  Search,
  Settings,
  ShieldAlert,
  ShieldCheck,
  ShieldQuestion,
  Square,
  SquarePen,
  Sun,
  Terminal,
  Trash2,
  X,
  type LucideIcon,
} from "lucide-react";
import {
  Button,
  Dialog as UiDialog,
  DialogContent,
  DialogTitle,
  DialogDescription,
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
import React, { memo, useRef, useState } from "react";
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
const icons: Record<IconName, LucideIcon> = {
  trash: Trash2,
  comment: MessageSquare,
  image: Image,
  "file-tree": ListTree,
  "right-side": PanelRight,
  expand: Maximize,
  collapse: Minimize,
  side: PanelLeft,
  pencil: Pencil,
  compose: SquarePen,
  folder: Folder,
  "folder-open": FolderOpen,
  search: Search,
  settings: Settings,
  plus: Plus,
  down: ChevronDown,
  right: ChevronRight,
  diff: FileDiff,
  send: ArrowUp,
  stop: Square,
  refresh: RefreshCw,
  back: ArrowLeft,
  forward: ArrowRight,
  globe: Globe,
  branch: GitBranch,
  file: File,
  close: X,
  terminal: Terminal,
  check: Check,
  lock: Lock,
  "permission-ask": ShieldQuestion,
  "permission-auto": ShieldCheck,
  "permission-full": ShieldAlert,
  more: Ellipsis,
  arrow: ArrowUpRight,
  layers: Layers,
  sun: Sun,
  moon: Moon,
  screen: Monitor,
  release: LogOut,
  reply: Reply,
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
  const Glyph = icons[n];
  return (
    <Glyph
      className={className}
      size={size}
      strokeWidth={1.65}
      aria-hidden="true"
    />
  );
}
export function Mark({ large = false }: { large?: boolean }) {
  return (
    <span
      aria-hidden="true"
      className={cn(
        "mark inline-grid size-[25px] place-items-center rounded-control border border-solid border-control bg-canvas text-primary",
        large && "mark-large size-[46px] rounded-panel shadow-float",
      )}
    >
      <CodeXml size={large ? 32 : 20} strokeWidth={2.1} />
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
  const previous = useRef(document.activeElement);
  const content = useRef<HTMLDivElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  return (
    <UiDialog open onOpenChange={(open) => !open && close()}>
      <DialogContent
        ref={content}
        className={cn(
          "desktop-dialog flex max-h-[min(745px,calc(100dvh-48px))] w-[calc(100vw-32px)] flex-col overflow-hidden rounded-[14px] p-0 max-[570px]:w-[calc(100vw-24px)] max-[570px]:max-h-[calc(100dvh-26px)]",
          size === "compact"
            ? "max-w-[440px]"
            : size === "wide"
              ? "max-w-[620px]"
              : "max-w-[510px]",
        )}
        data-dialog-size={size}
        hideClose
        {...(!description ? { "aria-describedby": undefined } : {})}
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          const first = content.current?.querySelector<HTMLElement>(
            "[data-dialog-focus], .search-box input:not(:disabled), .name-form input:not(:disabled)",
          );
          (first ?? title.current)?.focus({ preventScroll: true });
        }}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          if (
            previous.current instanceof HTMLElement &&
            previous.current.isConnected
          )
            previous.current.focus({ preventScroll: true });
        }}
        onEscapeKeyDown={
          onEscape
            ? (event) => {
                event.preventDefault();
                onEscape();
              }
            : undefined
        }
      >
        <header className="dialog-title flex min-h-14 shrink-0 items-start gap-3 border-b border-subtle bg-canvas px-6 py-3 max-[570px]:px-[15px]">
          <div className="desktop-dialog-heading min-w-0 flex-auto self-center">
            <DialogTitle
              ref={title}
              tabIndex={-1}
              className="m-0 p-0 text-base leading-6 wrap-anywhere outline-none"
            >
              {label}
            </DialogTitle>
            {description && (
              <DialogDescription className="mt-1 mb-0 text-xs">
                {description}
              </DialogDescription>
            )}
          </div>
          <IB n="close" label={tr("关闭")} onClick={close} />
        </header>
        <div className="desktop-dialog-body min-h-0 min-w-0 flex-auto overflow-auto overscroll-contain px-6 pb-5 pt-3 max-[570px]:px-[15px]">
          {children}
        </div>
      </DialogContent>
    </UiDialog>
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
      <p
        className="fact py-1 text-xs text-muted tabular-nums"
        data-testid="context-compacted"
      >
        {t("上下文已压缩", "Context compacted", "上下文已壓縮")}
      </p>
    ) : (
      <p className="fact py-1 text-xs text-muted tabular-nums">{item.text}</p>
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
    <section
      className="approval-scope [&_p]:my-[3px] [&_p]:text-muted [&_ul]:my-1 [&_ul]:ps-5 [&_pre]:[unicode-bidi:plaintext] [&_pre]:[font-variant-ligatures:none]"
      data-testid="approval-host-scope"
    >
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
              <div className="approval-scope-label mt-[7px] mb-[3px] font-semibold">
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
      className="approval approval-card min-w-0 rounded-xl border border-s-[3px] border-solid border-warn-edge border-s-warn bg-raised px-3 py-2 text-sm max-[550px]:px-2 [@media(520px_<=_width_<=_750px)_and_(max-height:550px)]:[.review-on_&]:grid [@media(520px_<=_width_<=_750px)_and_(max-height:550px)]:[.review-on_&]:grid-cols-[minmax(0,1fr)_auto] [@media(520px_<=_width_<=_750px)_and_(max-height:550px)]:[.review-on_&]:gap-x-3"
      role={role}
      aria-label={label ?? tx("待审批的操作")}
      aria-busy={busy}
    >
      <div className="approval-content min-w-0 [@media(520px_<=_width_<=_750px)_and_(max-height:550px)]:[.review-on_&]:max-h-[calc(min(140px,27dvh)-14px)] [@media(520px_<=_width_<=_750px)_and_(max-height:550px)]:[.review-on_&]:overflow-y-auto">
        <div className="approval-heading flex items-start gap-2 [@media(520px_<=_width_<=_750px)_and_(max-height:550px)]:[.review-on_&]:sticky [@media(520px_<=_width_<=_750px)_and_(max-height:550px)]:[.review-on_&]:top-0 [@media(520px_<=_width_<=_750px)_and_(max-height:550px)]:[.review-on_&]:bg-raised [@media(520px_<=_width_<=_750px)_and_(max-height:550px)]:[.review-on_&]:z-sticky">
          <h3 className="m-0 flex min-w-0 flex-auto items-start gap-2 text-sm font-semibold leading-6 wrap-anywhere">
            <span className="approval-mark grid size-6 shrink-0 place-items-center rounded-md bg-warn-tint text-warn">
              <Icon n="lock" size={16} />
            </span>
            <bdi dir="auto">{title}</bdi>
          </h3>
          <span className="approval-waiting mt-[3px] whitespace-nowrap text-xs leading-[18px] text-warn">
            {tx("待审批")}
          </span>
        </div>
        {children}
      </div>
      <div className="approval-actions mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 border-t border-subtle pt-1 [&>button]:min-h-8 [&>button]:whitespace-nowrap [@media(max-height:550px)]:[&>button]:min-h-7 [@media(520px_<=_width_<=_750px)_and_(max-height:550px)]:[.review-on_&]:self-end [@media(520px_<=_width_<=_750px)_and_(max-height:550px)]:[.review-on_&]:flex-nowrap [@media(520px_<=_width_<=_750px)_and_(max-height:550px)]:[.review-on_&]:border-t-0">
        {actions}
      </div>
    </section>
  );
}

export function Ask({
  a,
  answer,
  disabled,
}: {
  a: Approval;
  answer: (d: "once" | "session" | "persistent" | "deny" | "abort") => void;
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
          <Button
            type="button"
            disabled={disabled}
            data-testid="approve-once"
            onClick={() => answer("once")}
          >
            {tx("允许一次")}
          </Button>
          {!a.forced_ask && (
            <Button
              type="button"
              disabled={disabled}
              data-testid="approve-session"
              onClick={() => answer("session")}
            >
              {t("本会话允许", "Allow for session", "本對話允許")}
            </Button>
          )}
          {a.persistent_prefix?.length ? (
            <Button
              type="button"
              disabled={disabled}
              data-testid="approve-persistent"
              onClick={() => answer("persistent")}
            >
              {t(
                "持久允许此前缀",
                "Always allow this prefix",
                "持久允許此前綴",
              )}
            </Button>
          ) : null}
          <Button
            type="button"
            disabled={disabled}
            data-testid="approve-deny"
            onClick={() => answer("deny")}
          >
            {tx("拒绝")}
          </Button>
          <Button
            type="button"
            disabled={disabled}
            onClick={() => answer("abort")}
            variant="ghost"
            className="plain"
          >
            {tx("结束本轮")}
          </Button>
        </>
      }
    >
      <p className="approval-tool m-0 mt-0.5 mb-1 ps-8 text-xs leading-[18px] text-muted [&>code]:text-primary">
        {tx("工具：")}
        <code dir="ltr">{a.tool}</code>
      </p>
      {a.persistent_prefix?.length ? (
        <p className="text-xs text-muted" data-testid="persistent-prefix">
          {t("持久授权前缀：", "Persistent prefix: ", "持久授權前綴：")}
          <code>{JSON.stringify(a.persistent_prefix)}</code>
          {t(
            "。后续不同参数也会免命令审批，不扩大沙箱权限。",
            ". Future arguments also skip command approval; sandbox permissions do not expand.",
            "。後續不同參數也會免命令審批，不擴大沙箱權限。",
          )}
        </p>
      ) : null}
      {context.rights.length > 0 && (
        <ul
          className="approval-rights my-1 flex list-none flex-wrap gap-x-2 gap-y-1 p-0 [&>li]:rounded-md [&>li]:bg-warn-tint [&>li]:px-1.5 [&>li]:py-0.5 [&>li]:text-xs"
          aria-label={tx("请求的权限")}
        >
          {context.rights.map((right) => (
            <li key={right}>{right}</li>
          ))}
        </ul>
      )}
      {a.reason && (
        <p
          className="approval-reason my-1 max-h-[min(14vh,90px)] overflow-y-auto whitespace-pre-wrap text-xs text-muted [&>strong]:font-semibold [&>strong]:text-primary"
          tabIndex={a.reason.length > 220 ? 0 : undefined}
        >
          <strong>{tx("原因：")}</strong>
          {a.reason}
        </p>
      )}
      <Disclosure className="approval-card-details group max-h-none overflow-visible">
        <DisclosureTrigger asChild>
          <Button
            variant="ghost"
            type="button"
            className="flex min-h-7 w-fit items-center gap-1 rounded-md border-0 bg-transparent p-0 text-xs text-muted"
          >
            <ChevronRight
              size={12}
              className="group-data-[state=open]:rotate-90"
              aria-hidden="true"
            />
            {tx("操作详情")}
          </Button>
        </DisclosureTrigger>
        <DisclosureContent
          className="approval-card-detail-body min-w-0 max-h-[min(18vh,145px)] overflow-auto overscroll-contain px-px py-[3px] [&_section+section]:mt-[7px] [&_h4]:mt-0 [&_h4]:mb-1 [&_h4]:text-xs [&_h4]:font-semibold [&_h4]:text-muted [&_pre]:m-0 [&_pre]:max-w-full [&_pre]:overflow-auto [&_pre]:rounded-md [&_pre]:border [&_pre]:border-solid [&_pre]:border-subtle [&_pre]:bg-canvas [&_pre]:px-2 [&_pre]:py-1.5"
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
        </DisclosureContent>
      </Disclosure>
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
