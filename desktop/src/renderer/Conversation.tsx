import { VerificationControl } from "./VerificationSettings";
import { Button, IconButton, Textarea, cn } from "./ui";
import {
  Pencil,
  GitBranch,
  RotateCcw,
  Search,
  Folder,
  ArrowUp,
  Square,
  X,
  Lock,
} from "lucide-react";
import { peerTranscriptLinks } from "./peer-transcript";
import { PeerDestination } from "./parts";
import { PeerWorkspaceApproval } from "./PeerWorkspaceApproval.tsx";
import { commandHistory } from "./command-activity";
import { EditSentMessage, editUnknownMessage } from "./EditSentMessage";
import { latestEditableInput } from "./edit-input-target";
import { sameEditInput } from "../edit-input-facts";
import { ConversationTitle } from "./ConversationTitle";
import { MAX_DRAFT_IMAGES, type ImageDraftRow } from "./image-drafts";
import { type AnnotationDraftRow } from "./annotation-draft-owner";
import { BrowserAnnotationAttachment } from "./BrowserAnnotationAttachment";
import { decodeBrowserAnnotations } from "./browser-annotation-delivery";
import { HistoryImages, ImageDraftStrip } from "./ImageAttachments";
import { composerCopy } from "./composer-copy";
import { ActivityRows } from "./ActivityRows";
import { tr, translate } from "./i18n";
import React, {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import type {
  Project,
  Settings,
  Decision,
  EditInputAnchor,
  EditInputCommit,
  EditInputReceipt,
  PendingSentEdit,
  PermissionMode,
  PermissionState,
  WorkingModel,
  WorkingReasoning,
} from "../shared";
import { Ask, IB, Icon, Message, Rich } from "./parts";
import { ChildRecords, InlineReferences, useChildCatalog } from "./Extensions";
import { ComposerToolbar } from "./ComposerToolbar";
import {
  sendKeyLabel,
  submitsComposer,
  type FollowUp,
  type SendKey,
} from "../desktop-preferences";
import type { TurnReview } from "./TurnReview";
import { ConversationFindBar } from "./conversation-find";
import { useTranscriptViewport } from "./transcript-viewport";
import { ManageSiwcUsage } from "./rich";
import {
  runtimeStatusLabel,
  stopAccepted,
  live,
  put,
  subscribe,
  historyItem,
  failureHint,
  type Item,
  liveTranscript,
  mergePeerTranscript,
} from "./session";
import {
  MAX_DRAFT_SKILLS,
  type DraftRange,
  type DraftSkill,
} from "../draft-skills";
import { InlineSkills } from "./InlineSkills";
import { type DesktopQueueItem } from "./composer-delivery";
import { localCommand, commandCandidates } from "./local-commands";
import { SlashCandidates } from "./SlashCandidates";
import {
  api,
  type DraftChange,
  type View,
  type ArchiveFailure,
  apiError,
  sessionReleaseState,
  byThread,
  sidebarThreadTitle,
  conversationTitle,
} from "./conversation-workbench";

function useLive(sid?: string) {
  const sub = useCallback((fn: () => void) => subscribe(sid || "", fn), [sid]);
  return useSyncExternalStore(sub, () => live(sid || ""));
}
function removeQueuedLabel(position: number) {
  return translate(
    `移除第 ${position} 条待发消息`,
    `Remove queued message ${position}`,
    `移除第 ${position} 則待傳送訊息`,
  );
}
export function Conversation({
  v,
  project,
  draft,
  draftSkills,
  imageRows,
  annotationRows = [],
  annotationBusy = false,
  annotationEditing = false,
  editAnnotation,
  removeAnnotation,
  detachAnnotations,
  pickImages,
  addImages,
  removeImage,
  reattachImage,
  change,
  recallFailedInput,
  recallSkillFollowUp,
  act,
  archiveFailure,
  dismissArchiveFailure,
  restoreArchive,
  onForkOccupied,
  onRefreshOccupied,
  openForkSource,
  forkSourceTitle,
  forkAt,
  rewindAt,
  editPending,
  checkPendingEdit,
  submitSentEdit,
  checkSentEdit,
  review,
  reviewing,
  workspaceOpen,
  backgroundBrowserActivity,
  openWorkspace,
  openTurnReview,
  openPeerThread,
  decidePeerWorkspace,
  peerTitles,
  peerInbox = [],
  peerInboxHasMore = false,
  workspaceExpanded,
  drawerOpen,
  openUsage,
  localAction,
  compact,
  agentsOpen,
  openAgents,
  closeAgents,
  findBlocked,
  prepareFind,
  openProject,
  openModelManagement,
  repairModelService,
  openComposerProject,
  chooseComposerProject,
  composerProjects,
  composerSettings,
  sendKey,
  followUp,
  showContext,
  openSkills,
  chooseWorkingModel,
  workbenchModel,
  workbenchPermission,
  choosePermission,
  projectOpening,
  composeFocus,
  consumeComposeFocus,
  prev,
  historyBusy,
  queue,
  queueItem,
  unqueue,
  restoreQueued,
  startQueue,
  queueBusy,
  queueClaim,
  canPromoteQueued,
  promoteQueued,
  reconcileQueued,
  pauseQueue,
  pendingCount,
  recoverPending,
}: {
  v: View | undefined;
  project: Project | undefined;
  draft: string;
  draftSkills: readonly DraftSkill[];
  imageRows: readonly ImageDraftRow[];
  annotationRows?: readonly AnnotationDraftRow[];
  annotationBusy?: boolean;
  annotationEditing?: boolean;
  editAnnotation?: (row: AnnotationDraftRow) => void;
  removeAnnotation?: (row: AnnotationDraftRow) => void;
  detachAnnotations?: () => void;
  pickImages: () => Promise<void>;
  addImages: (files: File[]) => Promise<void>;
  removeImage: (id: string) => void;
  reattachImage: (id: string) => Promise<boolean>;
  change: (s: string, operation?: DraftChange) => void;
  recallFailedInput: (text: string) => boolean;
  recallSkillFollowUp?: () => boolean;
  act: (text: string) => Promise<unknown>;
  archiveFailure?: ArchiveFailure;
  dismissArchiveFailure: () => void;
  restoreArchive?: () => void;
  onForkOccupied?: () => void;
  onRefreshOccupied?: () => void;
  openForkSource?: () => void;
  forkSourceTitle?: string;
  forkAt?: (cutoff: number) => void;
  rewindAt?: (cutoff: number) => void;
  editPending?: PendingSentEdit;
  checkPendingEdit?: () => Promise<string>;
  submitSentEdit?: (
    request: EditInputCommit,
    draftId: string,
  ) => Promise<EditInputReceipt>;
  checkSentEdit?: (request: EditInputCommit) => Promise<EditInputReceipt>;
  review: () => void;
  reviewing: boolean;
  workspaceOpen: boolean;
  backgroundBrowserActivity?: React.ReactNode;
  openWorkspace: () => void;
  openTurnReview?: (report: TurnReview) => void;
  openPeerThread?: (thread: string, workspace: string) => void;
  decidePeerWorkspace: (
    sid: string,
    requestId: string,
    approve: boolean,
  ) => Promise<void>;
  peerTitles: ReadonlyMap<string, string>;
  peerInbox?: Item[];
  peerInboxHasMore?: boolean;
  workspaceExpanded: boolean;
  drawerOpen: boolean;
  openUsage: () => void;
  localAction: (name: string) => void;
  compact: (queued: boolean) => Promise<void>;
  agentsOpen: boolean;
  openAgents: () => void;
  closeAgents: () => void;
  findBlocked: boolean;
  prepareFind: () => void;
  projectOpening: boolean;
  composeFocus: number;
  consumeComposeFocus: () => void;
  openProject: () => void;
  openModelManagement: () => void;
  repairModelService: (serviceId: string) => void;
  openComposerProject: () => void;
  chooseComposerProject: (id: string) => void;
  composerProjects: Project[];
  composerSettings?: Settings;
  sendKey: SendKey;
  followUp: FollowUp;
  showContext: boolean;
  openSkills: (insert?: (text: string) => boolean) => void;
  chooseWorkingModel: (
    id: string,
    revision: string,
    reasoning?: WorkingReasoning,
  ) => Promise<string | undefined>;
  workbenchModel?: WorkingModel;
  workbenchPermission?: PermissionMode;
  choosePermission: (
    mode: PermissionMode,
    current?: PermissionState | { mode: PermissionMode },
  ) => Promise<void>;
  prev: () => void;
  historyBusy: boolean;
  queue: (DesktopQueueItem & { imagesUnavailable?: boolean })[];
  queueItem: (s: string) => void;
  unqueue: (id: string) => void;
  restoreQueued: (id: string) => void;
  queueClaim?: { id: string; uncertain?: true };
  canPromoteQueued: boolean;
  promoteQueued: (id: string) => void;
  reconcileQueued: () => void;
  startQueue: () => void;
  queueBusy: boolean;
  pauseQueue: (id: string) => void;
  pendingCount: number;
  recoverPending?: () => void;
}) {
  const s = useLive(v?.sid),
    [approving, setApproving] = useState<number[]>([]),
    [localErr, showErr] = useState(""),
    [showAllQueued, setShowAllQueued] = useState(false),
    [edit, setEdit] = useState<{
      anchor: EditInputAnchor;
      rowKey: string;
      draftId: string;
    }>(),
    [editReadback, setEditReadback] = useState(""),
    [checkingEdit, setCheckingEdit] = useState(false),
    [setupNeeded, setSetupNeeded] = useState<"first" | "credential" | null>(
      null,
    );
  const input = useRef<HTMLTextAreaElement>(null),
    inputRange = useRef<DraftRange | undefined>(undefined),
    composing = useRef(false);
  useEffect(() => {
    const editor = input.current;
    if (!editor) return;
    const capture = () => {
      const start = editor.selectionStart;
      const end = editor.selectionEnd;
      inputRange.current = start === end ? undefined : { start, end };
    };
    editor.addEventListener("beforeinput", capture);
    return () => editor.removeEventListener("beforeinput", capture);
  }, [project?.id, v?.key]);
  const liveRows = React.useMemo(
    () => liveTranscript(s),
    [s.messages, s.steerPlacements],
  );
  const waitingInputCount = Math.max(
    0,
    pendingCount -
      s.steerPlacements.filter((entry) => !entry.recordedId).length,
  );
  const savedRows = React.useMemo(
      () =>
        commandHistory(v?.base?.entries || [], s.commandActivities)
          .map(historyItem)
          .filter((r): r is Item => r !== null),
      [v?.base, s.commandActivities],
    ),
    hasOwner = !!v?.sid && s.status !== "closed",
    archived = v?.archiveState === "archived",
    archiveUnavailable = v?.archiveState === "unavailable",
    lockedHistory = archived || archiveUnavailable,
    readOnly = !!v?.tid && !hasOwner,
    waiting = !!v?.busy,
    running = s.status === "running" || s.status === "finishing",
    empty = !v?.tid && !s.messages.length && !s.preview && !running;
  const { history, live: currentRows } = React.useMemo(
    () => mergePeerTranscript(savedRows, liveRows),
    [savedRows, liveRows],
  );
  const count = history.length + currentRows.length;
  const editable = latestEditableInput(history, s.messages);
  const activityItems = React.useMemo(
    () => [
      ...history.map((row) => ({ ...row, id: "history:" + row.id })),
      ...currentRows.map((row) => ({ ...row, id: "live:" + row.id })),
    ],
    [history, currentRows],
  );
  const peerLinks = React.useMemo(
    () => peerTranscriptLinks([...activityItems, ...peerInbox]),
    [activityItems, peerInbox],
  );
  const state =
    s.asks.length || s.peerWorkspaceApprovals?.length
      ? "approval"
      : s.status === "closed"
        ? "closed"
        : running
          ? "busy"
          : s.outcome === "本轮失败"
            ? "failed"
            : "normal";
  const activePhase = lockedHistory ? null : runtimeStatusLabel(s, translate);
  const permissionThread = v?.tid || s.thread || undefined;
  const permissionSession = hasOwner ? v?.sid : undefined;
  const permissionKey = lockedHistory
    ? undefined
    : (permissionSession ??
      (permissionThread && v && byThread(v.pid, permissionThread)));
  const [permissionRead, readPermission] = useState<{
    key: string;
    state?: PermissionState | { mode: PermissionMode };
  }>();
  const [permissionRetry, retryPermission] = useState(0);
  useEffect(() => {
    if (!v || !permissionKey || (!permissionSession && !permissionThread))
      return;
    let current = true;
    const { pid } = v;
    void Promise.resolve()
      .then(() =>
        permissionSession
          ? api.sessionPermission(permissionSession)
          : api.threadPermission(pid, permissionThread!),
      )
      .then(
        (state) => {
          if (current) readPermission({ key: permissionKey, state });
        },
        () => {
          if (current) readPermission({ key: permissionKey });
        },
      );
    return () => {
      current = false;
    };
  }, [
    v?.pid,
    v?.workingModel,
    v?.permissionRevision,
    permissionKey,
    permissionSession,
    permissionThread,
    permissionRetry,
  ]);
  const permission =
    permissionRead?.key === permissionKey ? permissionRead?.state : undefined;
  const draftPermission = v?.draftPermission?.mode ?? workbenchPermission;
  // An attached connection describes its previous preparation, not the
  // capability Rust will resolve for the next turn. Only the cold selection
  // is a useful local preflight; the host decides Start, Queue and Steer.
  const [coldProjection, setColdProjection] = useState<{
    projectId: string;
    model: WorkingModel | undefined;
  }>();
  const coldModel =
    !hasOwner && coldProjection?.projectId === project?.id
      ? coldProjection?.model
      : undefined;
  const coldImageUnsupported =
    !!coldModel && !coldModel.userImages && !coldModel.userImagesPending;
  const imageBlocked =
    imageRows.length > 0 &&
    (imageRows.some((row) => row.status !== "ready") || coldImageUnsupported);
  const [imageDrag, setImageDrag] = useState(false);
  const imageInputDisabled =
    !project || lockedHistory || waiting || historyBusy || annotationBusy;
  const canSubmit =
    !!project &&
    !lockedHistory &&
    (!!draft.trim() || imageRows.length > 0 || annotationRows.length > 0) &&
    !annotationBusy &&
    !annotationEditing &&
    annotationRows.length <= 5 &&
    !(
      annotationRows.some((row) => !!row.draft.image) &&
      (coldImageUnsupported || imageRows.length >= MAX_DRAFT_IMAGES)
    ) &&
    !imageBlocked &&
    !waiting &&
    !historyBusy &&
    !editPending &&
    s.status !== "finishing";
  const error = v?.error || s.notice || localErr;
  const command = localCommand(draft);
  const usageCommand =
    !!project && !lockedHistory && command.kind === "command";
  const [slashDismissed, dismissSlash] = useState("");
  const [editorFocused, setEditorFocused] = useState(false);
  const candidates = slashDismissed === draft ? [] : commandCandidates(draft);
  useLayoutEffect(() => {
    if (composeFocus && input.current) {
      input.current.focus({ preventScroll: true });
      consumeComposeFocus();
    }
  }, [composeFocus]);
  const {
    sc,
    content,
    baseFirst,
    find,
    older,
    loadOlder,
    jumpLatest,
    onTimelineScroll,
  } = useTranscriptViewport({
    viewKey: v?.key,
    empty,
    count,
    preview: s.preview,
    process: s.process,
    activePhase,
    historyBusy,
    hasOlderPage: v?.base?.before != null,
    prev,
    findBlocked,
    prepareFind,
  });
  useEffect(() => {
    if (edit && !activityItems.some((item) => item.id === edit.rowKey))
      setEdit(undefined);
  }, [activityItems, edit]);
  const renderItem = (m: Item, key: string, hideElapsed = false) => {
    const searchable =
      !m.pendingSteer &&
      (m.kind === "tool" || m.kind === "user" || m.kind === "assistant");
    const canEdit =
      m.kind === "user" &&
      editable &&
      !lockedHistory &&
      !waiting &&
      !editPending &&
      !edit &&
      submitSentEdit &&
      checkSentEdit &&
      !(running && s.taskKind === "compact") &&
      ((key === "history:" + editable.rowId &&
        !!m.editInput &&
        sameEditInput(m.editInput, editable.anchor)) ||
        (key.startsWith("live:") &&
          !!m.editInput &&
          sameEditInput(m.editInput, editable.anchor) &&
          s.messages.some((item) => item.id === editable.rowId)));
    const actionLabel = translate(
      "编辑已发送消息",
      "Edit sent message",
      "編輯已傳送訊息",
    );
    const thread = v?.tid || s.thread;
    if (
      edit &&
      edit.rowKey === key &&
      project &&
      thread &&
      submitSentEdit &&
      checkSentEdit
    ) {
      const scope = { projectId: project.id, threadId: thread };
      return (
        <div key={key} data-transcript-entry="">
          <EditSentMessage
            key={edit.draftId}
            scope={scope}
            anchor={edit.anchor}
            draftId={edit.draftId}
            running={running}
            currentTarget={
              !!editable && sameEditInput(edit.anchor, editable.anchor)
            }
            waiting={waiting || historyBusy}
            readDraft={() =>
              api.editInputDraft(scope.projectId, scope.threadId, edit.anchor)
            }
            submit={submitSentEdit}
            check={checkSentEdit}
            close={() => {
              setEdit(undefined);
              requestAnimationFrame(() =>
                sc.current
                  ?.querySelector<HTMLButtonElement>(
                    '[data-testid="edit-sent-message"]',
                  )
                  ?.focus({ preventScroll: true }),
              );
            }}
          />
        </div>
      );
    }
    const forkCutoff =
      m.kind === "assistant" &&
      Number.isSafeInteger(m.forkCutoff) &&
      m.forkCutoff! > 0
        ? m.forkCutoff
        : undefined;
    const forkLabel = translate(
      "从此回复分叉",
      "Fork from this response",
      "從此回覆分叉",
    );
    return (
      <div
        key={key}
        data-transcript-entry=""
        data-steer-row={key.startsWith("live:steer:") ? key : undefined}
        data-conversation-find-row={searchable ? key : undefined}
        data-find-surface={
          searchable ? (m.kind === "tool" ? "summary" : "message") : undefined
        }
        data-conversation-find-active={
          searchable && find.current === key ? "true" : undefined
        }
      >
        {m.pendingSteer && !!m.attachments?.length && (
          <p className="image-note mx-4 mt-2 mb-0 text-xs leading-[1.5] text-muted [@media(max-width:750px)]:mx-3">
            {translate(
              `${m.attachments.length} 张图片`,
              `${m.attachments.length} image(s)`,
              `${m.attachments.length} 張圖片`,
            )}
          </p>
        )}
        {!m.pendingSteer &&
          !!m.attachments?.length &&
          project &&
          (v?.tid || s.thread) && (
            <HistoryImages
              key={JSON.stringify([project.id, v?.tid || s.thread])}
              project={project.id}
              thread={(v?.tid || s.thread)!}
              images={m.attachments}
              reattach={
                !imageInputDisabled && imageRows.length < MAX_DRAFT_IMAGES
                  ? reattachImage
                  : undefined
              }
              focusComposer={() =>
                input.current?.focus({ preventScroll: true })
              }
            />
          )}
        {m.peerTarget && openPeerThread && !peerLinks.moved.has(m.id) && (
          <button
            type="button"
            className="link rounded-control px-[5px] py-[3px] text-xs text-accent"
            data-testid="peer-target-open"
            onClick={() =>
              openPeerThread(m.peerTarget!.threadId, m.peerTarget!.repo)
            }
          >
            {translate("打开目标会话", "Open target thread", "開啟目標對話")}
          </button>
        )}
        {(m.pendingSteer || m.text || !m.attachments?.length || canEdit) && (
          <Message
            item={m}
            transcript
            hideElapsed={hideElapsed}
            onTurnReview={openTurnReview}
            onPeerThreadOpen={openPeerThread}
            peerSourceTitle={
              m.source_thread_id
                ? peerTitles.get(m.source_thread_id)
                : undefined
            }
            actions={
              canEdit ? (
                <IconButton
                  type="button"
                  size="sm"
                  className="copy-text message-icon size-[26px] rounded-[4px] text-muted hover:text-primary"
                  data-testid="edit-sent-message"
                  aria-label={actionLabel}
                  title={actionLabel}
                  onClick={() => {
                    setEditReadback("");
                    setEdit({
                      anchor: editable.anchor,
                      rowKey: key,
                      draftId: crypto.randomUUID(),
                    });
                  }}
                >
                  <Pencil size={14} aria-hidden="true" />
                </IconButton>
              ) : forkCutoff !== undefined && forkAt && !lockedHistory ? (
                <>
                  <IconButton
                    type="button"
                    size="sm"
                    className="copy-text message-icon size-[26px] rounded-[4px] text-muted hover:text-primary"
                    aria-label={forkLabel}
                    title={forkLabel}
                    onClick={() => forkAt(forkCutoff)}
                  >
                    <GitBranch size={14} aria-hidden="true" />
                  </IconButton>
                  {rewindAt && (
                    <IconButton
                      type="button"
                      size="sm"
                      aria-label={tr("撤销此回合")}
                      title={tr("撤销此回合")}
                      onClick={() => rewindAt(forkCutoff)}
                    >
                      <RotateCcw size={14} />
                    </IconButton>
                  )}
                </>
              ) : undefined
            }
          />
        )}
        {openPeerThread &&
          peerLinks.links
            .get(m.id)
            ?.map((link) => (
              <PeerDestination
                key={link.target.dispatchId || link.target.threadId}
                link={link}
                title={
                  sidebarThreadTitle(
                    link.target.threadId,
                    peerTitles.get(link.target.threadId) || "",
                  ) || tr("协作会话")
                }
                open={openPeerThread}
              />
            ))}
      </div>
    );
  };
  const mac = /mac/i.test(navigator.platform);
  const sendHint = tr(sendKeyLabel(sendKey, mac));
  const primaryFollowUp =
    followUp === "queue" ? tr("排到下一轮") : tr("插入指示");
  const sendLabel = usageCommand
    ? composerCopy("执行本地命令")
    : running
      ? primaryFollowUp
      : tr("发送");
  const canStop = running && !!v?.sid && s.turn !== null;
  const showStop = running && !!v?.sid;
  const primaryStops = showStop && !canSubmit && !usageCommand;
  const stop = (event?: { preventDefault: () => void }) => {
    // An immediate terminal can turn this same DOM button back into Submit
    // before the click's default action. Stop must never submit recovered text.
    event?.preventDefault();
    if (drawerOpen || !canStop || !v?.sid || s.turn === null) return;
    pauseQueue(v.sid);
    const sid = v.sid,
      turn = s.turn;
    void api
      .interrupt(sid, turn)
      .then(() => put(sid, stopAccepted(live(sid), turn)))
      .catch((e) => showErr(apiError(e)));
  };
  const send = () => {
    if (drawerOpen || editPending) return;
    if (command.kind !== "text" && project && !lockedHistory) {
      if (command.kind === "unknown") {
        showErr(
          translate(
            `未知命令 ${command.token}。使用命令列表，或在开头加空格作为正文发送。`,
            `Unknown command ${command.token}. Use the command list, or add a leading space to send it as text.`,
            `未知命令 ${command.token}。請使用命令清單，或在開頭加空格以文字傳送。`,
          ),
        );
        dismissSlash(draft);
        return;
      }
      if (
        running &&
        ![
          "/settings",
          "/language",
          "/usage",
          "/permissions",
          "/agents",
          "/skills",
        ].includes(command.name) &&
        !(command.name === "/compact" && followUp === "queue")
      ) {
        showErr(
          composerCopy("当前任务仍在运行；请等待结束。压缩可按队列模式排队。"),
        );
        return;
      }
      showErr("");
      if (command.name === "/compact") {
        void compact(running && followUp === "queue").catch((e) =>
          showErr(apiError(e)),
        );
      } else {
        change("");
        if (command.name === "/usage") openUsage();
        else if (command.name === "/agents") openAgents();
        else if (command.name === "/skills") openSkills();
        else if (command.name === "/models")
          requestAnimationFrame(() =>
            document
              .querySelector<HTMLButtonElement>(
                '[data-testid="composer-model"]',
              )
              ?.click(),
          );
        else if (command.name === "/permissions")
          requestAnimationFrame(() =>
            document
              .querySelector<HTMLButtonElement>(
                '[data-testid="composer-permission"]',
              )
              ?.click(),
          );
        else localAction(command.name);
      }
      return;
    }
    if (!canSubmit) return;
    if (!hasOwner && setupNeeded) {
      openModelManagement();
      return;
    }
    showErr("");
    if (running && followUp === "queue") {
      queueItem(draft);
      return;
    }
    jumpLatest();
    void act(draft);
  };
  const answer = async (id: number, d: Decision) => {
    if (!v?.sid || approving.includes(id)) return;
    const target = v.sid;
    if (d === "deny" || d === "abort") pauseQueue(target);
    setApproving((a) => [...a, id]);
    try {
      await api.approve(target, id, d);
      const l = live(target);
      put(target, { ...l, asks: l.asks.filter((q) => q.request_id !== id) });
    } catch (e) {
      showErr(apiError(e));
    } finally {
      setApproving((a) => a.filter((x) => x !== id));
    }
  };
  const beginReference = () => {
    const editor = input.current;
    const original = editor?.value ?? draft;
    const a = editor?.selectionStart ?? original.length,
      b = editor?.selectionEnd ?? a;
    return (text: string) => {
      // A chooser can return after switching views or editing the draft.
      // Do not overwrite either a different editor or later input.
      if (!editor?.isConnected || editor.disabled || editor.value !== original)
        return false;
      const left = original.slice(0, a),
        right = original.slice(b),
        addition =
          (left && !/\s$/.test(left) ? " " : "") +
          text +
          (right && !/^\s/.test(right) ? " " : "");
      change(left + addition + right, { range: { start: a, end: b } });
      requestAnimationFrame(() => {
        if (!editor.isConnected || editor.disabled) return;
        editor.focus({ preventScroll: true });
        editor.setSelectionRange(a + addition.length, a + addition.length);
      });
      return true;
    };
  };
  const title = conversationTitle(v, s.title);
  const parentThread =
    project && v?.pid === project.id
      ? v.tid || s.thread || undefined
      : undefined;
  const childCatalog = useChildCatalog(
    project?.id,
    parentThread,
    s.childCatalogRevision,
    hasOwner ? v?.sid : undefined,
    agentsOpen,
  );
  return (
    <main
      className={
        "conversation relative flex [@media(width>750px)]:[.nav-on_&]:rounded-ss-[10px] [@media(width>750px)]:[.nav-on_&]:before:absolute [@media(width>750px)]:[.nav-on_&]:before:inset-0 [@media(width>750px)]:[.nav-on_&]:before:border-0 [@media(width>750px)]:[.nav-on_&]:before:border-t [@media(width>750px)]:[.nav-on_&]:before:border-s [@media(width>750px)]:[.nav-on_&]:before:border-solid [@media(width>750px)]:[.nav-on_&]:before:border-workbench-rule [@media(width>750px)]:[.nav-on_&]:before:rounded-ss-[inherit] [@media(width>750px)]:[.nav-on_&]:before:pointer-events-none [@media(width>750px)]:[.nav-on_&]:before:content-[''] @container/workbench-conversation [--workbench-gutter:24px] [--dock-bottom:20px] [@media(max-width:1050px)]:[--workbench-gutter:16px] [@media(max-width:1050px)]:[.review-on_&]:[--workbench-gutter:12px] [@media(max-width:750px)]:[--dock-bottom:16px] [@media(max-width:750px)_and_(max-height:550px)]:[.review-on_&]:[--dock-bottom:10px] [@media(max-width:750px)]:h-full [@media(max-width:750px)]:w-full [&[hidden]]:hidden min-h-0 min-w-0 flex-col bg-workbench-conversation text-workbench-text win-inline:[@media(width>750px)]:[.nav-on_&]:before:border-t-workbench-rule/50" +
        (empty ? " fresh" : "") +
        (!project ? " no-project" : "")
      }
      aria-label={tr("对话")}
      inert={drawerOpen || workspaceExpanded}
      hidden={workspaceExpanded}
      data-find-open={find.open ? "true" : undefined}
      data-session-release={sessionReleaseState(v, s.status)}
      onKeyDown={(event) => {
        if (
          find.open &&
          !findBlocked &&
          event.key === "Escape" &&
          !event.defaultPrevented &&
          !event.nativeEvent.isComposing &&
          event.nativeEvent.keyCode !== 229
        ) {
          event.preventDefault();
          event.stopPropagation();
          find.close();
        }
      }}
    >
      <header className="thread-head flex h-[var(--ui-titlebar-height)] [@media(max-width:750px)]:h-control-lg shrink-0 items-center gap-2 border-b border-transparent bg-transparent px-4 [.app:not(.nav-on)_&]:pl-[54px] [@media(max-width:750px)]:pl-[54px] [@media(max-width:750px)]:[.review-on_&]:pl-3 [.review-on_&]:border-workbench-rule">
        <div className="title-block flex min-w-0 flex-1 items-center gap-2">
          {project && (
            <span
              className="thread-title-icon flex shrink-0 items-center text-muted"
              aria-hidden="true"
            >
              <Folder size={16} aria-hidden="true" />
            </span>
          )}
          {project ? (
            <><ConversationTitle title={title} />{v?.tid && <VerificationControl projectId={project.id} thread={v.tid} />}</>
          ) : (
            <h1
              title={title}
              className="min-w-0 truncate text-base font-semibold leading-5 text-workbench-text"
            >
              {composerCopy("工作台")}
            </h1>
          )}
          {project && (
            <span
              className="active-project block [@media(max-width:750px)]:hidden @max-[630px]/workbench-conversation:hidden max-w-[min(33%,20ch)] min-w-0 shrink-0 truncate border-s border-workbench-rule ps-2 text-xs leading-[18px] text-workbench-muted"
              title={project.name}
            >
              {project.name}
            </span>
          )}
        </div>
        <div
          className="thread-actions flex shrink-0 items-center gap-1"
          role="group"
          aria-label={tr("查看与工作区工具")}
        >
          {!empty && (
            <IconButton
              type="button"
              className="ib thread-find-toggle text-workbench-icon aria-expanded:bg-workbench-selected aria-expanded:text-workbench-text"
              data-testid="thread-find-toggle"
              ref={find.toggle}
              aria-expanded={find.open}
              aria-controls={find.open ? "thread-find-bar" : undefined}
              aria-label={tr("在当前对话查找")}
              aria-keyshortcuts={
                /mac/i.test(navigator.platform) ? "Meta+F" : "Control+F"
              }
              title={
                "在当前对话查找 (" +
                (/mac/i.test(navigator.platform) ? "⌘ F" : "Ctrl F") +
                ")"
              }
              onClick={find.open ? find.close : find.show}
            >
              <Search size={16} aria-hidden="true" />
            </IconButton>
          )}
          {!!childCatalog.value?.items.length && (
            <IconButton
              type="button"
              size="sm"
              className="ib thread-agents-toggle h-control-sm w-auto min-w-control-sm gap-1.5 px-2 text-workbench-icon hover:bg-workbench-hover @max-[520px]/workbench-conversation:w-control-sm @max-[520px]/workbench-conversation:p-0 @max-[520px]/workbench-conversation:[&>span]:hidden [@media(max-width:750px)]:w-control-sm [@media(max-width:750px)]:p-0 [@media(max-width:750px)]:[&>span]:hidden"
              data-testid="thread-agents"
              aria-label={tr("查看当前会话的子代理")}
              title={tr("查看当前会话的子代理")}
              aria-haspopup="dialog"
              onClick={openAgents}
            >
              <GitBranch size={16} aria-hidden="true" />
              <span aria-hidden="true">{tr("子代理")}</span>
            </IconButton>
          )}
          {(v?.tid || s.thread) && (
            <IB
              n="layers"
              test="usage-open"
              label={tr("查看本对话用量")}
              onClick={openUsage}
            />
          )}
          <IB
            n="diff"
            test="review-toggle"
            label={tr("查看差异")}
            active={reviewing}
            disabled={!project}
            onClick={review}
          />
          {backgroundBrowserActivity}
          {project && !workspaceOpen && (
            <IB
              n="right-side"
              test="right-workspace-toggle"
              label={translate(
                "打开右侧工作区",
                "Open right workspace",
                "開啟右側工作區",
              )}
              onClick={openWorkspace}
            />
          )}
        </div>
      </header>
      <div className="conversation-content relative flex min-h-0 flex-1 flex-col [.fresh_&]:justify-start [.fresh_&]:overflow-hidden">
        {childCatalog.error && !childCatalog.value?.items.length && (
          <div
            className="thread-agents-unavailable flex items-center gap-2 px-3 py-1 text-xs text-muted [&_.link]:min-h-7"
            role="status"
          >
            <span>无法读取子代理记录。</span>
            <button
              type="button"
              className="link rounded-control px-[5px] py-[3px] text-xs text-accent"
              onClick={childCatalog.refresh}
            >
              {tr("重试")}
            </button>
          </div>
        )}
        {find.open && (
          <ConversationFindBar
            find={find}
            older={older}
            historyBusy={historyBusy}
            load={loadOlder}
            latest={jumpLatest}
          />
        )}
        {empty ? (
          <section
            className={cn(
              "welcome mx-auto flex min-h-0 min-w-0 w-[min(100%,calc(var(--ui-reading-width)+var(--workbench-gutter)*2))] flex-1 flex-col items-center gap-2 px-[var(--workbench-gutter)] pt-6 text-center [scrollbar-gutter:stable_both-edges] [&_h2]:m-0 [&_h2]:text-[24px] [&_h2]:font-semibold [&_h2]:leading-8 [&_h2]:tracking-[-0.022em] [&_p]:max-w-[34ch] [&_p]:text-base [&_p]:leading-[22px] [&_p]:text-muted [@media(max-width:750px)]:[.review-on_&]:py-2 ",
              project
                ? "welcome-project justify-end pb-[clamp(56px,23dvh,180px)] [@media(max-height:600px)]:pb-16 [@media(max-width:750px)]:[.review-on_&]:pb-3 [@media(max-height:580px)]:pb-2 [@media(max-height:580px)]:[&_h2]:text-xl [@media(max-height:580px)]:[&_h2]:leading-7"
                : "justify-center pb-[clamp(28px,10vh,88px)] [@media(max-height:580px)]:pb-2",
            )}
          >
            {project ? (
              <>
                <h2>{tr("从哪里开始？")}</h2>
                {setupNeeded && !v?.modelSetupFailure && (
                  <>
                    <p>
                      {setupNeeded === "first"
                        ? composerCopy("先配置一个模型，再发送你的第一条消息。")
                        : composerCopy(
                            "当前模型缺少所需凭据。你也可以在输入框切换模型。",
                          )}
                    </p>
                    <Button
                      type="button"
                      variant="primary"
                      className="welcome-pick primary mt-2 h-9 px-3"
                      data-testid="welcome-model-setup"
                      onClick={openModelManagement}
                    >
                      {tr("配置模型")}
                    </Button>
                  </>
                )}
              </>
            ) : (
              <>
                <span className="welcome-folder mb-1 grid size-10 shrink-0 place-items-center rounded-[10px] border border-solid border-subtle bg-surface text-muted">
                  <Folder size={23} aria-hidden="true" />
                </span>
                <h2>{tr("打开一个项目")}</h2>
                <p>{tr("选择本地文件夹作为工作目录，再开始对话。")}</p>
                <div className="welcome-actions mt-2 flex flex-wrap items-center justify-center gap-x-2 gap-y-1">
                  <Button
                    type="button"
                    variant="primary"
                    className="welcome-pick primary h-9 px-3"
                    onClick={openProject}
                    disabled={projectOpening}
                  >
                    {projectOpening ? tr("正在选择…") : tr("打开文件夹")}
                  </Button>
                  <button
                    type="button"
                    className="link model-welcome-link min-h-9 px-2 text-sm text-accent"
                    data-testid="global-model-setup"
                    onClick={openModelManagement}
                  >
                    {tr("配置模型")}
                  </button>
                </div>
              </>
            )}
          </section>
        ) : (
          <div
            ref={sc}
            className="timeline min-h-0 min-w-0 flex-1 overflow-auto overscroll-contain [scrollbar-gutter:stable_both-edges] [overflow-anchor:none] [scrollbar-width:thin] [&::highlight(cba-thread-find)]:bg-warn-edge [&::highlight(cba-thread-find)]:text-primary"
            aria-label={tr("会话记录")}
            onScroll={(event) => onTimelineScroll(event.currentTarget)}
          >
            <div
              className="transcript mx-auto w-[min(100%,calc(var(--ui-reading-width)+var(--workbench-gutter)*2))] min-w-0 px-[var(--workbench-gutter)] pt-6 pb-5 [&_[data-conversation-find-row]]:block [&_[data-conversation-find-row]]:min-w-0 [&_[data-conversation-find-active=true]]:rounded-[4px] [&_[data-conversation-find-active=true]]:outline [&_[data-conversation-find-active=true]]:outline-offset-[3px] [&_[data-conversation-find-active=true]]:outline-focus [@media(max-width:750px)_and_(max-height:550px)]:[.review-on_&]:py-2"
              ref={content}
            >
              {v?.base?.compatibilityWarning && (
                <p role="status" className="mb-2 text-sm text-warn">
                  {translate("已跳过部分新版或损坏的历史记录，原始记录仍保留。", "Some newer or damaged historical records were skipped. Original records are preserved.", "已略過部分新版或損壞的歷史記錄，原始記錄仍保留。")}
                </p>
              )}
              {v?.base?.forkOrigin && (
                <div
                  className="read-badge mb-2 flex min-h-[30px] items-center gap-2 rounded-[9px] border border-solid border-subtle bg-surface px-2 py-1 text-xs leading-[18px] text-muted tabular-nums [&>span]:flex-1 [&>button]:whitespace-nowrap"
                  data-testid="fork-origin"
                >
                  <Icon n="branch" size={14} />
                  <span
                    title={`${v.base.forkOrigin.threadId} · ${v.base.forkOrigin.cutoff}`}
                  >
                    {translate("来自", "Forked from", "來自")}{" "}
                    {forkSourceTitle || tr("原会话")} ·{" "}
                    {translate(
                      "截至所选已结束轮",
                      "through the selected completed turn",
                      "截至所選已結束輪",
                    )}
                  </span>
                  {v.forkSourceUnavailable && (
                    <span role="status">
                      {translate(
                        "原会话已不可打开，分叉仍可独立使用。",
                        "Source unavailable; this fork remains independent.",
                        "原對話已無法開啟，分叉仍可獨立使用。",
                      )}
                    </span>
                  )}
                  {openForkSource && (
                    <button
                      type="button"
                      className="link rounded-control px-[5px] py-[3px] text-xs text-accent"
                      onClick={openForkSource}
                    >
                      {v.forkSourceUnavailable
                        ? translate(
                            "重试打开原会话",
                            "Retry opening source",
                            "重試開啟原對話",
                          )
                        : tr("打开原会话")}
                    </button>
                  )}
                </div>
              )}
              {older && (
                <button
                  className="link older mx-auto mb-4 block min-h-7 px-2 py-1 text-muted"
                  disabled={historyBusy}
                  data-testid="thread-history-more"
                  onClick={loadOlder}
                >
                  {historyBusy ? "正在读取…" : "查看更早的记录"}
                </button>
              )}
              {peerInboxHasMore && (
                <p className="fact py-1 text-xs text-muted tabular-nums">
                  {translate(
                    "仅显示最近 12 条协作留言；较早留言仍保留。",
                    "Showing the latest 12 collaboration messages; older messages remain retained.",
                    "僅顯示最近 12 則協作留言；較早留言仍保留。",
                  )}
                </p>
              )}
              {peerInbox
                .filter(
                  (item) =>
                    !history.some((existing) => existing.id === item.id) &&
                    !currentRows.some((existing) => existing.id === item.id),
                )
                .map((item) => (
                  <Message
                    key={item.id}
                    item={item}
                    onPeerThreadOpen={openPeerThread}
                    peerSourceTitle={
                      item.source_thread_id
                        ? peerTitles.get(item.source_thread_id)
                        : undefined
                    }
                  />
                ))}
              <ActivityRows
                items={activityItems}
                first={baseFirst}
                key={v?.key ?? "new"}
                activeTurnKey={
                  running && s.observedModel
                    ? JSON.stringify([
                        s.observedModel.session,
                        s.observedModel.turn,
                      ])
                    : undefined
                }
                render={(m, hideElapsed) => renderItem(m, m.id, hideElapsed)}
              />
              {(v?.editReadbackProblem ||
                editReadback ||
                (editPending && !edit)) && (
                <div
                  className="fact turn-status text-xs tabular-nums flex items-center gap-1 pt-2 pb-1 text-muted data-[state=failed]:flex-wrap data-[state=failed]:gap-x-2 data-[state=failed]:text-danger [&>p]:m-0"
                  data-testid="edit-readback"
                >
                  <p role="status">
                    {v?.editReadbackProblem ||
                      editReadback ||
                      editUnknownMessage()}
                  </p>
                  {editPending && checkPendingEdit && (
                    <button
                      type="button"
                      className="link rounded-control px-[5px] py-[3px] text-xs text-accent"
                      disabled={checkingEdit || waiting}
                      onClick={() => {
                        setCheckingEdit(true);
                        void checkPendingEdit()
                          .then(setEditReadback, () =>
                            setEditReadback(editUnknownMessage()),
                          )
                          .finally(() => setCheckingEdit(false));
                      }}
                    >
                      {translate(
                        "核对修改结果",
                        "Check edit result",
                        "核對修改結果",
                      )}
                    </button>
                  )}
                </div>
              )}
              {s.process && (
                <article className="message process preview my-3 min-w-0 border-0 p-0 text-muted">
                  <Rich text={s.process} />
                </article>
              )}
              {s.preview && (
                <div
                  data-conversation-find-row="preview"
                  data-find-surface="message"
                  data-conversation-find-active={
                    find.current === "preview" ? "true" : undefined
                  }
                >
                  <article className="message assistant preview my-5 min-w-0 border-0 p-0 text-primary">
                    <Rich text={s.preview} />
                  </article>
                </div>
              )}
              {activePhase && (
                <p
                  className="fact runtime-phase flex items-baseline gap-2 text-xs leading-[18px] text-muted [overflow-wrap:anywhere] before:mt-1.5 before:size-1.5 before:shrink-0 before:self-start before:rounded-full before:bg-accent forced-colors:before:bg-[CanvasText]"
                  role="status"
                  data-testid="runtime-status"
                >
                  <span>{activePhase}</span>
                </p>
              )}
              {state === "failed" && !error && (
                <div
                  className="fact turn-status text-xs tabular-nums flex items-center gap-1 pt-2 pb-1 text-muted data-[state=failed]:flex-wrap data-[state=failed]:gap-x-2 data-[state=failed]:text-danger [&>p]:m-0"
                  data-state="failed"
                >
                  <p role="status">
                    {composerCopy(failureHint(s.failureKind))}
                    {s.initialInput
                      ? composerCopy("再次发送前，先核对本轮已产生的改动。")
                      : ""}
                  </p>
                  {s.failureKind === "siwc_usage_limit" && <ManageSiwcUsage />}
                  {s.failureService ? (
                    <button
                      className="link rounded-control px-[5px] py-[3px] text-xs text-accent"
                      type="button"
                      onClick={() => repairModelService(s.failureService!)}
                    >
                      {composerCopy("检查此模型的接入")}
                    </button>
                  ) : null}
                  {!draft &&
                    !lockedHistory &&
                    s.failureKind === "skills" &&
                    recallSkillFollowUp && (
                      <button
                        className="link rounded-control px-[5px] py-[3px] text-xs text-accent"
                        type="button"
                        disabled={waiting || historyBusy}
                        onClick={() => {
                          if (recallSkillFollowUp())
                            input.current?.focus({ preventScroll: true });
                        }}
                      >
                        {composerCopy("将本轮技能指示放回草稿")}
                      </button>
                    )}
                  {!draft && !lockedHistory && s.initialInput && (
                    <button
                      className="link rounded-control px-[5px] py-[3px] text-xs text-accent"
                      type="button"
                      disabled={waiting || historyBusy}
                      data-testid="recall-failed-input"
                      onClick={() => {
                        if (s.initialInput && recallFailedInput(s.initialInput))
                          input.current?.focus({ preventScroll: true });
                      }}
                    >
                      {composerCopy("将本轮首条输入放回草稿")}
                    </button>
                  )}
                </div>
              )}
              {s.outcome === "已停止" && (
                <p
                  className="fact turn-status text-xs tabular-nums flex items-center gap-1 pt-2 pb-1 text-muted data-[state=failed]:flex-wrap data-[state=failed]:gap-x-2 data-[state=failed]:text-danger [&>p]:m-0"
                  data-state="stopped"
                  aria-live="polite"
                >
                  {tr("已停止")}
                </p>
              )}
              {s.outcome === "当前没有可压缩的内容" && (
                <p
                  className="fact turn-status text-xs tabular-nums flex items-center gap-1 pt-2 pb-1 text-muted data-[state=failed]:flex-wrap data-[state=failed]:gap-x-2 data-[state=failed]:text-danger [&>p]:m-0"
                  role="status"
                >
                  {composerCopy(s.outcome)}
                </p>
              )}
              {!count && readOnly && (
                <p className="minor text-xs text-muted">
                  {historyBusy ? tr("正在读取会话…") : "尚无可显示的消息。"}
                </p>
              )}
            </div>
          </div>
        )}
        {project && (
          <div
            className="composer-wrap m-0 flex max-h-[65%] shrink-0 overflow-hidden px-[var(--workbench-gutter)] pt-2 pb-[var(--dock-bottom)] [scrollbar-width:thin] [scrollbar-gutter:stable_both-edges] [@media(max-width:750px)]:[[data-find-open=true]_&]:max-h-[min(63%,calc(100%_-_80px))] [@media(max-width:750px)_and_(max-height:550px)]:[.review-on_&]:pt-1"
            data-phase={state}
          >
            <div className="composer-inner mx-auto flex w-[min(100%,var(--ui-reading-width))] min-h-0 min-w-0 flex-col">
              <div className="composer-context min-h-0 shrink overflow-y-auto overscroll-contain [scrollbar-width:thin] empty:hidden">
                {archiveFailure && (
                  <div
                    className="inline-error scoped-archive-feedback mb-2 rounded-control bg-danger-tint px-2.5 py-2 text-xs text-danger wrap-anywhere flex items-center gap-1.5 [&>span]:flex-1 [&>span]:min-w-0 [&_.ib]:size-6"
                    role="alert"
                    data-testid="archive-lock-conflict"
                  >
                    <span>{archiveFailure.text}</span>
                    <IB
                      n="close"
                      label={tr("关闭归档提示")}
                      onClick={dismissArchiveFailure}
                    />
                  </div>
                )}
                {lockedHistory && (
                  <div
                    className="read-badge archived-badge mb-2 flex min-h-[30px] items-center gap-2 rounded-[9px] border border-solid border-control border-l-2 bg-surface px-2 py-1 text-xs leading-[18px] text-muted tabular-nums [&>span]:flex-1 [&>button]:whitespace-nowrap [&_span]:leading-[1.4]"
                    data-testid="archived-readonly"
                    role="status"
                  >
                    <Icon n="lock" size={14} />
                    <span>
                      {archived
                        ? "已归档 · 只读。草稿仍保留，恢复会话后才能继续。"
                        : "归档状态不可用 · 只读。草稿仍保留，请刷新或检查会话状态。"}
                    </span>
                    {archived && restoreArchive && (
                      <button
                        type="button"
                        className="link rounded-control px-[5px] py-[3px] text-xs text-accent"
                        onClick={restoreArchive}
                      >
                        {tr("恢复会话")}
                      </button>
                    )}
                  </div>
                )}
                {!lockedHistory && waitingInputCount > 0 && (
                  <div
                    className="compose-receipt px-2.5 py-1.5 text-xs text-muted [&_.link]:ms-2.5"
                    role="status"
                  >
                    {running
                      ? translate(
                          `${waitingInputCount} 条输入等待记录回执`,
                          `Awaiting a record receipt for ${waitingInputCount} input(s)`,
                          `${waitingInputCount} 則輸入正在等候記錄回執`,
                        )
                      : composerCopy(
                          "尚有未确认输入；请核对历史，取回不会自动发送。",
                        )}
                    {!running && (
                      <button
                        type="button"
                        className="link rounded-control px-[5px] py-[3px] text-xs text-accent"
                        disabled={!recoverPending}
                        onClick={recoverPending}
                      >
                        {composerCopy("取回未确认输入")}
                      </button>
                    )}
                  </div>
                )}
                {!lockedHistory && !!queue.length && (
                  <section
                    aria-label={tr("待发消息")}
                    className="queued mb-2 rounded-[10px] border border-solid border-subtle bg-surface px-2 py-[3px] text-xs text-muted only:mx-2.5 only:mb-0 only:rounded-t-[13px] only:rounded-b-none only:border-b-0"
                  >
                    <ol
                      className={cn(
                        "m-0 list-none p-0",
                        showAllQueued &&
                          "queued-expanded max-h-[min(174px,30vh)] overflow-y-auto overscroll-contain",
                      )}
                    >
                      {queue
                        .filter(
                          (q, i) =>
                            showAllQueued || i < 3 || q.id === queueClaim?.id,
                        )
                        .map((q) => {
                          const i = queue.indexOf(q);
                          const claimed = q.id === queueClaim?.id;
                          return (
                            <li
                              key={q.id}
                              data-testid="queued-item"
                              className="grid min-h-[29px] grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-[7px] [&+li]:border-t [&+li]:border-solid [&+li]:border-subtle"
                            >
                              <span className="queued-label min-w-0 truncate rounded-[4px] px-1 text-[11px] leading-[17px] text-muted">
                                {claimed
                                  ? queueClaim?.uncertain
                                    ? translate(
                                        "投递待核对",
                                        "Delivery unconfirmed",
                                        "投遞待核對",
                                      )
                                    : translate(
                                        "等待插话回执",
                                        "Awaiting steer receipt",
                                        "等待插話回執",
                                      )
                                  : tr("待发")}
                              </span>
                              <span
                                className="queued-text min-w-0 truncate text-sm text-primary"
                                title={
                                  decodeBrowserAnnotations(q.text)?.text ??
                                  q.text
                                }
                              >
                                {decodeBrowserAnnotations(q.text)
                                  ? `${decodeBrowserAnnotations(q.text)!.text} · ${decodeBrowserAnnotations(q.text)!.annotations.length} ${translate("条注释", "annotation(s)", "條註解")}`
                                  : q.text}
                                {!!q.images?.length && (
                                  <small>
                                    {translate(
                                      ` · ${q.images.length} 张图片`,
                                      ` · ${q.images.length} image(s)`,
                                      ` · ${q.images.length} 張圖片`,
                                    )}
                                    {q.imagesUnavailable
                                      ? translate(
                                          " · 请取回并重新选择原图",
                                          " · Restore and select the images again",
                                          " · 請取回並重新選擇原圖",
                                        )
                                      : ""}
                                  </small>
                                )}
                              </span>
                              <div className="queued-actions flex items-center gap-0.5">
                                {claimed && queueClaim?.uncertain && (
                                  <Button
                                    variant="ghost"
                                    size="sm"
                                    type="button"
                                    className="link queued-next h-[26px] min-w-[26px] px-[5px] text-accent leading-[1.25]"
                                    data-testid="queue-reconcile"
                                    disabled={queueBusy || waiting}
                                    onClick={reconcileQueued}
                                  >
                                    {translate(
                                      "核对投递",
                                      "Check delivery",
                                      "核對投遞",
                                    )}
                                  </Button>
                                )}
                                {!queueClaim &&
                                  canPromoteQueued &&
                                  s.status === "running" &&
                                  s.taskKind === "regular" &&
                                  !s.stopping &&
                                  q.kind === "text" && (
                                    <Button
                                      variant="ghost"
                                      size="sm"
                                      type="button"
                                      className="link queued-next h-[26px] min-w-[26px] px-[5px] text-accent leading-[1.25]"
                                      data-testid="queue-promote"
                                      disabled={queueBusy || waiting}
                                      onClick={() => promoteQueued(q.id)}
                                    >
                                      {translate(
                                        "转为插话",
                                        "Steer this turn",
                                        "轉為插話",
                                      )}
                                    </Button>
                                  )}
                                {i === 0 && !running && !queueClaim && (
                                  <Button
                                    variant="ghost"
                                    size="sm"
                                    type="button"
                                    className="link queued-next h-[26px] min-w-[26px] px-[5px] text-accent leading-[1.25]"
                                    data-testid="queue-next"
                                    disabled={
                                      queueBusy ||
                                      waiting ||
                                      (!s.thread && !v?.tid)
                                    }
                                    onClick={startQueue}
                                  >
                                    {tr("发送下一条")}
                                  </Button>
                                )}
                                {!!q.images?.length && (
                                  <IconButton
                                    variant="ghost"
                                    size="sm"
                                    type="button"
                                    className="link size-[26px] leading-[1.25] text-muted hover:text-primary"
                                    data-testid="queue-restore"
                                    disabled={queueBusy || claimed || waiting}
                                    onClick={() => restoreQueued(q.id)}
                                    title={translate(
                                      "取回到输入框",
                                      "Restore to composer",
                                      "取回到輸入框",
                                    )}
                                    aria-label={translate(
                                      "取回到输入框",
                                      "Restore to composer",
                                      "取回到輸入框",
                                    )}
                                  >
                                    <Pencil size={14} aria-hidden="true" />
                                  </IconButton>
                                )}
                                <IconButton
                                  type="button"
                                  size="sm"
                                  className="size-[26px] leading-[1.25] text-muted hover:text-primary"
                                  disabled={queueBusy || claimed}
                                  aria-label={removeQueuedLabel(i + 1)}
                                  title={removeQueuedLabel(i + 1)}
                                  onClick={() => unqueue(q.id)}
                                >
                                  <X size={14} aria-hidden="true" />
                                </IconButton>
                              </div>
                            </li>
                          );
                        })}
                    </ol>
                    {queue.length > 3 && (
                      <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        className="link queued-preview-toggle mx-1 my-0.5 h-auto px-[5px] py-[3px] text-accent"
                        aria-expanded={showAllQueued}
                        onClick={() => setShowAllQueued((old) => !old)}
                      >
                        {showAllQueued
                          ? translate(
                              "收起待发消息",
                              "Show fewer queued messages",
                              "收起待傳送訊息",
                            )
                          : translate(
                              "显示全部待发消息",
                              "Show all queued messages",
                              "顯示所有待傳送訊息",
                            )}
                      </Button>
                    )}
                  </section>
                )}
                {error && (
                  <div
                    className="inline-error workbench-error mb-2 flex flex-wrap items-baseline gap-x-2 gap-y-1 rounded-[9px] border border-solid border-danger/30 bg-danger-tint px-2.5 py-2 text-xs text-danger [overflow-wrap:anywhere] [&>b]:flex-none [&>span]:max-h-[5em] [&>span]:flex-[1_1_180px] [&>span]:overflow-auto"
                    role="alert"
                  >
                    <b>
                      {state === "closed"
                        ? composerCopy("连接已断开")
                        : composerCopy("未能完成操作")}
                    </b>
                    <span>{error}</span>
                    {v?.modelSetupFailure && (
                      <button
                        type="button"
                        className="link rounded-control px-[5px] py-[3px] text-xs text-accent"
                        data-testid="model-setup-error-action"
                        onClick={openModelManagement}
                      >
                        {tr("管理模型与接入")}
                      </button>
                    )}
                  </div>
                )}
                {s.peerWorkspaceApprovals?.map((request) => (
                  <PeerWorkspaceApproval
                    key={request.requestId}
                    request={request}
                    decide={async (id, approve) => {
                      if (!v?.sid) throw Error("session_not_active");
                      await decidePeerWorkspace(v.sid, id, approve);
                    }}
                  />
                ))}
                {s.asks.map((a) => (
                  <Ask
                    key={a.request_id}
                    a={a}
                    disabled={approving.includes(a.request_id)}
                    answer={(d) => void answer(a.request_id, d)}
                  />
                ))}
              </div>
              <div
                className={`composer-lock-wrap relative shrink-0${
                  readOnly && !lockedHistory && v?.writerConflict
                    ? " is-occupied"
                    : ""
                }`}
              >
                <form
                  className="composer composer-surface @container/compose-width flex shrink-0 flex-col gap-1.5 rounded-[22px] border border-solid border-subtle bg-workbench-conversation px-3 pt-2.5 pb-2 shadow-composer max-[600px]:rounded-[18px] [&:has(textarea:focus-visible)]:border-control data-[image-drag=true]:outline-2 data-[image-drag=true]:outline-offset-2 data-[image-drag=true]:outline-focus [.is-occupied_&]:pointer-events-none [.is-occupied_&]:select-none [.is-occupied_&]:grayscale-[0.3] [.is-occupied_&]:opacity-[0.22]"
                  aria-hidden={
                    readOnly && !lockedHistory && v?.writerConflict
                      ? true
                      : undefined
                  }
                  data-image-drag={imageDrag || undefined}
                  onDragOver={(event) => {
                    if (!event.dataTransfer.types.includes("Files")) return;
                    event.preventDefault();
                    event.dataTransfer.dropEffect = imageInputDisabled
                      ? "none"
                      : "copy";
                    setImageDrag(!imageInputDisabled);
                  }}
                  onDragLeave={(event) => {
                    if (
                      !event.currentTarget.contains(event.relatedTarget as Node)
                    )
                      setImageDrag(false);
                  }}
                  onDrop={(event) => {
                    if (!event.dataTransfer.types.includes("Files")) return;
                    event.preventDefault();
                    setImageDrag(false);
                    if (!imageInputDisabled)
                      void addImages(Array.from(event.dataTransfer.files));
                  }}
                  onSubmit={(e) => {
                    e.preventDefault();
                    send();
                  }}
                >
                  <BrowserAnnotationAttachment
                    rows={annotationRows}
                    disabled={waiting || annotationBusy || annotationEditing}
                    edit={(row) => editAnnotation?.(row)}
                    remove={(row) => removeAnnotation?.(row)}
                    detach={() => detachAnnotations?.()}
                  />
                  {annotationRows.length > 5 && (
                    <p
                      className="image-note mx-4 mt-2 mb-0 text-xs leading-[1.5] text-muted [@media(max-width:750px)]:mx-3"
                      role="alert"
                    >
                      {translate(
                        "每次最多发送 5 条批注，请移除部分批注后重试。",
                        "Send up to 5 annotations at a time. Remove some annotations first.",
                        "每次最多傳送 5 條批註，請移除部分批註後重試。",
                      )}
                    </p>
                  )}
                  {annotationRows.some((row) => !!row.draft.image) &&
                    (coldImageUnsupported ||
                      imageRows.length >= MAX_DRAFT_IMAGES) && (
                      <p
                        className="image-note mx-4 mt-2 mb-0 text-xs leading-[1.5] text-muted [@media(max-width:750px)]:mx-3"
                        role="alert"
                      >
                        {translate(
                          "批注截图需要一个图片附件名额及支持图片的模型。请调整图片或模型后发送。",
                          "Annotation screenshots need one image attachment slot and a model that supports images.",
                          "批註截圖需要一個圖片附件名額及支援圖片的模型。請調整圖片或模型後傳送。",
                        )}
                      </p>
                    )}
                  <ImageDraftStrip
                    rows={imageRows}
                    remove={(id) => {
                      removeImage(id);
                      input.current?.focus({ preventScroll: true });
                    }}
                    disabled={waiting}
                  />
                  {imageRows.length > 0 && coldImageUnsupported && (
                    <p
                      className="image-note mx-4 mt-2 mb-0 text-xs leading-[1.5] text-muted [@media(max-width:750px)]:mx-3"
                      role="status"
                    >
                      {translate(
                        "此模型尚未支持用户图片。请选择支持图片的模型，或移除图片后发送文字。",
                        "User images are not supported by this model. Choose a supported model, or remove images to send text.",
                        "此模型尚未支援使用者圖片。請選擇支援圖片的模型，或移除圖片後傳送文字。",
                      )}
                    </p>
                  )}
                  <span className="desktop-sr-only sr-only" id="compose-hint">
                    {sendHint}
                  </span>
                  <Textarea
                    className="block min-h-8 w-full max-h-[min(140px,22dvh)] resize-none overflow-auto rounded-none border-0 bg-transparent px-2 py-1 text-[15px] leading-6 text-primary placeholder:text-muted placeholder:opacity-100 focus-visible:ring-0 focus-visible:ring-offset-0 focus-visible:outline-none [field-sizing:content]"
                    aria-label={tr("消息")}
                    data-testid="composer-input"
                    ref={input}
                    rows={1}
                    aria-describedby="compose-hint"
                    title={sendHint}
                    disabled={!project || lockedHistory}
                    placeholder={
                      project
                        ? lockedHistory
                          ? tr("当前会话仅可阅读")
                          : running
                            ? followUp === "queue"
                              ? tr("添加待发消息…")
                              : tr("添加本轮指示…")
                            : tr("向 Clew 描述任务…")
                        : tr("先打开一个本地项目…")
                    }
                    value={draft}
                    onPaste={(event) => {
                      const files = Array.from(
                        event.clipboardData.items,
                      ).flatMap((item) =>
                        item.kind === "file" && item.type.startsWith("image/")
                          ? [item.getAsFile()].filter(
                              (file): file is File => !!file,
                            )
                          : [],
                      );
                      if (!files.length) return; // Preserve native pure-text paste and IME behavior.
                      const text = event.clipboardData.getData("text/plain");
                      if (!text) event.preventDefault();
                      if (!imageInputDisabled) void addImages(files);
                    }}
                    onInput={(e) => {
                      const range = inputRange.current;
                      inputRange.current = undefined;
                      change(e.currentTarget.value, {
                        range,
                        caret: e.currentTarget.selectionStart,
                      });
                    }}
                    onCompositionStart={() => {
                      composing.current = true;
                    }}
                    onCompositionEnd={() => {
                      composing.current = false;
                    }}
                    onFocus={() => setEditorFocused(true)}
                    onBlur={() => {
                      setEditorFocused(false);
                      composing.current = false;
                    }}
                    onKeyDown={(e) => {
                      const editor = e.currentTarget;
                      if (
                        !e.defaultPrevented &&
                        !composing.current &&
                        !e.nativeEvent.isComposing &&
                        !e.altKey &&
                        !e.ctrlKey &&
                        !e.metaKey &&
                        !e.shiftKey &&
                        editor.selectionStart === editor.selectionEnd
                      ) {
                        const caret = editor.selectionStart;
                        const selected = draftSkills.find((binding) =>
                          e.key === "Backspace"
                            ? binding.start < caret && caret <= binding.end
                            : e.key === "Delete" &&
                              binding.start <= caret &&
                              caret < binding.end,
                        );
                        if (selected) {
                          e.preventDefault();
                          change(
                            draft.slice(0, selected.start) +
                              draft.slice(selected.end),
                            { range: selected },
                          );
                          requestAnimationFrame(() =>
                            editor.setSelectionRange(
                              selected.start,
                              selected.start,
                            ),
                          );
                          return;
                        }
                      }
                      if (
                        !e.defaultPrevented &&
                        !composing.current &&
                        submitsComposer(
                          e.nativeEvent,
                          sendKey,
                          mac,
                          e.currentTarget.value,
                        )
                      ) {
                        e.preventDefault();
                        send();
                      }
                    }}
                  />
                  {project &&
                    !lockedHistory &&
                    editorFocused &&
                    !drawerOpen &&
                    !workspaceExpanded &&
                    !!candidates.length && (
                      <SlashCandidates
                        commands={candidates}
                        inputRef={input}
                        composing={composing}
                        onPick={(name) => {
                          change(name);
                          dismissSlash(name);
                          input.current?.focus();
                        }}
                        onDismiss={() => dismissSlash(draft)}
                      />
                    )}
                  {project && !lockedHistory && (
                    <InlineReferences
                      key={"files:" + (v?.key || project.id)}
                      projectId={project.id}
                      sessionId={hasOwner ? v?.sid : undefined}
                      inputRef={input}
                      draft={draft}
                      onChange={(text, range) => change(text, { range })}
                    />
                  )}
                  {project && !lockedHistory && (
                    <InlineSkills
                      key={"skills:" + (v?.key || project.id)}
                      projectId={project.id}
                      inputRef={input}
                      draft={draft}
                      bindings={draftSkills}
                      onPick={(range, skill) => {
                        if (draftSkills.length >= MAX_DRAFT_SKILLS) {
                          showErr(composerCopy("此草稿已达到技能引用上限。"));
                          return false;
                        }
                        const token = "$" + skill.name;
                        const tail = draft.slice(range.end);
                        const separator = /^\s/u.test(tail) ? "" : " ";
                        change(
                          draft.slice(0, range.start) +
                            token +
                            separator +
                            tail,
                          {
                            range,
                            skill: {
                              ...skill,
                              start: range.start,
                              end: range.start + token.length,
                            },
                          },
                        );
                        return true;
                      }}
                    />
                  )}
                  <ComposerToolbar
                    key={project.id}
                    project={project}
                    projects={composerProjects}
                    sharedSettings={composerSettings}
                    staleReasoningRequest={
                      hasOwner && s.failureKind === "reasoning_selection_stale"
                        ? `${s.thread}:${s.initialInput ?? "local"}`
                        : undefined
                    }
                    showContext={showContext}
                    onManageModels={openModelManagement}
                    onModelSetupState={setSetupNeeded}
                    onColdModel={setColdProjection}
                    contextMeasurement={
                      hasOwner &&
                      s.contextMeasurement &&
                      s.contextMeasurement.thread === s.thread &&
                      (!v?.tid || v.tid === s.contextMeasurement.thread)
                        ? s.contextMeasurement
                        : undefined
                    }
                    fresh={!v?.tid && !s.thread && empty}
                    locked={lockedHistory}
                    connected={hasOwner}
                    activeModel={
                      hasOwner &&
                      s.observedModel?.thread === s.thread &&
                      (!v?.tid || v.tid === s.observedModel?.thread)
                        ? (s.observedModel?.value ?? undefined)
                        : undefined
                    }
                    waiting={waiting || historyBusy}
                    opening={projectOpening}
                    workingModel={
                      hasOwner
                        ? v?.workingModel
                        : v?.tid
                          ? (v?.base?.workingModel ?? undefined)
                          : workbenchModel
                    }
                    running={running}
                    selectModel={chooseWorkingModel}
                    permissionMode={
                      (permissionThread ? undefined : draftPermission) ??
                      permission?.mode
                    }
                    permissionThread={!!permissionThread}
                    permissionLive={!!permissionSession}
                    permissionAutoAvailable={
                      (permission as PermissionState | undefined)?.autoAvailable
                    }
                    permissionPending={s.asks.length > 0}
                    permissionReadFailed={
                      !!permissionKey &&
                      permissionRead?.key === permissionKey &&
                      !permission
                    }
                    retryPermission={() => retryPermission((n) => n + 1)}
                    choosePermission={(mode) =>
                      choosePermission(mode, permission)
                    }
                    onProject={chooseComposerProject}
                    onOpenProject={openComposerProject}
                    onSkills={() =>
                      openSkills(
                        !running && !waiting && !historyBusy && !lockedHistory
                          ? beginReference()
                          : undefined,
                      )
                    }
                    onImages={() => {
                      const editor = input.current;
                      void pickImages().finally(() => {
                        if (
                          editor?.isConnected &&
                          document.activeElement === document.body
                        )
                          editor.focus({ preventScroll: true });
                      });
                    }}
                    imagesDisabled={imageInputDisabled || imageRows.length >= 4}
                    beginReference={beginReference}
                    onReferenceError={showErr}
                    resumeTyping={() =>
                      input.current?.focus({ preventScroll: true })
                    }
                    phase={
                      waiting && !hasOwner && !running ? (
                        <span className="compose-phase" role="status">
                          {tr("正在准备会话")}
                        </span>
                      ) : null
                    }
                    actions={
                      <>
                        {showStop && !primaryStops && (
                          <IconButton
                            variant="secondary"
                            data-testid="stop"
                            className="round stop size-8 rounded-full"
                            title={tr("停止")}
                            aria-label={tr("停止")}
                            type="button"
                            disabled={!canStop}
                            onClick={stop}
                          >
                            <Square size={14} aria-hidden="true" />
                          </IconButton>
                        )}
                        <IconButton
                          variant="primary"
                          className={cn(
                            "round send size-8 rounded-full disabled:bg-message disabled:text-muted disabled:opacity-80",
                            primaryStops && "stop",
                          )}
                          type={primaryStops ? "button" : "submit"}
                          data-testid={primaryStops ? "stop" : "send"}
                          aria-label={primaryStops ? tr("停止") : sendLabel}
                          title={primaryStops ? tr("停止") : sendLabel}
                          disabled={
                            primaryStops
                              ? !canStop
                              : !canSubmit && !usageCommand
                          }
                          onClick={primaryStops ? stop : undefined}
                        >
                          {primaryStops ? (
                            <Square size={14} aria-hidden="true" />
                          ) : (
                            <ArrowUp size={18} aria-hidden="true" />
                          )}
                        </IconButton>
                      </>
                    }
                  />
                </form>
                {readOnly && !lockedHistory && v?.writerConflict && (
                  <div
                    className="composer-occupied-mask absolute inset-0 z-sticky flex items-center rounded-composer border border-solid border-workbench-rule bg-surface/90 px-[18px] py-3.5 backdrop-blur-[4px]"
                    role="alert"
                    data-testid="writer-conflict"
                  >
                    <div className="composer-occupied-body flex w-full flex-wrap items-center justify-between gap-x-4 gap-y-3">
                      <div className="composer-occupied-title inline-flex items-center gap-2 text-sm leading-[18px] text-workbench-text [&>svg]:shrink-0 [&>svg]:text-workbench-icon">
                        <Lock size={15} aria-hidden="true" />
                        <strong>
                          {translate(
                            "当前会话正由另一个客户端占用",
                            "This conversation is currently in use by another client",
                            "目前對話正由另一個用戶端佔用",
                          )}
                        </strong>
                        {!!draft.trim() && (
                          <span className="composer-occupied-draft text-xs font-normal text-workbench-muted">
                            · {composerCopy("未发草稿仍在。")}
                          </span>
                        )}
                      </div>
                      <div className="composer-occupied-actions ms-auto inline-flex items-center gap-2">
                        {onRefreshOccupied && (
                          <Button
                            type="button"
                            variant="ghost"
                            size="sm"
                            className="ghost h-auto px-3 py-1.5 whitespace-nowrap"
                            data-testid="occupied-refresh"
                            onClick={onRefreshOccupied}
                          >
                            {translate(
                              "刷新状态",
                              "Refresh status",
                              "重新整理狀態",
                            )}
                          </Button>
                        )}
                        {onForkOccupied && (
                          <Button
                            type="button"
                            variant="primary"
                            size="sm"
                            className="primary h-auto gap-[5px] px-3 py-1.5"
                            data-testid="occupied-fork"
                            onClick={onForkOccupied}
                          >
                            <GitBranch size={14} aria-hidden="true" />
                            <span>
                              {translate(
                                "从此聊天分叉对话",
                                "Fork from this conversation",
                                "從此聊天分叉對話",
                              )}
                            </span>
                          </Button>
                        )}
                      </div>
                    </div>
                  </div>
                )}
              </div>
            </div>
          </div>
        )}
      </div>
      {agentsOpen && project && parentThread && (
        <ChildRecords
          key={JSON.stringify([project.id, parentThread])}
          pid={project.id}
          parent={parentThread}
          catalog={childCatalog}
          sessionId={hasOwner ? v?.sid : undefined}
          close={closeAgents}
        />
      )}
    </main>
  );
}
