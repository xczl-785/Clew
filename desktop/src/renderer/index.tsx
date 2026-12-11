import { peerTranscriptLinks } from "./peer-transcript";
import { PeerDestination } from "./parts";
import { windowsPathSpelling } from "../path-spelling";
import { PeerWorkspaceApproval } from "./PeerWorkspaceApproval.tsx";
import { canClaimPeerThread } from "./peer-thread-admission.ts";
import { commandHistory } from "./command-activity";
import { ForkDialog } from "./ConversationFork";
import {
  EditSentMessage,
  editInputFailure,
  editNotCommittedMessage,
  editUnknownMessage,
} from "./EditSentMessage";
import { latestEditableInput } from "./edit-input-target";
import { positiveSequence, sameEditInput } from "../edit-input-facts";
import { ConversationTitle } from "./ConversationTitle";
import { MAX_DRAFT_IMAGES, type ImageDraftRow } from "./image-drafts";
import { useImageDraftOwner, type ImageDraftSource } from "./image-draft-owner";
import { AnnotationDraftOwner, annotationDraftGuard, type AnnotationDraftRow, type AnnotationSubmission } from "./annotation-draft-owner";
import { BrowserAnnotationAttachment } from "./BrowserAnnotationAttachment";
import { annotationImage, encodeBrowserAnnotations, decodeBrowserAnnotations } from "./browser-annotation-delivery";
import { HistoryImages, ImageDraftStrip, imageError } from "./ImageAttachments";
import {
  toastNotice,
  dismissToastNotice,
  scheduleToastDismissal,
  type ToastNotice,
} from "./toast-notice";
import { composerCopy } from "./composer-copy";
import { ActivityRows } from "./ActivityRows";
import { SessionSearch } from "./SessionSearch";
import { applyLanguage, tr, translate, useLanguage } from "./i18n";
import React, {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { createRoot } from "react-dom/client";
import type {
  Project,
  History,
  Session,
  Settings,
  ShellUI,
  Decision,
  DraftPermission,
  EditInputAnchor,
  EditInputCommit,
  EditInputReceipt,
  PendingSentEdit,
  PermissionMode,
  PermissionState,
  NotificationTarget,
  WorkingModel,
  WorkingReasoning,
  BrowserControlStatus,
  DesktopDisplayNotice,
} from "../shared";
import { Ask, Dialog, IB, Icon, Mark, Message, Rich } from "./parts";
import { copyFromGesture } from "./rich";
import { Divider } from "./resize";
import { useDrawerFocus } from "./drawer-focus";
import {
  ProjectRemoveDialog,
  RenameDialog,
  WorkbenchNav,
  type ThreadAction,
} from "./WorkbenchNav";
import {
  ChildRecords,
  InlineReferences,
  SkillsCatalog,
  useChildCatalog,
} from "./Extensions";
import { ComposerToolbar } from "./ComposerToolbar";
import { ModelManagement } from "./ModelManagement";
import { SettingsArchives } from "./SettingsArchives";
import { McpSettingsPane } from "./McpSettingsPane";
import {
  codeFont,
  sendKeyLabel,
  submitsComposer,
  uiFont,
  type FollowUp,
  type SendKey,
} from "../desktop-preferences";
import {
  SettingsPane,
  type SettingsPermissionMode,
  type SettingsSection,
} from "./SettingsPane";
import { errText } from "./review";
import { RightWorkspace, useRightWorkspace } from "./RightWorkspace";
import { useWorkbenchDisplay } from "./workbench-display";
import { BrowserControlBar } from "./BrowserPreview";
import {
  presentWorkspaceRequest,
  type WorkspacePresentationReply,
} from "./workspace-presentation";
import type { TurnReview } from "./TurnReview";
import { ConversationFindBar } from "./conversation-find";
import { useTranscriptViewport } from "./transcript-viewport";
import { UsagePanel } from "./UsagePanel";
import { ManageSiwcUsage } from "./rich";
import { Epochs } from "./thread-catalog";
import { useActiveThreadCatalog } from "./active-thread-catalog";
import { createShellUIPersistence } from "./shell-ui-persistence";
import { createDeliveryCoordinator } from "./delivery-coordinator";
import {
  frame,
  runtimeStatusLabel,
  stopAccepted,
  live,
  onBadge,
  put,
  subscribe,
  forget,
  historyItem,
  mergeMessageActions,
  dispatchPolicy,
  failureHint,
  type Item,
  type Live,
  liveTranscript,
  mergePeerTranscript,
  previewSteer,
  removePendingSteer,
} from "./session";
import { checkedLastView } from "../continuity";
import {
  draftEdit,
  draftSkillReferences,
  editDraftSkills,
  MAX_DRAFT_SKILLS,
  type DraftRange,
  type DraftSkill,
  clearDraftSkills,
} from "../draft-skills";
import { InlineSkills } from "./InlineSkills";
import {
  assignQueueIds,
  claimQueueSteer,
  queueItems,
  armAnnotationQueue,
  queueSteerAfterRestart,
  sameQueueSteer,
  settleQueueSteer,
  withQueue,
  type DesktopQueueItem,
  reserveInput,
  recoverDelivery,
  recoverAfterRestart,
  cancelledSteer,
} from "./composer-delivery";
import { localCommand, commandCandidates } from "./local-commands";
import { SlashCandidates } from "./SlashCandidates";
import "./style.css";
import "./workspace-polish.css";
import "./desktop-preferences.css";
import "./windows-chrome";

const api = window.clew;
const rightViewport = "(max-width: 750px)";
const isRightNarrow = () => window.matchMedia(rightViewport).matches;
const subscribeRightViewport = (notify: () => void) => {
  const media = window.matchMedia(rightViewport);
  media.addEventListener("change", notify);
  return () => media.removeEventListener("change", notify);
};

type DraftChange = { range?: DraftRange; caret?: number; skill?: DraftSkill };
type QueuedDraft = {
  text: string;
  skills?: DraftSkill[];
  kind?: "text" | "compact";
};
function withDraft(
  state: ShellUI,
  key: string,
  text: string,
  skills?: DraftSkill[],
) {
  const drafts = { ...state.drafts };
  const draftSkills = { ...state.draftSkills };
  if (text) drafts[key] = text;
  else delete drafts[key];
  if (text && skills?.length) draftSkills[key] = skills;
  else delete draftSkills[key];
  return { ...state, drafts, draftSkills };
}
type View = {
  key: string;
  pid: string;
  tid?: string;
  sid?: string;
  label?: string;
  base?: History;
  archiveState?: "active" | "archived" | "unavailable";
  writerConflict?: boolean;
  forkSourceUnavailable?: boolean;
  editHistoryBefore?: number;
  editReadbackProblem?: string;
  /** Accepted selection of this active writer; not persisted by the desktop. */
  workingModel?: WorkingModel;
  draftPermission?: DraftPermission;
  permissionRevision?: number;
  busy?: boolean;
  modelSetupFailure?: boolean;
  error?: string;
};
type ArchiveFailure = {
  projectId: string;
  threadId: string;
  writer: boolean;
  text: string;
};
const isWriterConflict = (code: string) =>
  /\bthread_(?:already_)?active\b/.test(code);
const missingModelSetup = (value: string) =>
  /\b(?:model_unavailable|model_credentials_unavailable|model_settings_unavailable|settings_unavailable|config_unavailable)\b/.test(
    value,
  );
const apiError = (e: unknown) => {
  const s = errText(e);
  if (
    /model_images_unsupported|user_images_unsupported|user_image_model_unsupported|image_capability/.test(
      s,
    )
  )
    return translate(
      "此模型尚未支持用户图片。请切换模型，或移除图片后发送文字。",
      "User images are not supported by this model. Switch models, or remove images to send text.",
      "此模型尚未支援使用者圖片。請切換模型，或移除圖片後傳送文字。",
    );
  if (s === "turn_image_budget_exceeded")
    return translate(
      "本轮图片已达到上限（4 张 / 2 MiB）。这条消息已保留，可排到下一轮发送。",
      "This turn has reached its image limit (4 images / 2 MiB). Your message is preserved and can be queued for the next turn.",
      "本輪圖片已達上限（4 張 / 2 MiB）。這則訊息已保留，可排到下一輪傳送。",
    );
  if (s === "pending_input_capacity")
    return composerCopy("此会话有过多尚未确认的输入，请等待回执。");
  if (/\bmodel_unavailable\b/.test(s))
    return composerCopy(
      "未能为这次会话准备可用模型。草稿仍在，请在输入栏选择模型，或核对接入。",
    );
  if (missingModelSetup(s))
    return composerCopy(
      "未能为这次会话准备可用模型。草稿仍在，请核对模型和接入。",
    );
  if (/thread_archived/.test(s)) return "此会话已归档。恢复后才能继续。";
  if (/invalid_archive_state/.test(s))
    return "无法验证归档状态，已保留会话为只读。";
  if (/project_has_running_terminals/.test(s))
    return translate(
      "此项目仍有运行中的终端。请先从相关会话关闭终端，再移除项目。",
      "Close the project's running terminals before removing the project.",
      "此專案仍有執行中的終端機。請先關閉相關終端機，再移除專案。",
    );
  if (/project_has_open_sessions?/.test(s))
    return "该项目有已打开或正在连接的会话。请先切回相关会话，在左侧该会话的「…」菜单释放后再移除。";
  if (/project_removal_in_progress/.test(s)) return "正在移除项目，请稍候。";
  if (/\b(?:skill_selection_unavailable|invalid_skill_selection)\b/.test(s))
    return composerCopy("所选技能已不可用。草稿仍在，请删除原引用后重新选择。");
  if (/\bskill_catalog_unavailable\b/.test(s))
    return composerCopy("暂时无法校验所选技能。草稿仍在，请稍后重试。");
  if (/\b(?:invalid_model_profile|model_profile_unavailable)\b/.test(s))
    return "选择的模型配置已无法打开。草稿仍在，请在「模型配置」里重新选择或使用共享默认。";
  if (isWriterConflict(s))
    return "无法执行：该会话正在其他地方使用中。若在本应用内打开，可在左侧「…」菜单中释放；若在其他窗口或终端中打开，请先关闭后重试。";
  return s;
};
function useLive(sid?: string) {
  const sub = useCallback((fn: () => void) => subscribe(sid || "", fn), [sid]);
  return useSyncExternalStore(sub, () => live(sid || ""));
}
function sessionReleaseState(
  view: View | undefined,
  status = live(view?.sid || "").status,
) {
  if (!view?.sid || status === "closed") return;
  return view.busy || status === "running" || status === "finishing"
    ? "busy"
    : "ready";
}
const byThread = (p: string, t: string) => p + ":" + t;
// Some interaction surfaces are local to a child or portal. A native click
// must not unmount one, especially a review draft or native reference picker.
const notificationNavigationBlockers = [
  "dialog[open]",
  '[role="dialog"]',
  '[role="menu"]',
  '[data-find-open="true"]',
  ".ext-candidate-card",
  ".review-note",
  ".approval-card-details[open]",
  '[data-testid="composer-add"][aria-busy="true"]',
].join(",");
const cssTheme = (theme: ShellUI["theme"]) => {
  if (theme && theme !== "system")
    document.documentElement.dataset.theme = theme;
  else delete document.documentElement.dataset.theme;
};
function removeQueuedLabel(position: number) {
  return translate(
    `移除第 ${position} 条待发消息`,
    `Remove queued message ${position}`,
    `移除第 ${position} 則待傳送訊息`,
  );
}

function sidebarThreadTitle(threadId: string, title: string) {
  return /^thread-peer-[0-9a-f]+$/.test(threadId) &&
    (!title || title === threadId)
    ? tr("协作会话") + " · #" + threadId.slice(-8)
    : title;
}

function conversationTitle(view: View | undefined, liveTitle: string) {
  return (
    sidebarThreadTitle(view?.tid || "", view?.label || liveTitle) ||
    (view?.tid ? tr("已保存的会话") : tr("新对话"))
  );
}

function Conversation({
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
  decidePeerWorkspace: (sid: string, requestId: string, approve: boolean) => Promise<void>;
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
    !annotationBusy && !annotationEditing && annotationRows.length <= 5 &&
    !(annotationRows.some(row => !!row.draft.image) && (coldImageUnsupported || imageRows.length >= MAX_DRAFT_IMAGES)) &&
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
          <p className="image-note">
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
            className="link"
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
            peerSourceTitle={m.source_thread_id ? peerTitles.get(m.source_thread_id) : undefined}
            actions={
              canEdit ? (
                <button
                  type="button"
                  className="copy-text message-icon"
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
                  <Icon n="pencil" size={14} />
                </button>
              ) : forkCutoff !== undefined && forkAt && !lockedHistory ? (
                <button
                  type="button"
                  className="copy-text message-icon"
                  aria-label={forkLabel}
                  title={forkLabel}
                  onClick={() => forkAt(forkCutoff)}
                >
                  <Icon n="branch" size={14} />
                </button>
              ) : undefined
            }
          />
        )}
        {openPeerThread && peerLinks.links.get(m.id)?.map((link) => (
          <PeerDestination
            key={link.target.dispatchId || link.target.threadId}
            link={link}
            title={sidebarThreadTitle(link.target.threadId, peerTitles.get(link.target.threadId) || "") || tr("协作会话")}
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
    if (d !== "once") pauseQueue(target);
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
        "conversation" +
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
      <header className="thread-head">
        <div className="title-block">
          {project && (
            <span className="thread-title-icon" aria-hidden="true">
              <Icon n="folder" size={16} />
            </span>
          )}
          {project ? (
            <ConversationTitle title={title} />
          ) : (
            <h1 title={title}>{composerCopy("工作台")}</h1>
          )}
          {project && (
            <span className="active-project" title={project.name}>
              {project.name}
            </span>
          )}
        </div>
        <div
          className="thread-actions"
          role="group"
          aria-label={tr("查看与工作区工具")}
        >
          {!empty && (
            <button
              type="button"
              className="ib thread-find-toggle"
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
              <Icon n="search" size={16} />
            </button>
          )}
          {!!childCatalog.value?.items.length && (
            <button
              type="button"
              className="ib thread-agents-toggle"
              data-testid="thread-agents"
              aria-label={tr("查看当前会话的子代理")}
              title={tr("查看当前会话的子代理")}
              aria-haspopup="dialog"
              onClick={openAgents}
            >
              <Icon n="branch" size={16} />
              <span aria-hidden="true">{tr("子代理")}</span>
            </button>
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
      <div className="conversation-content">
        {childCatalog.error && !childCatalog.value?.items.length && (
          <div className="thread-agents-unavailable" role="status">
            <span>无法读取子代理记录。</span>
            <button
              type="button"
              className="link"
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
          <section className={project ? "welcome welcome-project" : "welcome"}>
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
                    <button
                      type="button"
                      className="welcome-pick primary"
                      data-testid="welcome-model-setup"
                      onClick={openModelManagement}
                    >
                      {tr("配置模型")}
                    </button>
                  </>
                )}
              </>
            ) : (
              <>
                <span className="welcome-folder">
                  <Icon n="folder" size={23} />
                </span>
                <h2>{tr("打开一个项目")}</h2>
                <p>{tr("选择本地文件夹作为工作目录，再开始对话。")}</p>
                <div className="welcome-actions">
                  <button
                    type="button"
                    className="welcome-pick primary"
                    onClick={openProject}
                    disabled={projectOpening}
                  >
                    {projectOpening ? tr("正在选择…") : tr("打开文件夹")}
                  </button>
                  <button
                    type="button"
                    className="link model-welcome-link"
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
            className="timeline"
            aria-label={tr("会话记录")}
            onScroll={(event) => onTimelineScroll(event.currentTarget)}
          >
            <div className="transcript" ref={content}>
              {v?.base?.forkOrigin && (
                <div className="read-badge" data-testid="fork-origin">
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
                      className="link"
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
                  className="link older"
                  disabled={historyBusy}
                  data-testid="thread-history-more"
                  onClick={loadOlder}
                >
                  {historyBusy ? "正在读取…" : "查看更早的记录"}
                </button>
              )}
              {peerInboxHasMore && (
                <p className="fact">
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
                    peerSourceTitle={item.source_thread_id ? peerTitles.get(item.source_thread_id) : undefined}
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
                <div className="fact turn-status" data-testid="edit-readback">
                  <p role="status">
                    {v?.editReadbackProblem ||
                      editReadback ||
                      editUnknownMessage()}
                  </p>
                  {editPending && checkPendingEdit && (
                    <button
                      type="button"
                      className="link"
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
                <article className="message process preview">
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
                  <article className="message assistant preview">
                    <Rich text={s.preview} />
                  </article>
                </div>
              )}
              {activePhase && (
                <p
                  className="fact runtime-phase"
                  role="status"
                  data-testid="runtime-status"
                >
                  <span>{activePhase}</span>
                </p>
              )}
              {state === "failed" && !error && (
                <div className="fact turn-status" data-state="failed">
                  <p role="status">
                    {composerCopy(failureHint(s.failureKind))}
                    {s.initialInput
                      ? composerCopy("再次发送前，先核对本轮已产生的改动。")
                      : ""}
                  </p>
                  {s.failureKind === "siwc_usage_limit" && <ManageSiwcUsage />}
                  {s.failureService ? (
                    <button
                      className="link"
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
                        className="link"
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
                      className="link"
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
                  className="fact turn-status"
                  data-state="stopped"
                  aria-live="polite"
                >
                  {tr("已停止")}
                </p>
              )}
              {s.outcome === "当前没有可压缩的内容" && (
                <p className="fact turn-status" role="status">
                  {composerCopy(s.outcome)}
                </p>
              )}
              {!count && readOnly && (
                <p className="minor">
                  {historyBusy ? tr("正在读取会话…") : "尚无可显示的消息。"}
                </p>
              )}
            </div>
          </div>
        )}
        {project && (
          <div className="composer-wrap" data-phase={state}>
            <div className="composer-inner">
              <div className="composer-context">
                {archiveFailure && (
                  <div
                    className="inline-error scoped-archive-feedback"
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
                    className="read-badge archived-badge"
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
                        className="link"
                        onClick={restoreArchive}
                      >
                        {tr("恢复会话")}
                      </button>
                    )}
                  </div>
                )}
                {!lockedHistory && waitingInputCount > 0 && (
                  <div className="compose-receipt" role="status">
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
                        className="link"
                        disabled={!recoverPending}
                        onClick={recoverPending}
                      >
                        {composerCopy("取回未确认输入")}
                      </button>
                    )}
                  </div>
                )}
                {!lockedHistory && !!queue.length && (
                  <section aria-label={tr("待发消息")} className="queued">
                    <ol
                      className={showAllQueued ? "queued-expanded" : undefined}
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
                            <li key={q.id} data-testid="queued-item">
                              <span className="queued-label">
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
                              <span className="queued-text" title={decodeBrowserAnnotations(q.text)?.text ?? q.text}>
                                {decodeBrowserAnnotations(q.text) ? `${decodeBrowserAnnotations(q.text)!.text} · ${decodeBrowserAnnotations(q.text)!.annotations.length} ${translate("条注释", "annotation(s)", "條註解")}` : q.text}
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
                              <div className="queued-actions">
                                {claimed && queueClaim?.uncertain && (
                                  <button
                                    type="button"
                                    className="link queued-next"
                                    data-testid="queue-reconcile"
                                    disabled={queueBusy || waiting}
                                    onClick={reconcileQueued}
                                  >
                                    {translate(
                                      "核对投递",
                                      "Check delivery",
                                      "核對投遞",
                                    )}
                                  </button>
                                )}
                                {!queueClaim &&
                                  canPromoteQueued &&
                                  s.status === "running" &&
                                  s.taskKind === "regular" &&
                                  !s.stopping &&
                                  q.kind === "text" && (
                                    <button
                                      type="button"
                                      className="link queued-next"
                                      data-testid="queue-promote"
                                      disabled={queueBusy || waiting}
                                      onClick={() => promoteQueued(q.id)}
                                    >
                                      {translate(
                                        "转为插话",
                                        "Steer this turn",
                                        "轉為插話",
                                      )}
                                    </button>
                                  )}
                                {i === 0 && !running && !queueClaim && (
                                  <button
                                    type="button"
                                    className="link queued-next"
                                    data-testid="queue-next"
                                    disabled={
                                      queueBusy ||
                                      waiting ||
                                      (!s.thread && !v?.tid)
                                    }
                                    onClick={startQueue}
                                  >
                                    {tr("发送下一条")}
                                  </button>
                                )}
                                {!!q.images?.length && (
                                  <button
                                    type="button"
                                    className="link"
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
                                    <Icon n="pencil" size={14} />
                                  </button>
                                )}
                                <button
                                  type="button"
                                  disabled={queueBusy || claimed}
                                  aria-label={removeQueuedLabel(i + 1)}
                                  title={removeQueuedLabel(i + 1)}
                                  onClick={() => unqueue(q.id)}
                                >
                                  <Icon n="close" size={14} />
                                </button>
                              </div>
                            </li>
                          );
                        })}
                    </ol>
                    {queue.length > 3 && (
                      <button
                        type="button"
                        className="link queued-preview-toggle"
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
                      </button>
                    )}
                  </section>
                )}
                {error && (
                  <div className="inline-error workbench-error" role="alert">
                    <b>
                      {state === "closed"
                        ? composerCopy("连接已断开")
                        : composerCopy("未能完成操作")}
                    </b>
                    <span>{error}</span>
                    {v?.modelSetupFailure && (
                      <button
                        type="button"
                        className="link"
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
                className={`composer-lock-wrap${
                  readOnly && !lockedHistory && v?.writerConflict
                    ? " is-occupied"
                    : ""
                }`}
              >
              <form
                className="composer composer-surface"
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
                <BrowserAnnotationAttachment rows={annotationRows} disabled={waiting || annotationBusy || annotationEditing} edit={row => editAnnotation?.(row)} remove={row => removeAnnotation?.(row)} detach={() => detachAnnotations?.()}/>
                {annotationRows.length > 5 && <p className="image-note" role="alert">{translate("每次最多发送 5 条批注，请移除部分批注后重试。", "Send up to 5 annotations at a time. Remove some annotations first.", "每次最多傳送 5 條批註，請移除部分批註後重試。")}</p>}
                {annotationRows.some(row => !!row.draft.image) && (coldImageUnsupported || imageRows.length >= MAX_DRAFT_IMAGES) && <p className="image-note" role="alert">{translate("批注截图需要一个图片附件名额及支持图片的模型。请调整图片或模型后发送。", "Annotation screenshots need one image attachment slot and a model that supports images.", "批註截圖需要一個圖片附件名額及支援圖片的模型。請調整圖片或模型後傳送。")}</p>}
                <ImageDraftStrip
                  rows={imageRows}
                  remove={(id) => {
                    removeImage(id);
                    input.current?.focus({ preventScroll: true });
                  }}
                  disabled={waiting}
                />
                {imageRows.length > 0 && coldImageUnsupported && (
                  <p className="image-note" role="status">
                    {translate(
                      "此模型尚未支持用户图片。请选择支持图片的模型，或移除图片后发送文字。",
                      "User images are not supported by this model. Choose a supported model, or remove images to send text.",
                      "此模型尚未支援使用者圖片。請選擇支援圖片的模型，或移除圖片後傳送文字。",
                    )}
                  </p>
                )}
                <span className="desktop-sr-only" id="compose-hint">
                  {sendHint}
                </span>
                <textarea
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
                    const files = Array.from(event.clipboardData.items).flatMap(
                      (item) =>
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
                        draft.slice(0, range.start) + token + separator + tail,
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
                    hasOwner ? v?.workingModel : v?.tid ? v?.base?.workingModel ?? undefined : workbenchModel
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
                        <button
                          data-testid="stop"
                          className="round stop"
                          title={tr("停止")}
                          aria-label={tr("停止")}
                          type="button"
                          disabled={!canStop}
                          onClick={stop}
                        >
                          <Icon n="stop" size={14} />
                        </button>
                      )}
                      <button
                        className={
                          primaryStops ? "round send stop" : "round send"
                        }
                        type={primaryStops ? "button" : "submit"}
                        data-testid={primaryStops ? "stop" : "send"}
                        aria-label={primaryStops ? tr("停止") : sendLabel}
                        title={primaryStops ? tr("停止") : sendLabel}
                        disabled={
                          primaryStops ? !canStop : !canSubmit && !usageCommand
                        }
                        onClick={primaryStops ? stop : undefined}
                      >
                        <Icon
                          n={primaryStops ? "stop" : "send"}
                          size={primaryStops ? 14 : 18}
                        />
                      </button>
                    </>
                  }
                />
              </form>
              {readOnly && !lockedHistory && v?.writerConflict && (
                <div
                  className="composer-occupied-mask"
                  role="alert"
                  data-testid="writer-conflict"
                >
                  <div className="composer-occupied-body">
                    <div className="composer-occupied-title">
                      <Icon n="lock" size={15} />
                      <strong>
                        {translate(
                          "当前会话正由另一个客户端占用",
                          "This conversation is currently in use by another client",
                          "目前對話正由另一個用戶端佔用",
                        )}
                      </strong>
                      {!!draft.trim() && (
                        <span className="composer-occupied-draft">
                          · {composerCopy("未发草稿仍在。")}
                        </span>
                      )}
                    </div>
                    <div className="composer-occupied-actions">
                      {onRefreshOccupied && (
                        <button
                          type="button"
                          className="ghost"
                          data-testid="occupied-refresh"
                          onClick={onRefreshOccupied}
                        >
                          {translate(
                            "刷新状态",
                            "Refresh status",
                            "重新整理狀態",
                          )}
                        </button>
                      )}
                      {onForkOccupied && (
                        <button
                          type="button"
                          className="primary"
                          data-testid="occupied-fork"
                          onClick={onForkOccupied}
                        >
                          <Icon n="branch" size={14} />
                          <span>
                            {translate(
                              "从此聊天分叉对话",
                              "Fork from this conversation",
                              "從此聊天分叉對話",
                            )}
                          </span>
                        </button>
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
function App() {
  const imageDrafts = useImageDraftOwner(api, imageError);
  const [, annotationRevision] = useState(0);
  const [annotationDrafts] = useState(() => new AnnotationDraftOwner(() => annotationRevision(value => value + 1)));
  const [annotationPreparing, setAnnotationPreparing] = useState<Set<string>>(() => new Set());
  const annotationPreparationLocks = useRef(new Set<string>());
  useEffect(() => api.onBrowserPreview(event => {
    if (event.kind === "annotation-drafts") annotationDrafts.accept(event);
  }), [annotationDrafts]);
  // Like the live TUI process, later view launches can inherit the last accepted
  // choice. On cold startup only the shared Rust model resolver supplies it.
  const [workbenchModel, setWorkbenchModel] = useState<WorkingModel>();
  const [workbenchPermission, setWorkbenchPermission] =
    useState<DraftPermission>();
  const [hydrated, setHydrated] = useState(false),
    [focusConversation, setFocusConversation] = useState<{
      key: string;
      revision: number;
    } | null>(null);
  const [forkSource, setForkSource] = useState<{
    projectId: string;
    threadId: string;
    title: string;
    mode: "latest" | "history";
    fixedCutoff?: number;
    generation: string;
  } | null>(null);
  const activeFork = useRef<string | null>(null);
  const forkView = useRef<{
    pid: string;
    sel: string;
    settingsRoute: unknown;
    reviews: boolean;
  } | null>(null);
  const [metaBusy, workingMeta] = useState(false),
    [metaProblem, flagMeta] = useState("");
  const [mg, setMg] = useState<{
      kind: "thread" | "project";
      id: string;
      name: string;
      projectId: string;
    } | null>(null),
    [menuName, setMenuName] = useState("");
  const [projects, setProjects] = useState<Project[]>([]),
    [pid, setPid] = useState(""),
    [sel, select] = useState(""),
    [views, setViews] = useState<Record<string, View>>({}),
    [expandedProjects, setExpandedProjects] = useState<Set<string>>(
      () => new Set(),
    ),
    [removal, setRemoval] = useState<{ id: string; label: string } | null>(
      null,
    ),
    [removeBusy, setRemoveBusy] = useState(false),
    [removeError, setRemoveError] = useState(""),
    [archiveConfirmation, setArchiveConfirmation] = useState<{
      projectId: string;
      threadId: string;
      sid: string;
      turn: number | null;
    } | null>(null),
    [catalogNotice, updateCatalogNotice] = useState<ToastNotice | null>(null),
    [archiveFailure, setArchiveFailure] = useState<ArchiveFailure | null>(null);
  const setCatalogNotice = (
    text: string,
    lifetime: ToastNotice["lifetime"] = "transient",
  ) => updateCatalogNotice(text ? toastNotice(text, lifetime) : null);
  const [notificationOpen, setNotificationOpen] =
    useState<NotificationTarget | null>(null);
  const lastNotificationOpen = useRef<NotificationTarget | null>(null),
    activeComposition = useRef<EventTarget | null>(null),
    notificationWriteInFlight = useRef(false);
  const [notificationSaving, setNotificationSaving] = useState(false),
    [notificationProblem, setNotificationProblem] = useState("");
  useLanguage();
  useEffect(() => {
    void api
      .language?.()
      .then(applyLanguage)
      .catch(() => {});
  }, []);
  const [passiveInbox, setPassiveInbox] = useState<{
    key: string;
    items: Item[];
    hasMore?: boolean;
  }>({ key: "", items: [] });
  const [passiveRevision, setPassiveRevision] = useState(0);
  const selectedPeerTarget = useRef<{ thread: string; repo: string } | null>(
    null,
  );
  const peerOwnerConnections = useRef(
    new Map<string, { projectId: string; threadId: string }>(),
  );
  const [ui, setUi] = useState<ShellUI>({ drafts: {}, theme: "system" }),
    uiLoaded = useRef(false),
    uiCurrent = useRef(ui),
    [reviews, setReviews] = useState(false),
    [rightScope, setRightScope] = useState(""),
    [rightNarrowExplicit, setRightNarrowExplicit] = useState(false),
    [nav, openNav] = useState(() => window.innerWidth > 750),
    [dlg, dialog] = useState<
      | ""
      | "search"
      | "skills"
      | "agents"
      | "manage"
      | "fork"
      | "usage"
      | "remove-project"
    >(""),
    [settingsRoute, setSettingsRoute] = useState<{
      projectId?: string;
      viewKey?: string;
      section: SettingsSection;
      modelServiceId?: string;
      drawerWasOpen: boolean;
      origin: HTMLElement | null;
    }>(),
    [modelExitBlocked, setModelExitBlocked] = useState(false),
    [mcpBusy, setMcpBusy] = useState(false),
    [permissionSaving, setPermissionSaving] = useState(false),
    [permissionSharedVersion, setPermissionSharedVersion] = useState<string>(),
    [agentsFor, setAgentsFor] = useState(""),
    [skillsInsertion, setSkillsInsertion] = useState<{
      key: string;
      projectId: string;
      insert: (text: string) => boolean;
    }>(),
    [settings, setSettings] = useState<Settings | null>(null),
    [composerSettings, setComposerSettings] = useState<{
      projectId: string;
      value: Settings;
    }>(),
    [settingsBusy, setSettingsBusy] = useState(false),
    [settingsProblem, setSettingsProblem] = useState(""),
    [settingsRetry, setSettingsRetry] = useState(0),
    [workspaceOpenProblem, setWorkspaceOpenProblem] = useState(""),
    [problem, fail] = useState(""),
    [isAdd, adding] = useState(false),
    [historyBusy, busyHist] = useState<Record<string, boolean>>({}),
    [, revision] = useState(0);
  const removedProjects = useRef(new Set<string>()),
    removing = useRef<string | null>(null),
    stateEpoch = useRef(new Epochs()),
    projectLifecycle = useRef(new Map<string, number>()),
    registryEpoch = useRef(0),
    discovery = useRef<{ at: number; busy: boolean }>({ at: 0, busy: false }),
    archiveJobs = useRef(new Set<string>()),
    liveSelection = useRef({ pid, sel, settingsRoute, reviews, dlg }),
    observedCatalog = useRef<{
      catalog?: { value: string; confirmed: boolean };
      projects: Map<string, { value: string | null; confirmed: boolean }>;
    }>({ projects: new Map() }),
    synchronizeCatalog = useRef<() => Promise<void>>(async () => {}),
    pendingArchiveProbe = useRef<string | null>(null);
  liveSelection.current = { pid, sel, settingsRoute, reviews, dlg };
  const viewRefs = useRef(views);
  viewRefs.current = views;
  const recentView = useRef(new Map<string, string>());
  // This is sidebar disclosure state, not the active project or saved UI.
  const manuallyCollapsedProjects = useRef(new Set<string>());
  const setProjectExpanded = (id: string, open: boolean) =>
    setExpandedProjects((old) => {
      if (old.has(id) === open) return old;
      const next = new Set(old);
      if (open) next.add(id);
      else next.delete(id);
      return next;
    });
  const selectView = (projectId: string, key: string, remember = true) => {
    manuallyCollapsedProjects.current.delete(projectId);
    setProjectExpanded(projectId, true);
    if (remember) recentView.current.set(projectId, key);
    select(key);
  };
  const locks = useRef(new Set<string>()),
    settingReq = useRef(0);
  const armed = useRef(new Map<string, string>()),
    queueLocks = useRef(new Set<string>()),
    queueDue = useRef(new Set<string>()),
    submittedSkills = useRef(new Map<string, QueuedDraft>()),
    steeredSkills = useRef(new Map<string, QueuedDraft[]>()),
    dispatch = useRef<(sid: string) => void>(() => {}),
    resumeIdleFollowup = useRef<(sid: string) => void>(() => {}),
    commandClaims = useRef(new Set<string>()),
    commandOffersHandled = useRef(new Set<string>()),
    onTerminal = useRef<
      (sid: string, success: boolean, cancelled?: boolean) => void
    >(() => {});
  const canReadProject = (id: string) =>
    !removedProjects.current.has(id) && removing.current !== id;
  const catalog = useActiveThreadCatalog(
    canReadProject,
    (id, offset, limit) => api.threads(id, offset, limit, false),
    (error) => fail(apiError(error)),
  );
  const { pages, pendingPages, page, invalidateList, removeActiveRow } =
    catalog;
  const showPeerProject = (target: Project, reveal: boolean) => {
    if (!canReadProject(target.id)) return;
    setProjects((old) =>
      old.some((p) => p.id === target.id) ? old : [...old, target],
    );
    if (reveal && !manuallyCollapsedProjects.current.has(target.id))
      setProjectExpanded(target.id, true);
    // Reconcile the target, not the current project; an earlier read may
    // have started before either the registration or the new thread existed.
    invalidateList(target.id);
    void page(target.id, 0, true);
  };
  const decidePeerWorkspace = async (sid: string, id: string, approve: boolean) => {
    const originEpochs = new Map(projectLifecycle.current);
    const registered = await api.approvePeerWorkspace(sid, id, approve);
    if (!registered || removing.current === registered.id ||
      projectLifecycle.current.get(registered.id) !== originEpochs.get(registered.id))
      return;
    // Only the exact, confirmed human registration can supersede a prior
    // removal. An older discovery or dispatch may never resurrect it.
    if (removedProjects.current.delete(registered.id))
      manuallyCollapsedProjects.current.delete(registered.id);
    showPeerProject(registered, true);
  };
  const peerTitles = React.useMemo(() => new Map(
    Object.values(pages).flatMap((page) => page.threads.filter((row) =>
      row.title && row.title !== row.id).map((row) => [row.id, row.title] as const)),
  ), [pages]);
  const titleInCatalog = (projectId: string, threadId?: string) =>
    threadId
      ? pages[projectId]?.threads.find((thread) => thread.id === threadId)
          ?.title
      : undefined;
  const v = views[sel],
    p = projects.find((p) => p.id === pid),
    catalogTitle = v
      ? titleInCatalog(v.pid, v.tid || live(v.sid || "").thread)
      : undefined,
    visibleView =
      v && catalogTitle && catalogTitle !== v.label
        ? { ...v, label: catalogTitle }
        : v;
  const workspaceScope = p && v ? JSON.stringify([p.id, p.path, v.key]) : "";
  const workspace = useRightWorkspace(workspaceScope);
  const rightRequested =
    reviews &&
    !!workspaceScope &&
    rightScope === workspaceScope &&
    workspace.items.length > 0;
  useEffect(() => {
    if (reviews && !rightRequested) setReviews(false);
  }, [reviews, rightRequested]);
  const narrowRight = useSyncExternalStore(
    subscribeRightViewport,
    isRightNarrow,
  );
  // Resizing changes presentation, not the user's scoped open intent. A
  // deliberate narrow-window open is allowed until the next wide→narrow cycle.
  useLayoutEffect(() => {
    if (!narrowRight) setRightNarrowExplicit(false);
  }, [narrowRight]);
  const rightSuspended = rightRequested && narrowRight && !rightNarrowExplicit;
  const rightOpen = rightRequested && !rightSuspended;
  const rightExpanded = rightOpen && workspace.expanded;
  const rightModal = narrowRight && !rightExpanded;
  const rightReplacesChat = rightOpen && (rightModal || rightExpanded);
  const {
    open: drawerOpen,
    shell,
    trigger: sidebarToggle,
  } = useDrawerFocus(
    hydrated && nav && !settingsRoute && !(rightOpen && rightModal),
  );
  const rightTrigger = useRef<HTMLElement | null>(null),
    presentDisplay = useRef<
      (notice: DesktopDisplayNotice) => Promise<WorkspacePresentationReply>
    >(async () => "client_unavailable");
  const [browserControl, setBrowserControl] =
    useState<BrowserControlStatus | null>(null);
  useEffect(() => api.onBrowserControl?.(setBrowserControl), []);
  const restoreRightFocus = useCallback(
    (fromPanel: boolean) => {
      const from = rightTrigger.current;
      rightTrigger.current = null;
      const nativeFocus = fromPanel ? document.activeElement : null;
      requestAnimationFrame(() => {
        const active = document.activeElement;
        // A native dialog restores its last focus (possibly the sidebar button
        // when leaving a narrow expanded view). Prefer the workspace opener
        // if the user dismissed it from inside, not after navigating elsewhere.
        if (
          active &&
          active !== document.body &&
          active !== nativeFocus &&
          !(active instanceof HTMLElement && active.closest(".right-workspace"))
        )
          return;
        const fallback = shell.current?.querySelector<HTMLElement>(
          '[data-testid="right-workspace-toggle"]',
        );
        const target =
          from?.isConnected && from.getClientRects().length ? from : fallback;
        if (target && !target.closest("[inert], [hidden]"))
          target.focus({ preventScroll: true });
      });
    },
    [shell],
  );
  const showWorkspace = (passive: boolean) => {
    if (!workspaceScope) return;
    workspace.ensureHome(passive);
    if (!rightOpen)
      rightTrigger.current =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
    setRightScope(workspaceScope);
    setRightNarrowExplicit(isRightNarrow());
    setReviews(true);
  };
  const display = useWorkbenchDisplay({
    scope: workspaceScope,
    open: rightOpen,
    covered: !!settingsRoute || !!dlg || drawerOpen,
    expanded: workspace.expanded,
    narrow: isRightNarrow,
    hasApproval: (connection) => live(connection).asks.length > 0,
    query: workspace.query,
    reveal: ({ owner, tabId, line }) => {
      const page = workspace.getPage(owner, tabId);
      if (!page || !workspace.canManage(page)) return;
      if (
        line !== undefined &&
        page.kind !== "file" &&
        !workspace.canActivateSnapshotLine(page, line)
      )
        return;
      workspace.activate(owner, tabId, line);
      if (!rightOpen) showWorkspace(true);
    },
  });
  const revealWorkspace = () => {
    display.cancel();
    showWorkspace(false);
  };
  const closeWorkspace = () => {
    display.cancel();
    setReviews(false);
  };
  const stopBrowserControl = (token: string) => {
    if (browserControl?.stopToken === token)
      display.cancel(browserControl.connection);
    void api
      .browserControlStop?.(token)
      .catch(() =>
        fail(
          translate(
            "无法确认网页操作已停止。可关闭该浏览器标签页。",
            "Could not confirm page control stopped. You can close that browser tab.",
            "無法確認網頁操作已停止。可關閉該瀏覽器分頁。",
          ),
        ),
      );
  };

  presentDisplay.current = (notice) =>
    presentWorkspaceRequest(notice, {
      api,
      workspace,
      display,
      showWorkspace,
      findSource: (notice) => {
        const source = Object.values(viewRefs.current).find(
          (entry) =>
            entry.sid === notice.connection && entry.pid === notice.projectId,
        );
        const project = projects.find((entry) => entry.id === notice.projectId);
        if (
          !source ||
          !project ||
          removedProjects.current.has(project.id) ||
          (source.tid && source.tid !== notice.thread) ||
          (source.archiveState && source.archiveState !== "active")
        )
          return;
        return { project, viewKey: source.key };
      },
    });
  const agentsOpen = dlg === "agents" && agentsFor === visibleView?.key;
  useEffect(() => {
    if (dlg === "agents" && !agentsOpen) dialog("");
  }, [dlg, agentsOpen]);
  useEffect(() => {
    if (
      skillsInsertion &&
      (dlg !== "skills" ||
        skillsInsertion.projectId !== p?.id ||
        skillsInsertion.key !== visibleView?.key)
    )
      setSkillsInsertion(undefined);
  }, [dlg, p?.id, visibleView?.key, skillsInsertion]);
  const skillDraftIdle = () => {
    const status = live(visibleView?.sid || "").status;
    return status !== "running" && status !== "finishing";
  };
  const canInsertSkill =
    skillsInsertion &&
    skillsInsertion.key === visibleView?.key &&
    skillsInsertion.projectId === p?.id &&
    !visibleView?.busy &&
    !historyBusy[sel] &&
    (!visibleView?.archiveState || visibleView.archiveState === "active") &&
    skillDraftIdle();
  const selectedThreadId = v?.tid || (v?.sid && live(v.sid).thread) || "";
  selectedPeerTarget.current =
    p && selectedThreadId ? { thread: selectedThreadId, repo: p.path } : null;
  useEffect(() => {
    let cancelled = false;
    setPassiveInbox({ key: "", items: [] });
    if (p && selectedThreadId) {
      const key = byThread(p.id, selectedThreadId);
      void api
        .peerInbox(p.id, selectedThreadId)
        .then((reply) => {
          if (!cancelled)
            setPassiveInbox({
              key,
              hasMore: reply.hasMore,
              items: reply.items.map((item) => ({
                ...item,
                kind: "peer_thread",
                passive: true,
              })),
            });
        })
        .catch(() => {});
    }
    return () => {
      cancelled = true;
    };
  }, [p?.id, selectedThreadId, passiveRevision]);
  const pendingSentEdit = (projectId: string, threadId: string) =>
    uiCurrent.current.pendingSentEdits?.find(
      (record) =>
        record.projectId === projectId && record.threadId === threadId,
    );
  const visibleThreadId =
    visibleView?.tid ||
    (visibleView?.sid && live(visibleView.sid).thread) ||
    "";
  const visibleEditPending =
    visibleView && pendingSentEdit(visibleView.pid, visibleThreadId);
  const inlineArchiveFailure =
    archiveFailure?.projectId === pid &&
    archiveFailure.threadId === selectedThreadId
      ? archiveFailure
      : undefined;
  const catalogNoticeVisible = !(archiveFailure && !inlineArchiveFailure);
  useEffect(() => {
    if (catalogNoticeVisible)
      return scheduleToastDismissal(catalogNotice, (id) =>
        updateCatalogNotice((current) => dismissToastNotice(current, id)),
      );
  }, [catalogNotice, catalogNoticeVisible]);
  const clearArchiveFailure = (
    projectId: string,
    threadId: string,
    writerOnly = false,
  ) =>
    setArchiveFailure((old) =>
      old?.projectId === projectId &&
      old.threadId === threadId &&
      (!writerOnly || old.writer)
        ? null
        : old,
    );
  const patchView = (key: string, fn: (x: View) => View) =>
    setViews((vs) => (vs[key] ? { ...vs, [key]: fn(vs[key]) } : vs));
  const cancelRequested = useRef(new Set<string>());
  // Keep the unrelated queue in place when a promotion settles without a receipt.
  const holdQueueOnTerminal = useRef(new Set<string>());
  const actionReads = useRef(new Map<string, { dirty: boolean }>());
  const refreshMessageActions = (sid: string) => {
    const current = actionReads.current.get(sid);
    if (current) {
      current.dirty = true;
      return;
    }
    const job = { dirty: false };
    actionReads.current.set(sid, job);
    void (async () => {
      try {
        do {
          job.dirty = false;
          const actions = await api.messageActions(sid).catch(() => null);
          if (live(sid).status === "closed") return;
          if (actions && !job.dirty)
            put(sid, mergeMessageActions(live(sid), actions));
        } while (job.dirty);
      } finally {
        actionReads.current.delete(sid);
      }
    })();
  };
  const editConnections = useRef(new Map<string, View>());
  const editObservers = useRef(
    new Map<string, (receipt: EditInputReceipt) => void>(),
  );
  const editRebuilding = useRef(new Map<string, Promise<void>>());
  const onEditReceipt = useRef<
    (sid: string, receipt: EditInputReceipt, operation: PendingSentEdit) => void
  >(() => {});

  const receiptChecks = useRef(new Set<string>());
  const compactInFlight = useRef(new Set<string>());
  const compactQueued = useRef(new Map<string, string>());
  const ackCompact = useRef<(sid: string) => void>(() => {});
  const [uiPersistence] = useState(() =>
    createShellUIPersistence(
      () => uiCurrent.current,
      () => uiLoaded.current,
      (snapshot) => api.saveUI(snapshot),
      (error) => fail(apiError(error)),
    ),
  );
  const setLocal = (change: (old: ShellUI) => ShellUI) => {
    const u = change(uiCurrent.current);
    uiCurrent.current = u;
    setUi(u);
    uiPersistence.scheduleDraftSave();
  };
  const persistDelivery = uiPersistence.persistBeforeDelivery;
  const [inputDelivery] = useState(() =>
    createDeliveryCoordinator({
      read: () => uiCurrent.current,
      update: setLocal,
      persistReceipt: () =>
        void persistDelivery().catch((error) => fail(apiError(error))),
      attachSteeredSkills: (sid, input) =>
        steeredSkills.current.set(sid, [
          ...(steeredSkills.current.get(sid) ?? []),
          input,
        ]),
      recordImages: (sid, inputId) => {
        imageDrafts.record(sid, inputId);
        for (const row of annotationDrafts.record(sid, inputId)) void api.browserAnnotation(row.browser, "remove", row.draft.number, annotationDraftGuard(row)).catch(() => {});
      },
      holdQueueOnTerminal: (sid) => {
        armed.current.delete(sid);
        queueDue.current.delete(sid);
        holdQueueOnTerminal.current.add(sid);
      },
    }),
  );
  const isManualStart = inputDelivery.isManualStart;
  const clearManualStarts = (sid: string) => {
    if (inputDelivery.clearManualStarts(sid)) revision((value) => value + 1);
  };

  useEffect(() => {
    if (!hydrated) return;
    const next =
      p && v
        ? checkedLastView(
            selectedThreadId
              ? { projectId: p.id, threadId: selectedThreadId }
              : { projectId: p.id, draftKey: v.key },
          )
        : undefined;
    const previous = uiCurrent.current.lastView;
    if (
      previous?.projectId === next?.projectId &&
      previous?.threadId === next?.threadId &&
      previous?.draftKey === next?.draftKey
    )
      return;
    setLocal((old) => ({ ...old, lastView: next }));
  }, [hydrated, p?.id, v?.key, selectedThreadId]);
  const sourceDraftKey = (view: View | undefined) => {
    if (!view) return "";
    const tid = view.tid || (view.sid && live(view.sid).thread);
    return tid ? byThread(view.pid, tid) : view.key;
  };
  const dk = sourceDraftKey(v);
  useEffect(() => {
    const cancelOutside = (event: MouseEvent) => {
      const scope = liveSelection.current.sel;
      const browsers = annotationDrafts.editingBrowsers(scope);
      if (!browsers.length) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      for (const browser of browsers)
        void api
          .browserAnnotation(browser, "stop")
          .catch((error) => fail(apiError(error)));
    };
    document.addEventListener("click", cancelOutside, true);
    return () => document.removeEventListener("click", cancelOutside, true);
  }, [annotationDrafts]);
  const draft = (dk && ui.drafts[dk]) || "";
  const draftVersions = useRef(new Map<string, number>());
  const editDraft = (key: string, text: string, operation?: DraftChange) => {
    draftVersions.current.set(key, (draftVersions.current.get(key) ?? 0) + 1);
    if (!key) return;
    setLocal((old) => {
      const previous = old.drafts[key] ?? "";
      const skills = editDraftSkills(
        old.draftSkills?.[key] ?? [],
        text,
        draftEdit(previous, text, operation?.range, operation?.caret),
        text.length - previous.length,
      );
      if (operation?.skill) {
        skills.push(operation.skill);
        skills.sort((a, b) => a.start - b.start);
      }
      return withDraft(old, key, text, skills);
    });
  };
  const settleSentEdit = async (operation: PendingSentEdit) => {
    setLocal((state) => ({
      ...state,
      pendingSentEdits: state.pendingSentEdits?.filter(
        (r) => r.operationId !== operation.operationId,
      ),
    }));
    await persistDelivery().catch((error) => fail(apiError(error)));
  };
  const syncCommittedEdit = async (
    origin: View,
    operation: PendingSentEdit,
    sequence: number,
    sid?: string,
  ) => {
    const existing = editRebuilding.current.get(operation.operationId);
    if (existing) return existing.catch(() => {});
    const rebuild = async () => {
      const valid = knownLifetime(operation.projectId);
      const owner = viewRefs.current[origin.key];
      if (!valid() || !owner) throw Error("edit_history_unavailable");
      const attached =
        !!sid &&
        (owner.sid === sid ||
          editConnections.current.get(sid)?.key === owner.key) &&
        live(sid).status !== "closed";
      if (attached && live(sid!).editSequence !== sequence)
        throw Error("edit_history_unavailable");
      const prefix = attached ? sequence : undefined;
      const isCurrent = stateEpoch.current.begin(
        byThread(operation.projectId, operation.threadId),
      );
      patchView(origin.key, (view) => ({
        ...view,
        base: undefined,
        editHistoryBefore: prefix,
      }));
      busyHist((previous) => ({ ...previous, [origin.key]: true }));
      try {
        const base = await api.history(
          operation.projectId,
          operation.threadId,
          undefined,
          60,
          prefix,
        );
        if (!valid() || !isCurrent()) throw Error("edit_history_unavailable");
        patchView(origin.key, (view) => ({
          ...view,
          base,
          editHistoryBefore: prefix,
          editReadbackProblem: undefined,
          archiveState: base.archiveState || view.archiveState,
          error: "",
        }));
        await settleSentEdit(operation);
        refreshProject(operation.projectId, true);
      } finally {
        if (valid() && isCurrent())
          busyHist((previous) => ({ ...previous, [origin.key]: false }));
      }
    };
    const job = rebuild();
    editRebuilding.current.set(operation.operationId, job);
    try {
      await job;
    } catch {
      // The Rust receipt is already confirmed. Only the visible timeline
      // needs another read; keep the pending identity until that succeeds.
      patchView(origin.key, (view) => ({
        ...view,
        editReadbackProblem: translate(
          "修改已提交，但未能重新读取历史。请核对修改结果后继续。",
          "The edit was committed but history could not reload. Check the edit result before continuing.",
          "修改已提交，但未能重新讀取歷史。請核對修改結果後繼續。",
        ),
      }));
    } finally {
      editRebuilding.current.delete(operation.operationId);
    }
  };
  const checkEdit = async (origin: View, operation: PendingSentEdit) => {
    const result = await api.editInputReceipt(
      operation.projectId,
      operation.threadId,
      operation.operationId,
      operation.inputId,
    );
    if (result.status === "committed")
      await syncCommittedEdit(
        origin,
        operation,
        result.sequence,
        viewRefs.current[origin.key]?.sid,
      );
    else if (result.status === "not_committed") await settleSentEdit(operation);
    return result;
  };
  onEditReceipt.current = (sid, receipt, operation) => {
    const observer = editObservers.current.get(operation.operationId);
    if (observer) {
      observer(receipt);
      return;
    }
    if (receipt.status !== "committed") return;
    const origin =
      editConnections.current.get(sid) ??
      Object.values(viewRefs.current).find((view) => view.sid === sid);
    if (origin)
      void syncCommittedEdit(origin, operation, receipt.sequence, sid);
  };
  const knownLifetime = (id: string) => {
    const value = projectLifecycle.current.get(id) || 0;
    return () =>
      canReadProject(id) && (projectLifecycle.current.get(id) || 0) === value;
  };
  const toggleProject = (id: string) => {
    if (!canReadProject(id)) return;
    const open = !expandedProjects.has(id);
    if (open) manuallyCollapsedProjects.current.delete(id);
    else manuallyCollapsedProjects.current.add(id);
    setProjectExpanded(id, open);
    // First open and reopening are explicit title-page requests; do not
    // navigate, reload the conversation, or stop a running session.
    if (open) void page(id);
  };
  const readArchiveState = async (id: string, key: string) => {
    const view = viewRefs.current[key];
    if (
      !view?.tid ||
      view.pid !== id ||
      (view.sid && live(view.sid).status !== "closed") ||
      !canReadProject(id)
    )
      return true;
    if (view.busy || archiveJobs.current.has(byThread(id, view.tid)))
      return false;
    const tid = view.tid;
    const valid = knownLifetime(id);
    const current = stateEpoch.current.begin(byThread(id, tid));
    try {
      const archiveState = await api.archiveState(id, tid);
      if (!current() || !valid()) return false;
      if (archiveState === "archived" && catalog.findThread(id, tid)) {
        removeActiveRow(id, tid);
        void page(id, 0, true);
      }
      patchView(key, (old) =>
        old.tid === tid && old.archiveState !== archiveState
          ? { ...old, archiveState }
          : old,
      );
      return true;
    } catch {
      // Keep previously loaded text and its last known state. The write bridge
      // still enforces authoritative archive/lock checks before opening.
      return false;
    }
  };
  const refreshProject = (id: string, force = false) => {
    const last = catalog.lastRefresh(id);
    if (!force && Date.now() - last < 1250) return;
    void page(id);
    const selected = liveSelection.current;
    if (selected.pid === id && !historyBusy[selected.sel]) {
      patchView(selected.sel, (old) =>
        old.writerConflict ? { ...old, writerConflict: false } : old,
      );
      const tid = viewRefs.current[selected.sel]?.tid;
      if (tid) clearArchiveFailure(id, tid, true);
      void readArchiveState(id, selected.sel);
    }
  };
  const discoverProjects = async (force = false, report = force) => {
    const gate = discovery.current;
    if (
      gate.busy ||
      removing.current ||
      isAdd ||
      (!force && Date.now() - gate.at < 2500)
    )
      return;
    const epoch = registryEpoch.current;
    gate.at = Date.now();
    gate.busy = true;
    try {
      const next = await api.projects();
      if (epoch !== registryEpoch.current || removing.current) return;
      setProjects((old) => {
        const registered = new Set(old.map((pr) => pr.id));
        const extra = next.filter(
          (pr) => !registered.has(pr.id) && !removedProjects.current.has(pr.id),
        );
        return extra.length ? [...old, ...extra] : old;
      });
      return true;
    } catch (e) {
      if (report && epoch === registryEpoch.current) fail(apiError(e));
    } finally {
      gate.busy = false;
    }
  };
  synchronizeCatalog.current = async () => {
    if (isAdd || removing.current) return;
    const id = liveSelection.current.pid;
    const epoch = registryEpoch.current;
    const stillRegistered = () =>
      registryEpoch.current === epoch && !removing.current;
    try {
      const stamp = await api.catalogRevision(id || undefined);
      if (!stillRegistered()) return;
      const known = observedCatalog.current;
      const previousCatalog = known.catalog;
      const sameCatalog = stamp.catalog === previousCatalog?.value;
      // A directory entry can be created before its header is readable. Read
      // once again after a changed token has had a full quiet pulse to settle.
      if (
        (!sameCatalog || !previousCatalog?.confirmed) &&
        (await discoverProjects(true, false)) &&
        stillRegistered()
      )
        known.catalog = { value: stamp.catalog, confirmed: sameCatalog };
      if (!id || liveSelection.current.pid !== id || !stillRegistered()) return;
      const key = id;
      const previousProject = known.projects.get(key);
      const sameProject = stamp.project === previousProject?.value;
      if (
        !(sameProject && previousProject?.confirmed) &&
        !catalog.isReading(key) &&
        (await page(id, 0, true)) &&
        stillRegistered()
      ) {
        known.projects.set(key, {
          value: stamp.project,
          confirmed: sameProject,
        });
        const selected = liveSelection.current;
        if (selected.pid === id) pendingArchiveProbe.current = selected.sel;
      }
      const selected = liveSelection.current;
      const pending = pendingArchiveProbe.current;
      if (!pending) return;
      if (pending !== selected.sel) pendingArchiveProbe.current = null;
      else if (
        selected.pid === id &&
        !historyBusy[pending] &&
        (await readArchiveState(id, pending))
      )
        pendingArchiveProbe.current = null;
    } catch {
      // A transient probe failure cannot clear or replace the visible catalog.
      // The next visible pulse retries; startup, focus and navigation also reconcile.
    }
  };
  const blankFor = (id: string, draftKey?: string) => {
    const old = Object.values(viewRefs.current).find(
      (v) =>
        v.pid === id &&
        !v.sid &&
        !v.tid &&
        !v.base &&
        !v.busy &&
        !locks.current.has(v.key),
    );
    if (old) return old;
    const key = "new:" + id;
    if (draftKey && !viewRefs.current[draftKey])
      return { key: draftKey, pid: id };
    return {
      key:
        Object.keys(uiCurrent.current.drafts).find(
          (k) => (k === key || k.startsWith(key + ":")) && !viewRefs.current[k],
        ) || (!viewRefs.current[key] ? key : key + ":" + crypto.randomUUID()),
      pid: id,
    };
  };
  const navigateProject = (
    pr: Project,
    forceNew = false,
    draftKey?: string,
  ) => {
    setPid(pr.id);
    const last = recentView.current.get(pr.id);
    const previous = last ? viewRefs.current[last] : undefined;
    const v =
      !forceNew && previous && previous.archiveState !== "archived"
        ? previous
        : blankFor(pr.id, draftKey);
    setViews((old) => ({ ...old, [v.key]: old[v.key] || v }));
    selectView(pr.id, v.key);
    if (window.innerWidth <= 750) openNav(false);
    return v.key;
  };
  const newThread = (project = p) => {
    if (!project) return;
    const key = navigateProject(project, true);
    setFocusConversation((old) => ({
      key,
      revision: (old?.revision || 0) + 1,
    }));
    setReviews(false);
  };
  useEffect(() => {
    let mounted = true;
    const offNotificationOpen = api.onNotificationOpen?.((target) => {
      lastNotificationOpen.current = target;
      setNotificationOpen(target);
    });
    const startComposition = (event: Event) => {
      activeComposition.current = event.target;
    };
    const stopComposition = (event: Event) => {
      if (activeComposition.current === event.target)
        activeComposition.current = null;
    };
    document.addEventListener("compositionstart", startComposition, true);
    document.addEventListener("compositionend", stopComposition, true);
    document.addEventListener("focusout", stopComposition, true);
    const off = api.onFrame(({ id, frame: f }) => {
        const old = live(id),
          prev = old.lastSeq;
        frame(id, f);
        const next = live(id);
        if (
          f.kind === "event" &&
          f.seq > prev &&
          (f.event.type === "edit_committed" || f.event.type === "edit_failed")
        ) {
          const event = f.event;
          const owner =
            editConnections.current.get(id) ??
            Object.values(viewRefs.current).find((view) => view.sid === id);
          const operation =
            owner &&
            uiCurrent.current.pendingSentEdits?.find(
              (record) =>
                record.projectId === owner.pid &&
                record.threadId === event.thread &&
                record.operationId === event.operationId &&
                record.inputId === event.inputId,
            );
          if (operation) {
            const receipt: EditInputReceipt =
              event.type === "edit_committed" &&
              positiveSequence(event.sequence)
                ? { status: "committed", sequence: event.sequence }
                : event.type === "edit_failed" &&
                    event.status === "not_committed"
                  ? {
                      status: "not_committed",
                      code:
                        typeof event.code === "string" ? event.code : undefined,
                    }
                  : { status: "unknown" };
            onEditReceipt.current(id, receipt, operation);
          }
        }
        if (
          f.kind === "event" &&
          f.seq > prev &&
          (f.event.type === "input_recorded" ||
            f.event.type === "turn_completed" ||
            f.event.type === "turn_result" ||
            f.event.type === "edit_committed")
        )
          refreshMessageActions(id);
        if (f.kind === "disconnected") {
          const owner = editConnections.current.get(id);
          const thread = old.thread || owner?.tid;
          const pending = owner && thread && pendingSentEdit(owner.pid, thread);
          if (pending)
            editObservers.current.get(pending.operationId)?.({
              status: "unknown",
            });
        }
        if (
          f.kind === "event" &&
          f.seq > prev &&
          f.event.type === "turn_started" &&
          f.event.task_kind === "compact"
        )
          ackCompact.current(id);
        if (f.kind === "event" && f.seq > prev)
          inputDelivery.acceptDurableEvent(id, f.event);
        if (!old.thread && next.thread) {
          const v = Object.values(viewRefs.current).find((v) => v.sid === id);
          if (v && !v.tid) {
            const from = v.key,
              to = byThread(v.pid, next.thread);
            if (
              uiCurrent.current.drafts[from] ||
              uiCurrent.current.pendingInputs?.[from]?.length
            )
              setLocal((o) => {
                const next = o.drafts[to]
                  ? o
                  : withDraft(o, to, o.drafts[from], o.draftSkills?.[from]);
                const pendingInputs = { ...next.pendingInputs };
                if (pendingInputs[from]?.length) {
                  pendingInputs[to] = [
                    ...(pendingInputs[to] ?? []),
                    ...pendingInputs[from],
                  ];
                  delete pendingInputs[from];
                }
                return { ...withDraft(next, from, ""), pendingInputs };
              });
          }
        }
        if (
          f.kind === "event" &&
          (f.event.type === "command_activity" ||
            f.event.type === "collaboration_result_offer" ||
            f.event.type === "peer_thread_offer") &&
          f.seq > prev
        )
          queueMicrotask(() => resumeIdleFollowup.current(id));
        if (f.kind === "event" && f.seq > prev) {
          if (f.event.type === "peer_thread_dispatched") {
            const target = f.event.target_project as Project | undefined;
            if (target) showPeerProject(target, f.event.created === true);
          } else if (f.event.type === "turn_result" && next.peerThreadOwner) {
            const target = next.peerThreadOwner.projectId;
            // The reply and first local conversation title are now durable.
            invalidateList(target);
            void page(target, 0, true);
          }
        }
        if (f.kind === "disconnected") peerOwnerConnections.current.delete(id);
        if (f.kind === "event" && f.seq > prev) {
          if (next.peerThreadOwner)
            peerOwnerConnections.current.set(id, next.peerThreadOwner);
          const selected = selectedPeerTarget.current;
          if (
            f.event.type === "peer_thread_passive" &&
            selected &&
            f.event.target_thread_id === selected.thread &&
            f.event.target_repo === selected.repo
          )
            setPassiveRevision((n) => n + 1);
        }
        const action = dispatchPolicy(f, prev);
        if (action !== "none")
          onTerminal.current(
            id,
            action === "next",
            f.kind === "event" && f.event.outcome === "cancelled",
          );
      }),
      bad = onBadge(() => revision((i) => i + 1));
    const offDisplay = api.onDesktopDisplay?.((notice) => {
      void (async () => {
        if (
          !mounted ||
          !(await api.claimDesktopDisplay(notice.connection, notice.id))
        )
          return;
        const outcome = mounted
          ? await presentDisplay.current(notice)
          : "client_unavailable";
        if (outcome === null) return;
        await api.acknowledgeDesktopDisplay(
          notice.connection,
          notice.id,
          outcome,
        );
      })().catch(() => {});
    });
    const restoredUI = api
      .readUI()
      .then((saved) => {
        if (mounted) {
          const unreconciled = Object.values(saved.pendingInputs ?? {}).some(
            (items) => items.length,
          );
          const recovered = queueSteerAfterRestart(
            recoverAfterRestart(
              assignQueueIds(saved, () => crypto.randomUUID()),
            ),
          );
          uiCurrent.current = recovered;
          setUi(recovered);
          if (saved.pendingForks?.length)
            setCatalogNotice(
              translate(
                "有尚未确认的分叉操作。可从原会话菜单重试核对，不会自动创建新会话。",
                "A fork result is unconfirmed. Retry from the source conversation menu to reconcile it; no new conversation is created automatically.",
                "有尚未確認的分叉操作。可從原對話選單重試核對，不會自動建立新對話。",
              ),
              "persistent",
            );
          if (unreconciled)
            fail(
              composerCopy(
                "上次未收到记录回执的输入已放回草稿。请先核对历史；不会自动重发。",
              ),
            );
          uiLoaded.current = true;
        }
      })
      .catch((e) => {
        if (mounted)
          fail(
            "无法读取已保存的桌面状态；当前更改只保留在本次窗口。" +
              apiError(e),
          );
      });
    void Promise.all([restoredUI, api.projects()])
      .then(([, ps]) => ps)
      .then(async (ps) => {
        if (!mounted) return;
        setProjects(ps);
        const last = checkedLastView(uiCurrent.current.lastView);
        const project = ps.find((entry) => entry.id === last?.projectId);
        if (!project) {
          if (ps[0]) navigateProject(ps[0]);
          return;
        }
        if (last?.threadId) {
          // An initial read of the exact last visible record never opens a
          // writer, resumes the Agent, or dispatches queued drafts.
          const restored = await openHistorical(
            project,
            last.threadId,
            "",
            false,
            true,
          );
          if (!mounted || restored) return;
          setCatalogNotice(
            "未能打开上次的会话。原记录和草稿未改动，可从项目的会话列表重试。",
            "persistent",
          );
        }
        navigateProject(project, true, last?.draftKey);
      })
      .catch((e) => mounted && fail(apiError(e)))
      .finally(() => {
        if (mounted) setHydrated(true);
      });
    const beforeClose = api.onBeforeClose(uiPersistence.snapshotForClose);
    const flush = uiPersistence.flushOnPageHide;
    window.addEventListener("pagehide", flush);
    return () => {
      mounted = false;
      offNotificationOpen?.();
      offDisplay?.();
      document.removeEventListener("compositionstart", startComposition, true);
      document.removeEventListener("compositionend", stopComposition, true);
      document.removeEventListener("focusout", stopComposition, true);
      off();
      bad();
      beforeClose();
      window.removeEventListener("pagehide", flush);
      flush();
    };
  }, []);
  useEffect(() => {
    cssTheme(ui.theme);
  }, [ui.theme]);
  useLayoutEffect(() => {
    const styles = document.documentElement.style;
    styles.setProperty(
      "--desktop-ui-font",
      `${ui.uiFontSize ?? uiFont.default}px`,
    );
    styles.setProperty(
      "--desktop-code-font",
      `${ui.codeFontSize ?? codeFont.default}px`,
    );
    document.documentElement.toggleAttribute(
      "data-desktop-ui-scaled",
      (ui.uiFontSize ?? uiFont.default) !== uiFont.default,
    );
    document.documentElement.toggleAttribute(
      "data-desktop-code-scaled",
      (ui.codeFontSize ?? codeFont.default) !== codeFont.default,
    );
  }, [ui.uiFontSize, ui.codeFontSize]);
  useEffect(() => {
    if (pid) refreshProject(pid, true);
  }, [pid]);
  useEffect(() => {
    const focus = () => {
      if (!hydrated) return;
      void discoverProjects();
      if (pid) refreshProject(pid);
    };
    window.addEventListener("focus", focus);
    return () => window.removeEventListener("focus", focus);
  }, [pid, historyBusy, isAdd, hydrated]);
  useEffect(() => {
    if (!hydrated) return;
    let stopped = false;
    let busy = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const schedule = () => {
      if (!stopped) timer = setTimeout(pulse, 4000);
    };
    const pulse = async () => {
      if (stopped || busy) return;
      clearTimeout(timer);
      if (document.visibilityState === "hidden") {
        schedule();
        return;
      }
      busy = true;
      try {
        await synchronizeCatalog.current();
      } finally {
        busy = false;
        schedule();
      }
    };
    const visibility = () => {
      if (document.visibilityState === "visible") void pulse();
    };
    schedule();
    document.addEventListener("visibilitychange", visibility);
    return () => {
      stopped = true;
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", visibility);
    };
  }, [hydrated]);
  const settingsProject =
    settingsRoute && p && p.id === settingsRoute.projectId ? p : undefined;
  const settingsView = settingsRoute?.viewKey
    ? views[settingsRoute.viewKey]
    : undefined;
  const settingsSid =
    settingsView?.pid === settingsProject?.id ? settingsView?.sid : undefined;
  const settingsSession = settingsSid ? live(settingsSid) : undefined;
  const permissionScope =
    settingsRoute?.section === "permissions" ? settingsProject?.id : undefined;
  const closeSettingsBlocked =
    modelExitBlocked || permissionSaving || isAdd || mcpBusy;
  const openSettings = (
    origin?: HTMLElement,
    modelServiceId?: string,
    section: SettingsSection = "general",
  ) => {
    if (!hydrated || settingsRoute || dlg) return;
    setWorkspaceOpenProblem("");
    setSettingsRoute({
      projectId: p?.id,
      viewKey: visibleView?.key,
      section: modelServiceId ? "models" : section,
      modelServiceId,
      drawerWasOpen: drawerOpen,
      origin:
        origin ??
        (document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null),
    });
  };
  const closeSettings = () => {
    if (!settingsRoute || closeSettingsBlocked || dlg) return;
    const { origin, viewKey, drawerWasOpen } = settingsRoute;
    // A wide sidebar isn't a foreground drawer. Resizing while in settings
    // must not open a new drawer and take focus from the original composer.
    if (window.innerWidth <= 750 && !drawerWasOpen) openNav(false);
    setSettingsRoute(undefined);
    requestAnimationFrame(() => {
      const workbench = shell.current;
      if (!workbench || workbench.inert) return;
      const active = document.activeElement;
      if (active && active !== document.body && workbench.contains(active)) {
        // A newly opened narrow drawer has already reclaimed focus after the
        // route change. Restore the old button if it is within that drawer.
        if (!workbench.hasAttribute("data-nav-drawer")) return;
      }
      const usable = (el: HTMLElement | null) =>
        !!el?.isConnected &&
        el !== document.body &&
        !el.matches(":disabled") &&
        !el.closest("[inert], [hidden]") &&
        el.getClientRects().length > 0 &&
        getComputedStyle(el).visibility === "visible";
      const composer =
        liveSelection.current.sel === viewKey
          ? workbench.querySelector<HTMLTextAreaElement>(
              '[data-testid="composer-input"]',
            )
          : null;
      const first = [origin, composer, sidebarToggle.current].find(usable);
      first?.focus({ preventScroll: true });
    });
  };

  useEffect(() => {
    const f = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229 || e.defaultPrevented) return;
      if (e.target instanceof Element && e.target.closest(".local-terminal"))
        return;
      if (settingsRoute) {
        // Modal editors and the rename dialog own Escape before this route.
        if (document.querySelector("dialog:modal")) return;
        if (e.key === "Escape") {
          e.preventDefault();
          closeSettings();
        } else if (
          (e.metaKey || e.ctrlKey) &&
          ["b", "f", "k", ","].includes(e.key.toLowerCase())
        ) {
          e.preventDefault();
        }
        return;
      }
      if (rightOpen && rightModal) return; // native dialog owns focus and Escape
      if (drawerOpen) {
        if (dlg) return; // a native dialog is above the foreground drawer
        if (e.key === "Escape") {
          e.preventDefault();
          openNav(false);
          return;
        }
        if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "f") {
          e.preventDefault();
          return;
        }
      }
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        dialog("search");
      } else if ((e.metaKey || e.ctrlKey) && e.key === ",") {
        e.preventDefault();
        openSettings();
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b") {
        e.preventDefault();
        openNav((x) => !x);
      } else if (e.key === "Escape" && !dlg) {
        if (rightExpanded) {
          e.preventDefault();
          workspace.setExpanded(false);
        } else if (rightOpen) closeWorkspace();
        else if (window.innerWidth <= 750) openNav(false);
      }
    };
    window.addEventListener("keydown", f);
    return () => window.removeEventListener("keydown", f);
  }, [
    dlg,
    drawerOpen,
    reviews,
    rightOpen,
    rightExpanded,
    rightModal,
    workspaceScope,
    hydrated,
    settingsRoute,
    closeSettingsBlocked,
    p?.id,
    visibleView?.key,
  ]);
  const acceptSettings = (projectId: string, value: Settings) => {
    setSettings(value);
    setComposerSettings({ projectId, value });
  };
  useEffect(() => {
    const seq = ++settingReq.current;
    if (!permissionScope) return;
    setSettingsBusy(true);
    setSettings(null);
    setSettingsProblem("");
    void api
      .settings(permissionScope)
      .then((r) => {
        if (settingReq.current === seq) acceptSettings(permissionScope, r);
      })
      .catch((e) => {
        if (settingReq.current === seq) setSettingsProblem(apiError(e));
      })
      .finally(() => {
        if (settingReq.current === seq) setSettingsBusy(false);
      });
  }, [permissionScope, settingsRetry]);
  const changePermission = async (mode: SettingsPermissionMode) => {
    if (!settingsProject || !settings || settingsBusy) return;
    const projectId = settingsProject.id;
    const seq = ++settingReq.current;
    setSettingsBusy(true);
    setPermissionSaving(true);
    setSettingsProblem("");
    try {
      const r = await api.setPermission(projectId, mode, settings.version);
      // Both tabs edit the same versioned configuration; don't require a
      // manual model reload after this app successfully changes permission.
      setPermissionSharedVersion(r.version);
      if (seq === settingReq.current) {
        acceptSettings(projectId, r);
      }
    } catch (e) {
      if (seq === settingReq.current) {
        setSettingsProblem(apiError(e));
        try {
          const updated = await api.settings(projectId);
          if (seq === settingReq.current) acceptSettings(projectId, updated);
        } catch {}
      }
    } finally {
      setPermissionSaving(false);
      if (seq === settingReq.current) setSettingsBusy(false);
    }
  };
  const changeBackgroundNotifications = async (enabled: boolean) => {
    if (!uiLoaded.current || notificationWriteInFlight.current) return;
    notificationWriteInFlight.current = true;
    setNotificationSaving(true);
    setNotificationProblem("");
    try {
      await api.setBackgroundNotifications(enabled);
      // Successful host persistence is authoritative; do not enqueue a
      // second generic renderer save or overwrite drafts edited meanwhile.
      const next = { ...uiCurrent.current, backgroundNotifications: enabled };
      uiCurrent.current = next;
      setUi(next);
    } catch {
      setNotificationProblem(
        "无法保存通知设置，仍使用上一次保存的选项。请重试。",
      );
    } finally {
      notificationWriteInFlight.current = false;
      setNotificationSaving(false);
    }
  };
  const add = async (
    fromComposer = false,
    settingsPick?: { chosen: () => void; failed: () => void },
  ) => {
    if (isAdd || removing.current) return;
    const origin = liveSelection.current;
    adding(true);
    registryEpoch.current++;
    try {
      const q = await api.chooseProject();
      if (q) {
        settingsPick?.chosen();
        removedProjects.current.delete(q.id);
        setProjects((ps) => (ps.some((p) => p.id === q.id) ? ps : [...ps, q]));
        const inOriginalView =
          liveSelection.current.sel === origin.sel &&
          liveSelection.current.pid === origin.pid;
        if (!fromComposer || inOriginalView) {
          const key = navigateProject(q, fromComposer);
          if (fromComposer || settingsPick) {
            setFocusConversation((old) => ({
              key,
              revision: (old?.revision || 0) + 1,
            }));
          }
          setReviews(false);
        }
        refreshProject(q.id, true);
      }
    } catch (e) {
      if (settingsPick) settingsPick.failed();
      else fail(apiError(e));
    } finally {
      adding(false);
    }
  };
  const openPeerThread = async (thread: string, workspace: string) => {
    try {
      const target = await api.peerThreadTarget(thread, workspace);
      removedProjects.current.delete(target.project.id);
      setProjects((ps) =>
        ps.some((p) => p.id === target.project.id)
          ? ps
          : [...ps, target.project],
      );
      if (await openHistorical(target.project, target.threadId, "")) {
        if (target.session)
          patchView(byThread(target.project.id, target.threadId), (v) => ({
            ...v,
            sid: target.session!.id,
            workingModel: v.sid===target.session!.id?v.workingModel:target.session!.workingModel,
            writerConflict:false,
          }));
      }
    } catch (error) {
      fail(apiError(error));
    }
  };
  const openHistorical = async (
    proj: Project,
    id: string,
    label: string,
    archived = false,
    startup = false,
  ) => {
    if (!canReadProject(proj.id)) return false;
    clearArchiveFailure(proj.id, id, true);
    setPid(proj.id);
    dialog("");
    if (window.innerWidth <= 750) openNav(false);
    const known = Object.values(viewRefs.current).find(
      (v) =>
        v.pid === proj.id &&
        (v.tid === id || (v.sid && live(v.sid).thread === id)),
    );
    const key = known?.key || byThread(proj.id, id);
    selectView(proj.id, key, !archived && known?.archiveState !== "archived");
    if (known?.sid && live(known.sid).status !== "closed") return true;
    const valid = knownLifetime(proj.id);
    const current = stateEpoch.current.begin(byThread(proj.id, id));
    setViews((old) => ({
      ...old,
      [key]: {
        ...old[key],
        key,
        pid: proj.id,
        tid: id,
        sid: undefined,
        label,
        archiveState: archived ? "archived" : old[key]?.archiveState,
        writerConflict: false,
      },
    }));
    busyHist((b) => ({ ...b, [key]: true }));
    try {
      const h = await api.history(proj.id, id, undefined, 60);
      if (!valid()) return false;
      patchView(key, (x) => ({
        ...x,
        base: h,
        editHistoryBefore: undefined,
        error: "",
        writerConflict: Boolean(h.occupied),
        archiveState: current()
          ? h.archiveState || (archived ? "archived" : "active")
          : x.archiveState,
      }));
      return true;
    } catch (e) {
      if (valid() && current()) {
        if (startup) {
          setViews((old) => {
            const next = { ...old };
            delete next[key];
            return next;
          });
        } else patchView(key, (x) => ({ ...x, error: apiError(e) }));
      }
      return false;
    } finally {
      if (valid()) busyHist((b) => ({ ...b, [key]: false }));
    }
  };
  const previous = async () => {
    if (
      !v ||
      !v.tid ||
      v.base?.before == null ||
      historyBusy[sel] ||
      !canReadProject(v.pid)
    )
      return;
    const key = v.key;
    const valid = knownLifetime(v.pid);
    const current = stateEpoch.current.begin(byThread(v.pid, v.tid));
    busyHist((o) => ({ ...o, [key]: true }));
    try {
      const h = await api.history(
        v.pid,
        v.tid,
        v.base.before,
        60,
        v.editHistoryBefore,
      );
      if (valid())
        patchView(key, (old) => ({
          ...old,
          archiveState: current()
            ? h.archiveState || old.archiveState
            : old.archiveState,
          base: {
            archiveState: h.archiveState || old.base?.archiveState,
            forkOrigin: h.forkOrigin ?? old.base?.forkOrigin,
            before: h.before,
            entries: [...h.entries, ...(old.base?.entries || [])],
          },
        }));
    } catch (e) {
      if (valid()) patchView(key, (old) => ({ ...old, error: apiError(e) }));
    } finally {
      if (valid()) busyHist((o) => ({ ...o, [key]: false }));
    }
  };
  const selectComposerProject = (id: string) => {
    if (!canReadProject(id) || !v || v.busy || locks.current.has(v.key)) return;
    const pr = projects.find((row) => row.id === id);
    if (!pr) return;
    const key = navigateProject(pr, true);
    refreshProject(id, true);
    setFocusConversation((old) => ({
      key,
      revision: (old?.revision || 0) + 1,
    }));
    setReviews(false);
  };
  const changeWorkingModel = async (
    profile: string,
    revision: string,
    reasoning?: WorkingReasoning,
  ): Promise<string | undefined> => {
    if (
      !v ||
      locks.current.has(v.key) ||
      !canReadProject(v.pid) ||
      (v.archiveState && v.archiveState !== "active") ||
      (v.sid && !["closed", "idle"].includes(live(v.sid).status))
    )
      throw Error("turn_busy");
    const origin = v;
    locks.current.add(origin.key);
    patchView(origin.key, (view) => ({ ...view, busy: true, error: "" }));
    let openedId: string | undefined;
    try {
      const active =
        origin.sid && live(origin.sid).status !== "closed"
          ? origin.sid
          : undefined;
      const tid =
        origin.tid || (origin.sid && live(origin.sid).thread) || undefined;
      const sid =
        active ||
        (openedId = (
          await api.openSession(
            origin.pid,
            tid,
            tid ? undefined : profile,
            tid ? undefined : (origin.draftPermission ?? workbenchPermission),
            origin.key,
          )
        ).id);
      const result = await api.selectModel(sid, profile, revision, reasoning);
      if (result.replaced) {
        const current = live(sid);
        // The same peer fenced a new Rust writer generation after its prior turn.
        put(sid, {
          ...current,
          observedModel: null,
          contextMeasurement: null,
          contextCompaction: null,
        });
      }
      if (result.problem || !result.workingModel) {
        if (active && result.problem === "model_selection_restore_failed") {
          const tid = origin.tid || live(sid).thread || undefined;
          await api.release(sid).catch(() => {});
          const base = tid
            ? await api
                .history(origin.pid, tid, undefined, 60)
                .catch(() => undefined)
            : undefined;
          patchView(origin.key, (view) => ({
            ...view,
            sid: undefined,
            tid,
            workingModel: undefined,
            base: base ?? view.base,
          }));
          forget(sid);
        }
        throw Error(result.problem || "model_selection_rejected");
      }
      setWorkbenchModel(result.workingModel);
      patchView(origin.key, (view) => ({
        ...view,
        sid,
        workingModel: result.workingModel ?? undefined,
        modelSetupFailure: false,
        writerConflict: false,
      }));
      openedId = undefined; // now owned by this view's normal release path
      return result.remembered
        ? undefined
        : tid
          ? translate(
              "当前会话的模型已保存，但未能更新新对话的默认选择。",
              "This conversation’s model was saved, but the default for new conversations was not updated.",
              "目前對話的模型已儲存，但無法更新新對話的預設選擇。",
            )
          : "已切换模型，但无法保存新对话的默认选择。";
    } catch (error) {
      if (isWriterConflict(errText(error)) && origin.tid)
        patchView(origin.key, (view) => ({ ...view, writerConflict: true }));
      throw error;
    } finally {
      if (openedId) await api.release(openedId).catch(() => {});
      locks.current.delete(origin.key);
      patchView(origin.key, (view) => ({ ...view, busy: false }));
    }
  };
  const changeComposerPermission = async (
    mode: PermissionMode,
    observed?: PermissionState | { mode: PermissionMode },
  ) => {
    if (
      !v ||
      locks.current.has(v.key) ||
      !canReadProject(v.pid) ||
      (v.archiveState && v.archiveState !== "active")
    )
      throw Error("turn_busy");
    const origin = v;
    const current = live(origin.sid || "");
    const active = current.status !== "closed" ? origin.sid : undefined;
    const tid = origin.tid || current.thread;
    if (tid && archiveJobs.current.has(byThread(v.pid, tid)))
      throw Error("turn_busy");
    if (active && current.asks.length) throw Error("approval_pending");
    locks.current.add(origin.key);
    let openedId: string | undefined;
    try {
      if (!active && !tid) {
        const choice = await api.chooseDraftPermission(mode);
        setWorkbenchPermission(choice);
        patchView(origin.key, (view) => ({ ...view, draftPermission: choice }));
        return;
      }
      if (!observed) throw Error("stale_version");
      let sid = active;
      if (!sid) {
        const reopened = await api.openSession(
          origin.pid,
          tid,
          undefined,
          undefined,
          origin.key,
        );
        sid = openedId = reopened.id;
      }
      const expected =
        active && "version" in observed
          ? observed
          : await api.sessionPermission(sid);
      if (expected.mode !== observed.mode) throw Error("stale_version");
      const choice =
        !tid && expected.mode === mode
          ? await api.chooseDraftPermission(mode)
          : (await api.setSessionPermission(sid, mode, expected.version))
              .choice;
      setWorkbenchPermission(choice);
      patchView(origin.key, (view) => ({
        ...view,
        draftPermission: tid ? undefined : choice,
      }));
    } catch (error) {
      if (isWriterConflict(errText(error)) && tid)
        patchView(origin.key, (view) => ({ ...view, writerConflict: true }));
      throw error;
    } finally {
      if (openedId) {
        await api.release(openedId).catch(() => {});
        forget(openedId);
      }
      patchView(origin.key, (view) => ({
        ...view,
        permissionRevision: (view.permissionRevision ?? 0) + 1,
      }));
      locks.current.delete(origin.key);
    }
  };
  const prepareDraftImages = async (source: ImageDraftSource) => {
    if (
      !v ||
      !p ||
      v.busy ||
      locks.current.has(v.key) ||
      (v.archiveState && v.archiveState !== "active")
    )
      return;
    const state = v.sid && live(v.sid);
    const key = v.key;
    await imageDrafts.prepare(
      key,
      {
        projectId: v.pid,
        threadId: v.tid || (state && state.thread) || undefined,
      },
      source,
      (error) => patchView(key, (view) => ({ ...view, error })),
    );
  };
  const commitSentEdit = async (
    origin: View,
    project: Project,
    threadId: string,
    request: EditInputCommit,
    draftId: string,
  ): Promise<EditInputReceipt> => {
    if (
      !uiLoaded.current ||
      !canReadProject(project.id) ||
      locks.current.has(origin.key) ||
      !!(
        origin.sid &&
        (queueLocks.current.has(origin.sid) ||
          inputDelivery.isWaiting(origin.sid))
      ) ||
      pendingSentEdit(project.id, threadId) ||
      archiveJobs.current.has(byThread(project.id, threadId)) ||
      (origin.archiveState && origin.archiveState !== "active")
    )
      throw Error("edit_pending_turn");
    if ((uiCurrent.current.pendingSentEdits?.length ?? 0) >= 16)
      throw Error("edit_pending_limit");

    const operation = {
      projectId: project.id,
      threadId,
      operationId: request.operationId,
      inputId: request.inputId,
    };
    locks.current.add(origin.key);
    patchView(origin.key, (view) => ({ ...view, busy: true, error: "" }));
    let attempted = false;
    let sid = origin.sid;
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      if (!sid || live(sid).status === "closed") {
        const opened = await api.openSession(
          project.id,
          threadId,
          undefined,
          undefined,
          origin.key,
        );
        sid = opened.id;
        patchView(origin.key, (view) => ({
          ...view,
          sid,
          tid: threadId,
          workingModel: opened.workingModel,
        }));
      }
      const connection = sid;
      editConnections.current.set(connection, origin);
      const recorded = new Promise<EditInputReceipt>((resolve) => {
        editObservers.current.set(operation.operationId, resolve);
        timer = setTimeout(() => resolve({ status: "unknown" }), 30_000);
      });
      setLocal((state) => ({
        ...state,
        pendingSentEdits: [...(state.pendingSentEdits || []), operation],
      }));
      await persistDelivery();
      armed.current.delete(connection);
      queueDue.current.delete(connection);
      attempted = true;
      let reply: EditInputReceipt;
      try {
        const accepted = await api.editInputCommit(
          project.id,
          threadId,
          connection,
          draftId,
          request,
          JSON.stringify([project.id, project.path, origin.key]),
        );
        reply = accepted.receipt ?? (await recorded);
      } catch (error) {
        const code = errText(error);
        // These responses are verified rejections before starting; transport
        // failure and storage ambiguity still require a read-only receipt.
        if (
          /^(edit_(invalid_source|invalid_input|target_changed|not_supported|pending_turn|attachment_unavailable|conflicting_operation|sidecar_unsupported)|model_images_unsupported|image_draft_unavailable|input_too_large|requests_in_flight)$/.test(
            code,
          )
        )
          reply = { status: "not_committed", code };
        else
          reply = await api.editInputReceipt(
            project.id,
            threadId,
            operation.operationId,
            operation.inputId,
          );
      }

      if (reply.status === "committed") {
        await syncCommittedEdit(origin, operation, reply.sequence, connection);
      } else if (reply.status === "not_committed")
        await settleSentEdit(operation);
      return reply;
    } catch (error) {
      if (!attempted) await settleSentEdit(operation);
      else return { status: "unknown" };
      throw error;
    } finally {
      clearTimeout(timer);
      editObservers.current.delete(operation.operationId);
      if (sid) editConnections.current.delete(sid);
      locks.current.delete(origin.key);
      patchView(origin.key, (view) => ({ ...view, busy: false }));
    }
  };
  const execute = async (text?: string, annotationRows?: AnnotationSubmission, plainText = text) => {
    if (
      !v ||
      !p ||
      locks.current.has(v.key) ||
      !canReadProject(v.pid) ||
      (v.archiveState && v.archiveState !== "active") ||
      (v.tid &&
        (archiveJobs.current.has(byThread(v.pid, v.tid)) ||
          pendingSentEdit(v.pid, v.tid))) ||
      (v.sid && pendingSentEdit(v.pid, live(v.sid).thread))
    )
      return;
    const origin = v,
      k = origin.key,
      storedKey = sourceDraftKey(origin),
      originalVersion = draftVersions.current.get(sourceDraftKey(origin));
    const skills = uiCurrent.current.draftSkills?.[storedKey];
    const hasImages = text !== undefined && imageDrafts.rows(k).length > 0;
    if (hasImages && imageDrafts.rows(k).some((row) => row.status !== "ready"))
      return;
    if (origin.tid) clearArchiveFailure(origin.pid, origin.tid, true);
    locks.current.add(k);
    patchView(k, (o) => ({
      ...o,
      busy: true,
      error: "",
      modelSetupFailure: false,
      writerConflict: false,
    }));
    try {
      let sid = origin.sid;
      const tid = origin.tid || (sid && live(sid).thread) || undefined;
      const draftPermission = tid
        ? undefined
        : (origin.draftPermission ?? workbenchPermission);
      if (!sid || live(sid).status === "closed") {
        const opened: Session = await api.openSession(
          origin.pid,
          tid,
          tid ? undefined : workbenchModel?.profile,
          draftPermission,
          origin.key,
        );
        sid = opened.id;
        patchView(k, (o) => ({
          ...o,
          sid,
          tid: opened.threadId || o.tid,
          workingModel: opened.workingModel,
        }));
        const restored = opened.threadId || origin.tid;
        if (restored) {
          try {
            const base = await api.history(origin.pid, restored, undefined, 60);
            patchView(k, (o) => ({ ...o, base, editHistoryBefore: undefined }));
          } catch (e) {
            patchView(k, (o) => ({ ...o, error: apiError(e) }));
          }
        }
      }
      if (text !== undefined) {
        const l = live(sid),
          inputId = crypto.randomUUID();
        const actual = sourceDraftKey({ ...origin, sid });
        const input = {
          id: inputId,
          sessionId: sid,
          text,
          skills,
          isSteer: l.turn !== null && l.status === "running",
          images: hasImages
            ? imageDrafts.rows(k).map((row) => row.image!.ref)
            : undefined,
        };
        if (annotationRows?.length && !annotationDrafts.current(annotationRows)) throw Error("annotation_draft_changed");
        setLocal((state) => {
          const reserved = reserveInput(state, actual, input);
          return draftVersions.current.get(storedKey) === originalVersion
            ? reserved
            : {
                ...reserved,
                drafts: state.drafts,
                draftSkills: state.draftSkills,
              };
        });
        if (annotationRows?.length) annotationDrafts.claim(sid, inputId, annotationRows);
        if (annotationRows?.length && draftVersions.current.get(storedKey) === originalVersion) setLocal(state => state.drafts[storedKey] === plainText ? withDraft(state, storedKey, "") : state);
        // The original new-draft key may have just migrated to a thread key.
        if (
          actual !== storedKey &&
          draftVersions.current.get(storedKey) === originalVersion
        )
          setLocal((state) =>
            state.drafts[storedKey] === text
              ? withDraft(state, storedKey, "")
              : state,
          );
        if (input.isSteer)
          put(
            sid,
            previewSteer(live(sid), l.turn!, inputId, text, input.images),
          );
        if (hasImages) imageDrafts.move(k, "input:" + inputId);
        const imageKeys = hasImages
          ? imageDrafts.reserve("input:" + inputId, sid, inputId)
          : [];
        inputDelivery.beginAttempt(sid, input.isSteer ? undefined : inputId);
        try {
          await persistDelivery();
          if (input.isSteer)
            await api.steer(
              sid,
              l.turn!,
              text,
              draftSkillReferences(skills),
              inputId,
              imageKeys.length ? imageKeys : undefined,
            );
          else
            await api.send(
              sid,
              text,
              draftSkillReferences(skills),
              l.thread ? undefined : draftPermission,
              inputId,
              JSON.stringify([p.id, p.path, origin.key]),
              imageKeys.length ? imageKeys : undefined,
            );
          if (skills?.length && !input.isSteer)
            submittedSkills.current.set(sid, { text, skills });
        } catch (error) {
          if (!input.isSteer) inputDelivery.forgetManualStart(sid, inputId);
          imageDrafts.failed(sid, inputId);
          if (input.isSteer) put(sid, removePendingSteer(live(sid), inputId));
          setLocal((state) => recoverDelivery(state, sid, undefined, inputId));
          throw error;
        } finally {
          const terminal = inputDelivery.finishAttempt(sid);
          if (terminal !== undefined)
            onTerminal.current(sid, terminal.success, terminal.cancelled);
        }
      }
      return sid;
    } catch (e) {
      const raw = errText(e);
      if (isWriterConflict(raw) && origin.tid) {
        patchView(k, (o) => ({ ...o, error: "", writerConflict: true }));
      } else if (
        /thread_archived|invalid_archive_state/.test(raw) &&
        origin.tid
      ) {
        stateEpoch.current.invalidate(byThread(origin.pid, origin.tid));
        patchView(k, (o) => ({
          ...o,
          archiveState: /thread_archived/.test(raw)
            ? "archived"
            : "unavailable",
          error: "",
        }));
        if (/thread_archived/.test(raw))
          removeActiveRow(origin.pid, origin.tid);
        void page(origin.pid);
      } else
        patchView(k, (o) => ({
          ...o,
          error: apiError(e),
          modelSetupFailure: missingModelSetup(raw),
        }));
    } finally {
      locks.current.delete(k);
      patchView(k, (o) => ({ ...o, busy: false }));
    }
  };
  const releaseView = async (origin: View, sid: string) => {
    const { key } = origin;
    const t = origin.tid || live(sid).thread;
    armed.current.delete(sid);
    queueDue.current.delete(sid);
    await api.release(sid);
    clearManualStarts(sid);
    const draftKey = sourceDraftKey({ ...origin, sid });
    const claim = uiCurrent.current.queuedSteers?.[draftKey];
    if (claim?.connection === sid) {
      setLocal((state) =>
        settleQueueSteer(state, draftKey, claim, "uncertain"),
      );
      void persistDelivery().catch((error) => fail(apiError(error)));
    }
    holdQueueOnTerminal.current.delete(sid);
    submittedSkills.current.delete(sid);
    steeredSkills.current.delete(sid);
    if (t) {
      patchView(key, (o) => ({
        ...o,
        sid: undefined,
        tid: t,
        label: o.label || live(sid).title,
        base: undefined,
        editHistoryBefore: undefined,
      }));
      try {
        const base = await api.history(origin.pid, t, undefined, 60);
        patchView(key, (o) => ({
          ...o,
          base,
          archiveState: base.archiveState || o.archiveState,
        }));
      } catch (e) {
        patchView(key, (o) => ({ ...o, error: apiError(e) }));
      }
    } else patchView(key, (o) => ({ ...o, sid: undefined }));
    forget(sid);
  };
  const release = async (projectId: string, key: string, sid: string) => {
    const selected = liveSelection.current;
    const owner = viewRefs.current[key];
    if (
      selected.pid !== projectId ||
      selected.sel !== key ||
      owner?.pid !== projectId ||
      owner.sid !== sid ||
      sessionReleaseState(owner) !== "ready" ||
      locks.current.has(key)
    )
      return;
    const focus = document.activeElement;
    const focusSelector = focus?.matches(".nav-thread-wrap > .nav-thread-more")
      ? ".nav-thread-wrap.active > .nav-thread-more"
      : focus?.matches(".nav-thread-wrap > .thread-row")
        ? ".nav-thread-wrap.active > .thread-row"
        : undefined;
    locks.current.add(key);
    patchView(key, (o) => ({ ...o, busy: true, error: "" }));
    try {
      await releaseView(owner, sid);
      void page(projectId, 0, false).then(() => {
        if (!focusSelector) return;
        requestAnimationFrame(() => {
          const current = liveSelection.current;
          if (
            !focus?.isConnected &&
            document.activeElement === document.body &&
            current.pid === projectId &&
            current.sel === key
          )
            shell.current
              ?.querySelector<HTMLElement>(focusSelector)
              ?.focus({ preventScroll: true });
        });
      });
    } catch (e) {
      patchView(key, (o) => ({ ...o, error: apiError(e) }));
    } finally {
      locks.current.delete(key);
      patchView(key, (o) => ({ ...o, busy: false }));
    }
  };
  const queueFor = (key: string) => queueItems(uiCurrent.current, key);
  const setQueue = (
    key: string,
    fn: (items: DesktopQueueItem[]) => DesktopQueueItem[],
    clearDraft = false,
  ) =>
    setLocal((state) => {
      const next = withQueue(state, key, fn(queueItems(state, key)));
      return clearDraft ? withDraft(next, key, "") : next;
    });
  // Dispatch is bound to an explicitly armed live session, never to the currently selected project.
  // Restart, failed/cancelled turns, or losing the writer disarm; persisted items remain drafts.
  const submitQueued = async (sid: string) => {
    const key = armed.current.get(sid);
    const owner = Object.values(viewRefs.current).find(
      (view) => view.sid === sid,
    );
    if (
      !key ||
      uiCurrent.current.queuedSteers?.[key] ||
      !queueFor(key).length ||
      (owner && pendingSentEdit(owner.pid, live(sid).thread))
    )
      return;
    if (queueLocks.current.has(sid)) {
      queueDue.current.add(sid);
      return;
    }
    if (
      live(sid).status !== "idle" ||
      dlg ||
      settingsRoute ||
      Object.values(uiCurrent.current.pendingInputs ?? {}).some((items) =>
        items.some((item) => item.sessionId === sid),
      )
    )
      return;
    const first = queueFor(key)[0];
    if (owner) annotationDrafts.rebind(first.id, sid, owner.key);
    if (
      first.images?.length &&
      !imageDrafts.ready("input:" + first.id, first.images)
    ) {
      armed.current.delete(sid);
      fail(imageError(Error("image_draft_unavailable")));
      return;
    }
    queueLocks.current.add(sid);
    revision((x) => x + 1);
    const inputId = first.id;
    inputDelivery.beginAttempt(sid, first.kind === "annotation" ? inputId : undefined);
    let issued = false;
    try {
      if (first.kind !== "compact")
        setLocal((state) =>
          reserveInput(
            state,
            key,
            {
              id: inputId,
              sessionId: sid,
              text: first.text,
              skills: first.skills,
              images: first.images,
              ...(first.kind === "annotation" ? {annotation:true as const} : {}),
            },
            false,
          ),
        );
      if (first.kind === "compact") compactQueued.current.set(sid, key);
      else setQueue(key, (q) => q.slice(1));
      await persistDelivery();
      if (first.kind === "compact") {
        compactInFlight.current.add(sid);
        await api.compact(sid);
      } else {
        issued = true;
        const registered = owner && projects.find(project=>project.id===owner.pid);
        const annotationScope = first.kind === "annotation" && registered && owner
          ? JSON.stringify([registered.id,registered.path,owner.key])
          : undefined;
        await api.send(
          sid,
          first.text,
          draftSkillReferences(first.skills),
          first.kind==="annotation" && !live(sid).thread ? (owner?.draftPermission ?? workbenchPermission) : undefined,
          inputId,
          annotationScope,
          first.images?.length
            ? imageDrafts.reserve("input:" + inputId, sid, inputId)
            : undefined,
        );
        if (first.kind === "text" && first.skills?.length) submittedSkills.current.set(sid, {...first,kind:"text"});
      }
    } catch (e) {
      armed.current.delete(sid);
      queueDue.current.delete(sid);
      compactInFlight.current.delete(sid);
      compactQueued.current.delete(sid);
      imageDrafts.failed(sid, inputId);
      // An annotation request that may have reached the writer stays pending
      // with its original ID. Do not claim it was sent or retry automatically.
      const definitelyRejected = /^(turn_busy|session_not_active|image_draft_unavailable|model_images_unsupported|thread_archived|invalid_session_request)$/.test(errText(e));
      if (first.kind !== "annotation" || !issued || definitelyRejected) {
        if (first.kind === "annotation") inputDelivery.forgetManualStart(sid,inputId);
        setLocal((state) => recoverDelivery(state, sid, key));
      }
      fail(apiError(e));
    } finally {
      const terminal = inputDelivery.finishAttempt(sid);
      queueLocks.current.delete(sid);
      if (terminal !== undefined)
        onTerminal.current(sid, terminal.success, terminal.cancelled);
      revision((x) => x + 1);
      if (queueDue.current.delete(sid))
        queueMicrotask(() => dispatch.current(sid));
    }
  };
  ackCompact.current = (sid) => {
    const key = compactQueued.current.get(sid);
    if (key) {
      compactQueued.current.delete(sid);
      setQueue(key, (q) => (q[0]?.kind === "compact" ? q.slice(1) : q));
      void persistDelivery().catch((error) => fail(apiError(error)));
    }
  };
  dispatch.current = (sid) => void submitQueued(sid);
  resumeIdleFollowup.current = (sid) => {
    const state = live(sid);
    const owner = Object.values(viewRefs.current).find(
      (view) => view.sid === sid,
    );
    const projectId = owner?.pid ?? state.peerThreadOwner?.projectId;
    const key = owner
      ? sourceDraftKey({ ...owner, sid })
      : state.peerThreadOwner
        ? byThread(
            state.peerThreadOwner.projectId,
            state.peerThreadOwner.threadId,
          )
        : undefined;
    const peerOffer = state.peerThreadOffer;
    const commandOffer =
      state.commandResumeReady && state.observedModel
        ? {
            session: state.observedModel.session,
            keys: Object.entries(state.commandActivities)
              .filter(
                ([key, c]) =>
                  c.session === state.observedModel?.session &&
                  c.resources_reclaimed &&
                  c.continuation === "resume" &&
                  !commandOffersHandled.current.has(key),
              )
              .map(([key]) => key),
          }
        : undefined;
    const resultOffer = state.collaborationResultOffer;
    if (
      !projectId ||
      state.status !== "idle" ||
      state.stopping ||
      commandClaims.current.has(sid) ||
      queueLocks.current.has(sid) ||
      inputDelivery.isWaiting(sid) ||
      cancelRequested.current.has(sid) ||
      pendingSentEdit(projectId, state.thread) ||
      (key &&
        (queueFor(key).length > 0 || uiCurrent.current.queuedSteers?.[key])) ||
      Object.values(uiCurrent.current.pendingInputs ?? {}).some((items) =>
        items.some((item) => item.sessionId === sid),
      )
    )
      return;

    // The GUI coordinates dispatch with its locally persisted FIFO. The Rust
    // writer rechecks the exact offer before it can start a background turn.
    const peerAdmitted =
      peerOffer &&
      canClaimPeerThread({
        idle: state.status === "idle",
        stopping: state.stopping,
        claiming: commandClaims.current.has(sid) || queueLocks.current.has(sid),
        queued:
          !!key &&
          (queueFor(key).length > 0 || !!uiCurrent.current.queuedSteers?.[key]),
        unknownInput:
          inputDelivery.isWaiting(sid) ||
          !!(key && uiCurrent.current.pendingInputs?.[key]?.length),
        editing: !!pendingSentEdit(projectId, state.thread),
        cancelRequested: cancelRequested.current.has(sid),
        approval:
          state.asks.length > 0 || !!state.peerWorkspaceApprovals?.length,
      });
    const claimedCommand = commandOffer?.keys.length ? commandOffer : undefined;
    const claim = claimedCommand
      ? () => api.resumeCommandCompletion(sid, claimedCommand.session)
      : resultOffer
        ? () =>
            api.resumeCollaborationResult(
              sid,
              resultOffer.session,
              resultOffer.resultId,
            )
        : peerAdmitted
          ? () => api.claimPeerThread(sid, peerOffer)
          : undefined;
    if (!claim) return;
    commandClaims.current.add(sid);
    void claim()
      .then((receipt) => {
        // A busy/stale reply did not consume anything. A later terminal or
        // newer offer can re-run admission, not a tight client retry loop.
        const current = live(sid);
        if (
          !claimedCommand &&
          resultOffer &&
          receipt.accepted &&
          current.collaborationResultOffer === resultOffer
        )
          put(sid, { ...current, collaborationResultOffer: undefined });
        else if (
          !claimedCommand &&
          !resultOffer &&
          receipt.accepted &&
          current.peerThreadOffer === peerOffer
        )
          put(sid, { ...current, peerThreadOffer: undefined });
      })
      .catch((error) => {
        if (live(sid).status !== "closed") fail(apiError(error));
      })
      .finally(() => {
        claimedCommand?.keys.forEach((key) =>
          commandOffersHandled.current.add(key),
        );
        commandClaims.current.delete(sid);
        const newer = live(sid).collaborationResultOffer;
        const newerPeer = live(sid).peerThreadOffer;
        if (
          claimedCommand ||
          (newer && newer !== resultOffer) ||
          (newerPeer && (newerPeer !== peerOffer || !!resultOffer))
        )
          queueMicrotask(() => resumeIdleFollowup.current(sid));
      });
  };
  onTerminal.current = (sid, success, cancelled = false) => {
    if (cancelled) display.cancel(sid);
    if (inputDelivery.bufferTerminal(sid, success, cancelled)) return;
    clearManualStarts(sid);
    imageDrafts.failed(sid); // Only still-unrecorded image input is retained for a deliberate retry.
    if (live(sid).failureKind !== "skills") steeredSkills.current.delete(sid);
    const owner = Object.values(viewRefs.current).find(
      (view) => view.sid === sid,
    );
    const queueKey =
      armed.current.get(sid) ?? (owner && sourceDraftKey({ ...owner, sid }));
    const interruptedClaim = queueKey
      ? uiCurrent.current.queuedSteers?.[queueKey]
      : undefined;
    const hold =
      holdQueueOnTerminal.current.delete(sid) ||
      interruptedClaim?.connection === sid;
    const key = hold ? undefined : queueKey;
    if (interruptedClaim?.connection === sid && queueKey) {
      armed.current.delete(sid);
      queueDue.current.delete(sid);
      setLocal((state) =>
        settleQueueSteer(state, queueKey, interruptedClaim, "uncertain"),
      );
      void persistDelivery().catch((error) => fail(apiError(error)));
    }
    const wasCancelled = cancelRequested.current.delete(sid);
    const wasCompact = compactInFlight.current.delete(sid);
    if (owner && pendingSentEdit(owner.pid, live(sid).thread)) {
      // The replacement command already owns the transition. Neither the
      // unrelated Queue nor the ordinary Stop rescue may start a second turn.
      armed.current.delete(sid);
      queueDue.current.delete(sid);
      return;
    }
    if (!success || wasCancelled) {
      armed.current.delete(sid);
      queueDue.current.delete(sid);
      const salvage =
        !wasCompact && cancelled
          ? cancelledSteer(
              uiCurrent.current,
              sid,
              crypto.randomUUID(),
              (item) =>
                owner?.workingModel?.userImages === true &&
                imageDrafts.ready("input:" + item.id, item.images ?? []),
            )
          : undefined;
      if (salvage) {
        const images = salvage.input.images;
        if (images?.length)
          imageDrafts.merge(
            salvage.sources
              .filter((item) => item.images?.length)
              .map((item) => "input:" + item.id),
            "input:" + salvage.input.id,
          );
        setLocal(() => recoverDelivery(salvage.state, null, key));
        // Do not mix queued tasks or later typing into the one permitted replacement start.
        queueLocks.current.add(sid);
        void persistDelivery()
          .then(() =>
            api.send(
              sid,
              salvage.input.text,
              draftSkillReferences(salvage.input.skills),
              undefined,
              salvage.input.id,
              undefined,
              images?.length
                ? imageDrafts.reserve(
                    "input:" + salvage.input.id,
                    sid,
                    salvage.input.id,
                  )
                : undefined,
            ),
          )
          .catch((error) => {
            imageDrafts.failed(sid, salvage.input.id);
            setLocal((state) => recoverDelivery(state, sid, key));
            fail(apiError(error));
          })
          .finally(() => {
            queueLocks.current.delete(sid);
            revision((x) => x + 1);
          });
      } else setLocal((state) => recoverDelivery(state, sid, key));
      return;
    }
    submittedSkills.current.delete(sid);
    if (armed.current.has(sid)) dispatch.current(sid);
    queueMicrotask(() => resumeIdleFollowup.current(sid));
  };
  const enqueue = (text: string, kind: "text" | "compact" = "text", annotationRows?: AnnotationSubmission) => {
    if (!v?.sid || !dk || (!text.trim() && !imageDrafts.rows(v.key).length))
      return;
    const rows = kind === "text" ? imageDrafts.rows(v.key) : [];
    if (rows.some((row) => row.status !== "ready")) return;
    const sid = v.sid;
    if (!live(sid).thread || live(sid).status !== "running") return;
    if (queueFor(dk).length >= 32) {
      fail(composerCopy("此会话已有 32 条待发消息。"));
      return;
    }
    if (!uiCurrent.current.queuedSteers?.[dk]) armed.current.set(sid, dk);
    const skills = uiCurrent.current.draftSkills?.[dk];
    const id = crypto.randomUUID();
    if (annotationRows?.length) annotationDrafts.claim(sid, id, annotationRows);
    const images = rows.length ? rows.map((row) => row.image!.ref) : undefined;
    if (images) imageDrafts.move(v.key, "input:" + id);
    setQueue(
      dk,
      (q) => [
        ...q,
        {
          id,
          text,
          skills: kind === "compact" ? undefined : skills,
          images,
          kind,
        },
      ],
      true,
    );
  };
  const submitComposer = async (text: string, queued = false) => {
    const origin = v;
    if (!origin || !p || annotationPreparationLocks.current.has(origin.key))
      return;
    const rows = annotationDrafts.rows(origin.key).map((row) => ({ ...row }));
    if (!rows.length) {
      if (queued) enqueue(text);
      else await execute(text);
      return;
    }
    if (rows.length > 5 || annotationDrafts.editing(origin.key)) return;
    const sourceKey = sourceDraftKey(origin);
    const version = draftVersions.current.get(sourceKey);
    const stage = "annotation-compose:" + crypto.randomUUID();
    const preparedIds = new Set<string>();
    annotationPreparationLocks.current.add(origin.key);
    setAnnotationPreparing((old) => new Set(old).add(origin.key));
    const current = () => {
      const selected = liveSelection.current;
      return (
        selected.pid === origin.pid &&
        selected.sel === origin.key &&
        !selected.settingsRoute &&
        !selected.dlg &&
        annotationDrafts.current(rows) &&
        !annotationDrafts.editing(origin.key) &&
        draftVersions.current.get(sourceKey) === version
      );
    };
    try {
      const drafts = rows.map((row, i) => ({ ...row.draft, number: i + 1 }));
      const encoded = encodeBrowserAnnotations(
        drafts,
        text,
        new Date().toISOString(),
      );
      const file = await annotationImage(drafts);
      if (!current()) return;
      if (file) {
        if (imageDrafts.rows(origin.key).length >= MAX_DRAFT_IMAGES)
          throw Error("image_count");
        await imageDrafts.prepare(
          stage,
          {
            projectId: origin.pid,
            threadId:
              origin.tid ||
              (origin.sid && live(origin.sid).thread) ||
              undefined,
          },
          [file],
          fail,
          1,
        );
        const prepared = imageDrafts.rows(stage);
        if (prepared.length !== 1 || prepared[0].status !== "ready")
          throw Error("annotation_image");
        if (!current()) return;
        if (imageDrafts.rows(origin.key).length >= MAX_DRAFT_IMAGES)
          throw Error("image_count");
        for (const row of prepared) preparedIds.add(row.id);
        imageDrafts.merge([origin.key, stage], origin.key);
      }
      if (!current()) return;
      if (queued) {
        enqueue(encoded, "text", rows);
        await persistDelivery();
      } else await execute(encoded, rows, text);
    } catch (error) {
      patchView(origin.key, (old) => ({
        ...old,
        error: /image_count/.test(errText(error))
          ? imageError(error)
          : translate(
              "批注未能提交，草稿已保留。",
              "Could not submit annotations. Drafts are preserved.",
              "批註未能提交，草稿已保留。",
            ),
      }));
    } finally {
      imageDrafts.discard(stage);
      for (const row of imageDrafts.rows(origin.key))
        if (preparedIds.has(row.id)) imageDrafts.remove(origin.key, row.id);
      annotationPreparationLocks.current.delete(origin.key);
      setAnnotationPreparing((old) => {
        const next = new Set(old);
        next.delete(origin.key);
        return next;
      });
    }
  };
  const unqueue = (id: string) => {
    if (
      !dk ||
      uiCurrent.current.queuedSteers?.[dk]?.id === id ||
      (v?.sid && queueLocks.current.has(v.sid))
    )
      return;
    imageDrafts.discard("input:" + id);
    for (const row of annotationDrafts.discardInput(id)) void api.browserAnnotation(row.browser, "remove", row.draft.number, annotationDraftGuard(row)).catch(() => {});
    setQueue(dk, (q) => q.filter((item) => item.id !== id));
  };
  const restoreQueued = (id: string) => {
    if (
      !v ||
      !dk ||
      v.busy ||
      uiCurrent.current.queuedSteers?.[dk] ||
      (v.sid && queueLocks.current.has(v.sid))
    )
      return;
    if (
      uiCurrent.current.drafts[dk] ||
      imageDrafts.rows(v.key).length ||
      annotationDrafts.rows(v.key).length
    ) {
      fail(
        translate(
          "请先处理当前草稿，再取回待发消息。",
          "Finish the current draft before restoring this message.",
          "請先處理目前草稿，再取回待傳送訊息。",
        ),
      );
      return;
    }
    const item = queueFor(dk).find((q) => q.id === id);
    if (!item) return;
    const annotation = decodeBrowserAnnotations(item.text);
    const regenerateScreenshot =
      annotation && annotationDrafts.hasCapturedImages(id);
    let restoredImages = item.images;
    if (regenerateScreenshot && restoredImages?.length) {
      const generated = imageDrafts.rows("input:" + id).at(-1);
      if (generated && generated.image?.ref.id === restoredImages.at(-1)?.id)
        imageDrafts.remove("input:" + id, generated.id);
      restoredImages = restoredImages.slice(0, -1);
    }
    if (annotation && !annotationDrafts.restoreInput(id))
      annotationDrafts.import(
        v.key,
        annotation.annotations.map((draft) => ({ ...draft })),
      );
    if (restoredImages?.length)
      imageDrafts.restore("input:" + id, v.key, restoredImages);
    setLocal((state) =>
      withDraft(
        withQueue(
          state,
          dk,
          queueItems(state, dk).filter((q) => q.id !== id),
        ),
        dk,
        annotation?.text ?? item.text,
        item.skills,
      ),
    );
  };
  const activeSteerScope = (connection: string) => {
    const state = live(connection);
    const owner = state.observedModel;
    if (
      !owner ||
      state.status !== "running" ||
      state.taskKind !== "regular" ||
      state.stopping ||
      state.turn !== owner.turn ||
      cancelRequested.current.has(connection) ||
      compactInFlight.current.has(connection)
    )
      return;
    return {
      connection,
      session: owner.session,
      thread: owner.thread,
      turn: owner.turn,
    };
  };
  const promoteQueued = async (id: string) => {
    const origin = v,
      key = dk,
      sid = origin?.sid;
    if (
      !origin ||
      !key ||
      !sid ||
      locks.current.has(origin.key) ||
      queueLocks.current.has(sid) ||
      uiCurrent.current.queuedSteers?.[key]
    )
      return;
    const target = queueFor(key).find(
      (item) => item.id === id && item.kind === "text",
    );
    const scope = activeSteerScope(sid);
    if (!target || !scope || key !== byThread(origin.pid, scope.thread)) return;
    if (
      target.images?.length &&
      !imageDrafts.ready("input:" + id, target.images)
    ) {
      fail(imageError(Error("image_draft_unavailable")));
      return;
    }
    const claim = { ...scope, id };
    queueLocks.current.add(sid);
    setLocal((state) => claimQueueSteer(state, key, id, scope));
    let attempted = false;
    try {
      await persistDelivery();
      const currentClaim = uiCurrent.current.queuedSteers?.[key];
      const currentScope = activeSteerScope(sid);
      if (!currentClaim || !sameQueueSteer(currentClaim, claim)) return;
      if (
        !currentScope ||
        !sameQueueSteer({ ...currentScope, id }, claim) ||
        viewRefs.current[origin.key]?.sid !== sid ||
        locks.current.has(origin.key)
      ) {
        throw Error("queued_steer_not_started");
      }
      put(
        sid,
        previewSteer(live(sid), claim.turn, id, target.text, target.images),
      );
      attempted = true;
      await api.steer(
        sid,
        claim.turn,
        target.text,
        draftSkillReferences(target.skills),
        id,
        target.images?.length
          ? imageDrafts.reserve("input:" + id, sid, id)
          : undefined,
      );
      // ACK only means the input was admitted. The row remains until the scoped fact.
    } catch (error) {
      const current = uiCurrent.current.queuedSteers?.[key];
      if (!current || !sameQueueSteer(current, claim)) return;
      const rejected =
        !attempted ||
        [
          "turn_mismatch",
          "invalid_idle_command",
          "invalid_input",
          "skill_catalog_unavailable",
          "invalid_skill_selection",
          "skill_selection_unavailable",
          "input_too_large",
          "requests_in_flight",
          "model_images_unsupported",
          "turn_image_budget_exceeded",
          "image_draft_unavailable",
          "invalid_image_input",
        ].includes(errText(error));
      if (rejected) imageDrafts.failed(sid, id);
      if (rejected) put(sid, removePendingSteer(live(sid), id));
      else if (live(sid).status === "closed")
        put(sid, removePendingSteer(live(sid), id));
      armed.current.delete(sid);
      queueDue.current.delete(sid);
      if (live(sid).status !== "closed") holdQueueOnTerminal.current.add(sid);
      setLocal((state) =>
        settleQueueSteer(
          state,
          key,
          claim,
          rejected ? "not_recorded" : "uncertain",
        ),
      );
      void persistDelivery().catch((e) => fail(apiError(e)));
      fail(
        rejected
          ? translate(
              "未插入本轮，消息仍在原队列位置。",
              "Not inserted. The message is still in its original queue position.",
              "未插入本輪，訊息仍在原佇列位置。",
            )
          : translate(
              "无法确认插话是否已记录，消息已保留，核对前不会重发。",
              "Steer delivery is unconfirmed. The message is kept and will not resend before a check.",
              "無法確認插話是否已記錄，訊息已保留，核對前不會重送。",
            ),
      );
    } finally {
      queueLocks.current.delete(sid);
      revision((x) => x + 1);
      if (queueDue.current.delete(sid))
        queueMicrotask(() => dispatch.current(sid));
    }
  };
  const reconcileQueued = async () => {
    const origin = v,
      key = dk;
    const claim = uiCurrent.current.queuedSteers?.[key];
    if (
      !origin ||
      !claim?.uncertain ||
      key !== byThread(origin.pid, claim.thread) ||
      receiptChecks.current.has(key)
    )
      return;
    receiptChecks.current.add(key);
    revision((x) => x + 1);
    try {
      const receipt = await api.queuedSteerReceipt(
        origin.pid,
        claim.thread,
        claim.session,
        claim.turn,
        claim.id,
      );
      if (receipt.status === "recorded" || receipt.status === "not_recorded") {
        setLocal((state) =>
          settleQueueSteer(state, key, claim, receipt.status),
        );
        await persistDelivery();
      } else
        fail(
          translate(
            "仍无法确认投递。若原会话仍在运行，请结束或交回后再核对。",
            "Delivery is still unconfirmed. If the original session is still running, finish or release it before checking again.",
            "仍無法確認投遞。若原工作階段仍在執行，請結束或交回後再核對。",
          ),
        );
    } catch (e) {
      fail(apiError(e));
    } finally {
      receiptChecks.current.delete(key);
      revision((x) => x + 1);
    }
  };
  const manualQueue = async () => {
    if (
      !v ||
      !dk ||
      !queueFor(dk).length ||
      uiCurrent.current.queuedSteers?.[dk] ||
      pendingSentEdit(v.pid, v.tid || (v.sid && live(v.sid).thread) || "") ||
      (v.archiveState && v.archiveState !== "active")
    )
      return;
    let sid = v.sid;
    if (!sid || live(sid).status === "closed") {
      sid = await execute();
    }
    if (!sid || live(sid).status === "closed") {
      return;
    }
    armed.current.set(sid, dk);
    dispatch.current(sid);
  };
  useEffect(() => {
    if (!dlg && !settingsRoute)
      for (const sid of armed.current.keys()) dispatch.current(sid);
  }, [dlg, settingsRoute]);
  const editMeta = (
    kind: "thread" | "project",
    id: string,
    name: string,
    projectId = id,
  ) => {
    flagMeta("");
    setMg({ kind, id, name, projectId });
    setMenuName(name);
    dialog("manage");
  };
  const rename = async () => {
    if (!mg || metaBusy) return;
    const label = menuName.trim();
    if (mg.kind === "project") {
      setLocal((o) => {
        const names = { ...o.projectLabels };
        if (label) names[mg.id] = label;
        else delete names[mg.id];
        return { ...o, projectLabels: names };
      });
      dialog("");
      return;
    }
    workingMeta(true);
    try {
      const { projectId, id: tid } = mg,
        r = await api.renameThread(projectId, tid, label);
      // A pre-rename directory page must not restore the previous title after
      // the committed rename has updated the current view and its row.
      invalidateList(projectId);
      setViews((vs) =>
        Object.fromEntries(
          Object.entries(vs).map(([key, v]) => [
            key,
            v.pid === projectId &&
            (v.tid === tid || (v.sid && live(v.sid).thread === tid))
              ? { ...v, label: r.title }
              : v,
          ]),
        ),
      );
      catalog.renameThread(projectId, tid, r.title);
      dialog("");
    } catch (e) {
      flagMeta(apiError(e));
    } finally {
      workingMeta(false);
    }
  };
  const archiveAction = async (
    id: string,
    tid: string,
    archive: boolean,
    confirmed?: { sid: string; turn: number | null },
  ) => {
    const key = byThread(id, tid);
    if (!canReadProject(id) || archiveJobs.current.has(key)) return false;
    const matching = Object.values(viewRefs.current).filter(
      (v) =>
        v.pid === id &&
        (v.tid === tid || (v.sid && live(v.sid).thread === tid)),
    );
    const local =
      matching.find((v) => v.sid && live(v.sid).status !== "closed") ??
      matching[0];
    const origin = liveSelection.current;
    const archivingSelected =
      archive &&
      origin.pid === id &&
      !origin.settingsRoute &&
      !origin.dlg &&
      matching.some((v) => v.key === origin.sel);
    const sid = local?.sid;
    if (
      matching.some((v) => locks.current.has(v.key)) ||
      (sid && queueLocks.current.has(sid))
    ) {
      setArchiveFailure({
        projectId: id,
        threadId: tid,
        writer: false,
        text: "会话正在处理另一项操作，请稍后重试。",
      });
      return false;
    }
    const session = sid ? live(sid) : undefined;
    if (
      archive &&
      sid &&
      session &&
      (session.status === "running" || session.status === "finishing") &&
      (confirmed?.sid !== sid || confirmed.turn !== session.turn)
    ) {
      setArchiveConfirmation({
        projectId: id,
        threadId: tid,
        sid,
        turn: session.turn,
      });
      return false;
    }
    archiveJobs.current.add(key);
    if (local) {
      locks.current.add(local.key);
      patchView(local.key, (o) => ({ ...o, busy: true }));
    }
    const valid = knownLifetime(id);
    stateEpoch.current.invalidate(key);
    clearArchiveFailure(id, tid);
    try {
      if (archive && local && sid && session?.status !== "closed") {
        await releaseView(local, sid);
        if (!valid()) return false;
      }
      if (archive) await api.archiveThread(id, tid);
      else await api.restoreThread(id, tid);
      if (!valid()) return false;
      stateEpoch.current.invalidate(key);
      const nextState = archive ? "archived" : "active";
      setViews((old) =>
        Object.fromEntries(
          Object.entries(old).map(([key, v]) => [
            key,
            v.pid === id && v.tid === tid
              ? { ...v, archiveState: nextState, error: "" }
              : v,
          ]),
        ),
      );
      // A successful archive exits only the view that initiated it. Keep its
      // cached history/draft for restore, and never redirect later navigation.
      if (
        archivingSelected &&
        liveSelection.current.pid === origin.pid &&
        liveSelection.current.sel === origin.sel &&
        liveSelection.current.settingsRoute === origin.settingsRoute &&
        liveSelection.current.reviews === origin.reviews &&
        liveSelection.current.dlg === origin.dlg
      ) {
        const project = projects.find((p) => p.id === id);
        if (project) {
          const key = navigateProject(project, true);
          setFocusConversation((old) => ({
            key,
            revision: (old?.revision || 0) + 1,
          }));
          setReviews(false);
        }
      }
      if (archive) removeActiveRow(id, tid);
      else invalidateList(id);
      void page(id);
      setCatalogNotice(
        archive
          ? "会话已归档，可在「设置 → 已归档会话」中恢复。"
          : "会话已恢复，可在项目会话列表继续。",
      );
      requestAnimationFrame(() => {
        if (document.activeElement === document.body)
          document
            .querySelector<HTMLButtonElement>(
              '.nav-project-row[aria-current="true"]',
            )
            ?.focus({ preventScroll: true });
      });
      return true;
    } catch (e) {
      if (valid()) {
        const writer = isWriterConflict(errText(e));
        setArchiveFailure({
          projectId: id,
          threadId: tid,
          writer,
          text: writer
            ? (archive ? "本次归档未执行" : "本次恢复未执行") +
              "：另一个客户端当时在使用。释放后重试。"
            : apiError(e),
        });
      }
      return false;
    } finally {
      if (local) {
        locks.current.delete(local.key);
        patchView(local.key, (o) => ({ ...o, busy: false }));
      }
      archiveJobs.current.delete(key);
    }
  };
  const askRemove = (id: string, label: string) => {
    if (removing.current || isAdd || !canReadProject(id)) return;
    fail("");
    setRemoveError("");
    setRemoval({ id, label });
    dialog("remove-project");
  };
  const confirmRemove = async () => {
    if (!removal || removing.current || isAdd) return;
    const { id } = removal;
    removing.current = id;
    registryEpoch.current++;
    setRemoveBusy(true);
    setRemoveError("");
    // Ignore old results as soon as the removal is attempted. If it fails,
    // refetch the lists; never make optimistic filesystem or session changes.
    invalidateList(id);
    try {
      const next = await api.removeProject(id);
      workspace.forgetProject(id);
      removedProjects.current.add(id);
      projectLifecycle.current.set(
        id,
        (projectLifecycle.current.get(id) || 0) + 1,
      );
      invalidateList(id);
      const deletedKeys = new Set(
        Object.values(viewRefs.current)
          .filter((v) => v.pid === id)
          .map((v) => v.key),
      );
      for (const key of deletedKeys) imageDrafts.discard(key);
      setViews((old) =>
        Object.fromEntries(Object.entries(old).filter(([, v]) => v.pid !== id)),
      );
      busyHist((old) =>
        Object.fromEntries(
          Object.entries(old).filter(([key]) => !deletedKeys.has(key)),
        ),
      );
      recentView.current.delete(id);
      setProjectExpanded(id, false);
      setArchiveFailure((old) => (old?.projectId === id ? null : old));
      catalog.forgetProject(id);
      setProjects(next);
      if (liveSelection.current.pid === id) {
        setReviews(false);
        setFocusConversation(null);
        if (next[0]) navigateProject(next[0]);
        else {
          setPid("");
          select("");
        }
      }
      dialog("");
      setRemoval(null);
      setCatalogNotice(
        "已从桌面移除项目。历史和草稿保留，可重新打开原目录恢复。",
      );
      requestAnimationFrame(() => {
        const nav = document.querySelector<HTMLElement>(
          '[data-testid="project-open"]',
        );
        (nav || document.querySelector<HTMLElement>(".welcome-pick"))?.focus({
          preventScroll: true,
        });
      });
    } catch (e) {
      setRemoveError(apiError(e));
    } finally {
      removing.current = null;
      setRemoveBusy(false);
      if (!removedProjects.current.has(id)) refreshProject(id, true);
    }
  };
  const beginConversationFork = (
    projectId: string,
    threadId: string,
    title: string,
    mode: "latest" | "history",
    fixedCutoff?: number,
  ) => {
    forkView.current = { ...liveSelection.current };
    const generation = crypto.randomUUID();
    activeFork.current = generation;
    setForkSource({
      projectId,
      threadId,
      title,
      mode,
      fixedCutoff,
      generation,
    });
    dialog("fork");
  };
  const threadAction = (
    pid: string,
    id: string,
    name: string,
    action: ThreadAction,
  ) => {
    if (!id) return;
    if (action === "copy-id") {
      void copyFromGesture(id).then(
        () => setCatalogNotice("已复制会话 ID"),
        () => setCatalogNotice("未能复制会话 ID"),
      );
      return;
    }
    if (action === "archive" || action === "restore") {
      void archiveAction(pid, id, action === "archive");
      return;
    }
    if (action === "fork") {
      beginConversationFork(pid, id, name, "latest");
      return;
    }
    if (action === "rename") {
      editMeta("thread", id, name, pid);
      return;
    }
    const key = byThread(pid, id);
    setLocal((old) => {
      const items = old.favoriteThreads || [];
      return {
        ...old,
        favoriteThreads: items.includes(key)
          ? items.filter((x) => x !== key)
          : [...items, key],
      };
    });
  };
  const sidebarLabels = React.useMemo(() => {
    const labels = new Map<string, number>();
    for (const pr of projects) {
      const label = ui.projectLabels?.[pr.id] || pr.name;
      labels.set(label, 1 + (labels.get(label) ?? 0));
    }
    return labels;
  }, [projects, ui.projectLabels]);
  const sideRows = (proj: Project) => {
    const owned = Object.values(views).filter(
        (v) =>
          v.pid === proj.id &&
          v.archiveState !== "archived" &&
          v.sid &&
          live(v.sid).status !== "closed",
      ),
      seen = new Set(owned.map((v) => v.tid || live(v.sid!).thread));
    return [
      ...owned.map((v) => ({
        key: v.key,
        id: v.tid || live(v.sid!).thread,
        title:
          sidebarThreadTitle(
            v.tid || live(v.sid!).thread,
            titleInCatalog(proj.id, v.tid || live(v.sid!).thread) ||
              v.label ||
              live(v.sid!).title,
          ) || tr("新对话"),
        live: v.sid,
      })),
      ...(pages[proj.id]?.threads || [])
        .filter((t) => !seen.has(t.id))
        .map((t) => ({
          key: byThread(proj.id, t.id),
          id: t.id,
          title: sidebarThreadTitle(t.id, t.title) || t.id,
          live: [...peerOwnerConnections.current].find(
            ([sid, owner]) =>
              owner.projectId === proj.id &&
              owner.threadId === t.id &&
              live(sid).status !== "closed",
          )?.[0],
        })),
    ]
      .map((row) => {
        const k = byThread(proj.id, row.id);
        return {
          ...row,
          title: row.title,
          favorite: ui.favoriteThreads?.includes(k) || false,
        };
      })
      .sort((a, b) => Number(b.favorite) - Number(a.favorite));
  };
  const goRow = (proj: Project, row: ReturnType<typeof sideRows>[number]) => {
    if (row.live && viewRefs.current[row.key]?.sid === row.live) {
      setPid(proj.id);
      selectView(proj.id, row.key);
      dialog("");
      if (window.innerWidth <= 750) openNav(false);
    } else if (row.live) void openPeerThread(row.id, proj.path);
    else void openHistorical(proj, row.id, row.title);
  };
  useEffect(() => {
    if (
      !hydrated ||
      !notificationOpen ||
      settingsRoute ||
      dlg ||
      drawerOpen ||
      isAdd ||
      removeBusy
    )
      return;
    const { projectId, threadId } = notificationOpen;
    let frame = 0;
    const attempt = () => {
      frame = 0;
      if (
        lastNotificationOpen.current !== notificationOpen ||
        (activeComposition.current instanceof Node &&
          activeComposition.current.isConnected) ||
        document.querySelector(notificationNavigationBlockers)
      )
        return;
      lastNotificationOpen.current = null;
      setNotificationOpen((current) =>
        current === notificationOpen ? null : current,
      );
      const project = projects.find((entry) => entry.id === projectId);
      if (!project || !canReadProject(projectId)) {
        fail("通知对应的工作区已不可用，未切换会话。");
        return;
      }
      const matching = Object.values(viewRefs.current).filter(
        (view) =>
          view.pid === projectId &&
          (view.tid === threadId ||
            (view.sid && live(view.sid).thread === threadId)),
      );
      const connected = matching.find(
        (view) => view.sid && live(view.sid).status !== "closed",
      );
      if (connected) {
        if (connected.key !== liveSelection.current.sel) {
          setPid(projectId);
          selectView(projectId, connected.key);
        }
        return;
      }
      const hiddenPeer = [...peerOwnerConnections.current].some(([sid, target]) =>
        target.projectId === projectId && target.threadId === threadId &&
        live(sid).status !== "closed",
      );
      if (hiddenPeer) {
        // A human notification click can visit its existing writer. It still
        // never starts a new writer or answers the pending request.
        void openPeerThread(threadId, project.path);
        return;
      }
      const known = matching[0];
      if (known?.key === liveSelection.current.sel) return;
      const activeRow = catalog.findThread(projectId, threadId);
      // Normal local history navigation: no resume, approval, or execution.
      void openHistorical(
        project,
        threadId,
        known?.label || activeRow?.title || "",
        known?.archiveState === "archived",
      );
    };
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(attempt);
    };
    const observer = new MutationObserver(schedule);
    observer.observe(document.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ["open", "data-find-open", "aria-busy"],
    });
    document.addEventListener("compositionend", schedule);
    document.addEventListener("focusout", schedule);
    schedule();
    return () => {
      observer.disconnect();
      if (frame) cancelAnimationFrame(frame);
      document.removeEventListener("compositionend", schedule);
      document.removeEventListener("focusout", schedule);
    };
  }, [
    hydrated,
    notificationOpen,
    settingsRoute,
    dlg,
    drawerOpen,
    isAdd,
    removeBusy,
    projects,
  ]);
  const openSearch = () => {
    dialog("search");
  };
  if (!hydrated)
    return (
      <main className="hydrating" aria-busy="true" role="status">
        <Mark />
        {tr("正在打开本地工作区…")}
      </main>
    );
  // Keep the carrier on the trusted, interactive surface of the originating
  // conversation. A different selected tab cannot inherit the active state.
  const control =
    browserControl?.connection === v?.sid &&
    browserControl?.scope === workspaceScope
      ? browserControl
      : undefined;
  const controlTab = control
    ? workspace.items.find(
        (page) => page.kind === "browser" && page.id === control.tab,
      )
    : undefined;
  const controlSurface = !control
    ? undefined
    : settingsRoute
      ? "settings"
      : drawerOpen
        ? "drawer"
        : rightOpen && !dlg && controlTab && controlTab.id === workspace.active
          ? "preview"
          : rightOpen
            ? "right"
            : "conversation";
  const controlBar = control && (
    <BrowserControlBar
      status={control}
      target={
        controlTab?.kind === "browser"
          ? translate("浏览器", "Browser", "瀏覽器") + " " + controlTab.number
          : undefined
      }
      background={controlSurface !== "preview"}
      stop={() => stopBrowserControl(control.stopToken)}
      handoff={(paused) => {
        void api.browserControlPause(control.stopToken, paused).catch(() =>
          fail(translate("无法切换网页控制权。", "Could not transfer browser control.", "無法切換網頁控制權。")),
        );
      }}
    />
  );
  const workbench = (
    <div
      className={
        "app" +
        (nav ? " nav-on" : "") +
        (rightOpen && !rightModal && !rightExpanded ? " review-on" : "")
      }
      ref={shell}
      inert={!!settingsRoute}
      aria-hidden={settingsRoute ? true : undefined}
      data-settings-background={settingsRoute ? "true" : undefined}
      data-nav-drawer={drawerOpen ? "true" : undefined}
      data-right-overlay={rightOpen && rightModal ? "true" : undefined}
      data-right-expanded={rightExpanded ? "true" : undefined}
    >
      <button
        ref={sidebarToggle}
        className="sidebar-toggle ib"
        title={tr("切换侧栏")}
        aria-label={tr("切换侧栏")}
        aria-expanded={nav}
        onClick={() => openNav((x) => !x)}
      >
        <Icon n="side" />
      </button>
      {nav && (
        <Divider
          side="nav"
          value={ui.sidebarWidth}
          save={(sidebarWidth) => setLocal((old) => ({ ...old, sidebarWidth }))}
        />
      )}
      {rightOpen && !rightModal && !rightExpanded && (
        <Divider
          side="review"
          value={ui.reviewWidth}
          expand={() => workspace.setExpanded(true)}
          save={(reviewWidth) => setLocal((old) => ({ ...old, reviewWidth }))}
        />
      )}
      {nav && (
        <>
          <button
            className="nav-backdrop"
            aria-label={tr("关闭侧栏")}
            tabIndex={-1}
            onClick={() => openNav(false)}
          />
          <WorkbenchNav
            browserActivity={
              controlSurface === "drawer" ? controlBar : undefined
            }
            activeId={pid}
            projects={projects.map((pr) => {
              const key = pr.id;
              const label = ui.projectLabels?.[pr.id] || pr.name;
              const sameLabel = (sidebarLabels.get(label) || 0) > 1;
              return {
                id: pr.id,
                label,
                distinctPath: sameLabel ? windowsPathSpelling(pr.path) : undefined,
                loading: !!pendingPages[key],
                catalogLoaded: pages[key] !== undefined,
                hasMore: pages[key]?.nextOffset != null,
                expanded: expandedProjects.has(pr.id),
                rows: (expandedProjects.has(pr.id) ? sideRows(pr) : []).map(
                  (r) => {
                    const state = r.live ? live(r.live) : null;
                    return {
                      ...r,
                      release:
                        v?.pid === pr.id && v?.key === r.key && v.sid === r.live
                          ? sessionReleaseState(v)
                          : undefined,
                      selected:
                        v?.key === r.key ||
                        (!!r.id &&
                          v?.pid === pr.id &&
                          (v?.tid === r.id ||
                            (!!v?.sid && live(v.sid).thread === r.id))),
                      activity:
                        state &&
                        (state.asks.length ||
                          state.peerWorkspaceApprovals?.length)
                          ? "approval"
                          : state?.status === "running" ||
                              state?.status === "finishing"
                            ? "busy"
                            : undefined,
                    };
                  },
                ),
              };
            })}
            opening={isAdd || removeBusy}
            onToggleProject={toggleProject}
            onThread={(id, key) => {
              const pr = projects.find((x) => x.id === id);
              if (pr) {
                const row = sideRows(pr).find((x) => x.key === key);
                if (row) goRow(pr, row);
              }
            }}
            onThreadAction={(id, key, action) => {
              const pr = projects.find((x) => x.id === id);
              if (pr) {
                const row = sideRows(pr).find((x) => x.key === key);
                if (row) threadAction(id, row.id, row.title, action);
              }
            }}
            onReleaseThread={(id, key, sid) => void release(id, key, sid)}
            onProjectAction={(id, action) => {
              if (action === "open") {
                const pr = projects.find((x) => x.id === id);
                if (!pr) return;
                if (id === pid) {
                  setProjectExpanded(id, true);
                  refreshProject(id, true);
                } else navigateProject(pr);
              } else if (action === "refresh") {
                void discoverProjects(true);
                refreshProject(id, true);
              } else {
                const pr = projects.find((x) => x.id === id);
                if (!pr) return;
                askRemove(id, ui.projectLabels?.[id] || pr.name);
              }
            }}
            onMore={(id) => {
              const offset = pages[id]?.nextOffset;
              if (offset != null) void page(id, offset);
            }}
            onOpen={() => void add()}
            onRefreshProjects={() => {
              void discoverProjects(true);
              if (pid) refreshProject(pid, true);
            }}
            onNew={() => newThread()}
            onNewInProject={(id) => {
              const project = projects.find((entry) => entry.id === id);
              if (project && canReadProject(id)) newThread(project);
            }}
            onSearch={openSearch}
            onSettings={() => {
              openSettings(
                shell.current?.querySelector<HTMLButtonElement>(
                  '[data-testid="settings"]',
                ) ?? undefined,
              );
            }}
          />
        </>
      )}
      <Conversation
        key={visibleView?.key || "empty"}
        v={visibleView}
        composeFocus={
          focusConversation?.key === visibleView?.key
            ? focusConversation?.revision || 0
            : 0
        }
        consumeComposeFocus={() => setFocusConversation(null)}
        reviewing={rightOpen && workspace.active === "changes"}
        workspaceOpen={rightOpen}
        backgroundBrowserActivity={
          controlSurface === "conversation" ? controlBar : undefined
        }
        openWorkspace={revealWorkspace}
        openPeerThread={(thread, workspace) =>
          void openPeerThread(thread, workspace)
        }
        decidePeerWorkspace={decidePeerWorkspace}
        peerTitles={peerTitles}
        peerInboxHasMore={
          !!visibleView &&
          passiveInbox.key === byThread(visibleView.pid, visibleThreadId) &&
          passiveInbox.hasMore
        }
        peerInbox={
          visibleView &&
          passiveInbox.key === byThread(visibleView.pid, visibleThreadId)
            ? passiveInbox.items
            : []
        }
        openTurnReview={
          workspaceScope
            ? (report) => {
                revealWorkspace();
                workspace.openTurn(report);
              }
            : undefined
        }
        workspaceExpanded={rightExpanded}
        drawerOpen={drawerOpen}
        forkSourceTitle={
          p && visibleView?.base?.forkOrigin
            ? titleInCatalog(p.id, visibleView.base.forkOrigin.threadId)
            : undefined
        }
        editPending={visibleEditPending}
        checkPendingEdit={
          visibleView && visibleEditPending
            ? async () => {
                const reply = await checkEdit(visibleView, visibleEditPending);
                return reply.status === "committed"
                  ? translate(
                      "已确认修改提交。",
                      "Edit confirmed.",
                      "已確認修改提交。",
                    )
                  : reply.status === "not_committed"
                    ? editNotCommittedMessage()
                    : editUnknownMessage();
              }
            : undefined
        }
        submitSentEdit={
          visibleView && p && visibleThreadId
            ? (request, draftId) =>
                commitSentEdit(
                  visibleView,
                  p,
                  visibleThreadId,
                  request,
                  draftId,
                )
            : undefined
        }
        checkSentEdit={
          visibleView && p && visibleThreadId
            ? (request) =>
                checkEdit(visibleView, {
                  projectId: p.id,
                  threadId: visibleThreadId,
                  operationId: request.operationId,
                  inputId: request.inputId,
                })
            : undefined
        }
        forkAt={
          visibleView && p
            ? (cutoff) => {
                const threadId =
                  visibleView.tid ||
                  (visibleView.sid && live(visibleView.sid).thread);
                if (!threadId) return;
                beginConversationFork(
                  p.id,
                  threadId,
                  titleInCatalog(p.id, threadId) || tr("对话"),
                  "latest",
                  cutoff,
                );
              }
            : undefined
        }
        openForkSource={
          visibleView?.base?.forkOrigin && p
            ? () => {
                const sourceId = visibleView.base!.forkOrigin!.threadId;
                const origin = liveSelection.current;
                void api
                  .archiveState(p.id, sourceId)
                  .then((state) => {
                    if (state === "unavailable")
                      throw Error("fork_source_unavailable");
                    const current = liveSelection.current;
                    if (
                      current.sel !== origin.sel ||
                      current.pid !== origin.pid ||
                      current.settingsRoute !== origin.settingsRoute
                    )
                      return;
                    return openHistorical(
                      p,
                      sourceId,
                      titleInCatalog(p.id, sourceId) || tr("原会话"),
                      state === "archived",
                    );
                  })
                  .catch(() =>
                    patchView(visibleView.key, (old) => ({
                      ...old,
                      forkSourceUnavailable: true,
                    })),
                  );
              }
            : undefined
        }
        openUsage={() => dialog("usage")}
        localAction={(name) => {
          if (name === "/new") {
            if (p) newThread();
          } else if (name === "/sessions") openSearch();
          else {
            openSettings();
            setSettingsRoute((route) =>
              route
                ? {
                    ...route,
                    section:
                      name === "/mcp"
                        ? "mcp"
                        : name === "/configure"
                          ? "models"
                          : "general",
                  }
                : route,
            );
          }
        }}
        compact={async (queued) => {
          const originKey = dk,
            original = uiCurrent.current.drafts[dk],
            version = draftVersions.current.get(dk);
          if (queued) {
            enqueue("/compact", "compact");
            return;
          }
          if (!v || !(v.tid || (v.sid && live(v.sid).thread)))
            throw Error(composerCopy("当前还没有可压缩的会话。"));
          const sid =
            v.sid && live(v.sid).status !== "closed" ? v.sid : await execute();
          if (!sid) throw Error(composerCopy("无法取得当前会话的写入权。"));
          if (compactInFlight.current.has(sid))
            throw Error(composerCopy("压缩请求仍在处理中。"));
          compactInFlight.current.add(sid);
          try {
            await api.compact(sid);
            if (draftVersions.current.get(originKey) === version)
              setLocal((state) =>
                state.drafts[originKey] === original
                  ? withDraft(state, originKey, "")
                  : state,
              );
          } catch (error) {
            compactInFlight.current.delete(sid);
            throw error;
          }
        }}
        agentsOpen={agentsOpen}
        openAgents={() => {
          if (!visibleView) return;
          setAgentsFor(visibleView.key);
          dialog("agents");
        }}
        closeAgents={() => dialog("")}
        findBlocked={
          drawerOpen || rightReplacesChat || !!dlg || !!settingsRoute
        }
        prepareFind={() => {
          if (window.innerWidth <= 750) openNav(false);
        }}
        projectOpening={isAdd}
        composerSettings={
          composerSettings?.projectId === p?.id
            ? composerSettings?.value
            : undefined
        }
        project={
          p ? { ...p, name: ui.projectLabels?.[p.id] || p.name } : undefined
        }
        draft={draft}
        draftSkills={ui.draftSkills?.[dk] ?? []}
        imageRows={imageDrafts.rows(visibleView?.key ?? "")}
        annotationRows={annotationDrafts.rows(visibleView?.key ?? "")}
        annotationBusy={annotationPreparing.has(visibleView?.key ?? "")}
        annotationEditing={annotationDrafts.editing(visibleView?.key ?? "")}
        detachAnnotations={() => { if (visibleView) annotationDrafts.detach(visibleView.key); }}
        removeAnnotation={row => {
          if (row.available) void api.browserAnnotation(row.browser, "remove", row.draft.number, annotationDraftGuard(row)).then(result => { if (result.ok) annotationDrafts.remove(row.key); else fail(translate("未能删除批注，请重试。", "Could not delete the annotation. Try again.", "未能刪除批註，請重試。")); }).catch(error => fail(apiError(error)));
          else annotationDrafts.remove(row.key);
        }}
        editAnnotation={row => {
          if (!row.available || !visibleView || visibleView.key !== v?.key || !workspace.items.some(page => page.id === row.browser)) return;
          workspace.select(row.browser);
          revealWorkspace();
          requestAnimationFrame(() => requestAnimationFrame(() => {
            if (liveSelection.current.sel !== row.scope) return;
            void api.browserAnnotation(row.browser, "edit", row.draft.number, annotationDraftGuard(row)).then(result => { if (!result.ok) fail(translate("来源页面暂时无法编辑，请显示页面后重试。", "Show the source page and try editing again.", "來源網頁暫時無法編輯，請顯示網頁後重試。")); }).catch(error => fail(apiError(error)));
          }));
        }}
        pickImages={() => prepareDraftImages("picker")}
        addImages={(files) => prepareDraftImages(files)}
        removeImage={(id) => {
          if (visibleView) imageDrafts.remove(visibleView.key, id);
        }}
        reattachImage={async (ref) => {
          const origin = visibleView?.key;
          if (!origin) return false;
          await prepareDraftImages({ ref });
          return imageDrafts
            .rows(origin)
            .some((row) => row.image?.ref.id === ref && row.status === "ready");
        }}
        sendKey={ui.sendKey ?? "enter"}
        followUp={ui.followUp ?? "steer"}
        showContext={ui.showContext !== false}
        change={(text, operation) => editDraft(dk, text, operation)}
        recallFailedInput={(text) => {
          if (!v?.sid || !dk || v.busy || uiCurrent.current.drafts[dk])
            return false;
          const current = live(v.sid);
          if (
            current.status !== "idle" ||
            current.outcome !== "本轮失败" ||
            current.initialInput !== text ||
            (v.archiveState && v.archiveState !== "active")
          )
            return false;
          const submitted = submittedSkills.current.get(v.sid);
          setLocal((old) =>
            withDraft(
              old,
              dk,
              text,
              submitted?.text === text ? submitted.skills : undefined,
            ),
          );
          return true;
        }}
        recallSkillFollowUp={
          v?.sid && steeredSkills.current.get(v.sid)?.length
            ? () => {
                if (
                  !v.sid ||
                  !dk ||
                  v.busy ||
                  uiCurrent.current.drafts[dk] ||
                  live(v.sid).failureKind !== "skills"
                )
                  return false;
                const [first, ...rest] = steeredSkills.current.get(v.sid) ?? [];
                if (!first) return false;
                if (rest.length) steeredSkills.current.set(v.sid, rest);
                else steeredSkills.current.delete(v.sid);
                setLocal((old) => withDraft(old, dk, first.text, first.skills));
                return true;
              }
            : undefined
        }
        act={text => submitComposer(text)}
        archiveFailure={inlineArchiveFailure}
        dismissArchiveFailure={() => {
          if (inlineArchiveFailure)
            clearArchiveFailure(
              inlineArchiveFailure.projectId,
              inlineArchiveFailure.threadId,
            );
        }}
        restoreArchive={
          v?.tid && v.archiveState === "archived"
            ? () => {
                if (v.tid) void archiveAction(v.pid, v.tid, false);
              }
            : undefined
        }
        onForkOccupied={
          v?.tid && p
            ? () =>
                beginConversationFork(p.id, v.tid!, v.label || "", "latest")
            : undefined
        }
        onRefreshOccupied={
          v?.tid && p
            ? () =>
                void openHistorical(
                  p,
                  v.tid!,
                  v.label || "",
                  v.archiveState === "archived",
                )
            : undefined
        }
        review={() => {
          revealWorkspace();
          workspace.openChanges();
        }}
        openProject={() => void add()}
        openModelManagement={() => openSettings(undefined, undefined, "models")}
        repairModelService={(serviceId) =>
          openSettings(undefined, serviceId, "models")
        }
        openComposerProject={() => void add(true)}
        chooseComposerProject={selectComposerProject}
        composerProjects={projects
          .filter((project) => canReadProject(project.id))
          .map((project) => ({
            ...project,
            name: ui.projectLabels?.[project.id] || project.name,
          }))}
        openSkills={(insert) => {
          setSkillsInsertion(
            insert && visibleView && p
              ? { key: visibleView.key, projectId: p.id, insert }
              : undefined,
          );
          dialog("skills");
        }}
        chooseWorkingModel={changeWorkingModel}
        workbenchModel={workbenchModel}
        workbenchPermission={workbenchPermission?.mode}
        choosePermission={changeComposerPermission}
        prev={() => void previous()}
        historyBusy={!!historyBusy[sel]}
        pendingCount={
          (ui.pendingInputs?.[dk] ?? []).filter(
            (input) => !isManualStart(input),
          ).length
        }
        recoverPending={
          ui.pendingInputs?.[dk]?.some(isManualStart)
            ? undefined
            : () =>
                setLocal((state) => {
                  const pending = state.pendingInputs?.[dk] ?? [];
                  if (pending.some(isManualStart)) return state;
                  for (const sid of new Set(
                    pending.map((input) => input.sessionId),
                  ))
                    state = recoverDelivery(state, sid, undefined, undefined, false);
                  return state;
                })
        }
        queue={queueItems(ui, dk).map((item) => ({
          ...item,
          imagesUnavailable:
            !!item.images?.length &&
            !imageDrafts.ready("input:" + item.id, item.images) &&
            ui.queuedSteers?.[dk]?.id !== item.id,
        }))}
        queueClaim={ui.queuedSteers?.[dk]}
        canPromoteQueued={!!(v?.sid && activeSteerScope(v.sid))}
        promoteQueued={(id) => void promoteQueued(id)}
        reconcileQueued={() => void reconcileQueued()}
        queueItem={text => { void submitComposer(text, true); }}
        unqueue={unqueue}
        restoreQueued={restoreQueued}
        startQueue={() => void manualQueue()}
        queueBusy={
          receiptChecks.current.has(dk) ||
          (!!v?.sid && queueLocks.current.has(v.sid))
        }
        pauseQueue={(sid) => {
          cancelRequested.current.add(sid);
          armed.current.delete(sid);
          queueDue.current.delete(sid);
          revision((x) => x + 1);
        }}
      />
      {workspaceScope && p && v && (
        <RightWorkspace
          key={workspaceScope}
          workspace={workspace}
          project={p}
          open={rightOpen}
          suspended={rightSuspended}
          narrow={narrowRight}
          modal={rightModal}
          drawerOpen={drawerOpen}
          conversationTitle={conversationTitle(
            visibleView,
            live(v.sid || "").title,
          )}
          awaitingApproval={!!v.sid && live(v.sid).asks.length > 0}
          browserPreviewActivity={
            controlSurface === "preview" ? controlBar : undefined
          }
          backgroundBrowserActivity={
            controlSurface === "right" ? controlBar : undefined
          }
          close={closeWorkspace}
          returnTo={restoreRightFocus}
          annotationDelivery={
            v && (!v.archiveState || v.archiveState === "active")
              ? {
                  bind: browser => annotationDrafts.bind(browser, v.key),
                  finish: () => {
                    if (liveSelection.current.sel !== v.key) return;
                    workspace.setExpanded(false);
                    setFocusConversation({ key: v.key, revision: Date.now() });
                  },
                }
              : undefined
          }
          feedback={
            (!v.archiveState || v.archiveState === "active") && dk
              ? (s) => {
                  const selected = liveSelection.current;
                  const current = viewRefs.current[selected.sel];
                  if (
                    !current ||
                    selected.pid !== p.id ||
                    selected.sel !== v.key ||
                    selected.settingsRoute ||
                    selected.dlg ||
                    (current.archiveState &&
                      current.archiveState !== "active") ||
                    sourceDraftKey(current) !== dk
                  )
                    return false;
                  const currentDraft = uiCurrent.current.drafts[dk] ?? "";
                  editDraft(
                    dk,
                    (currentDraft ? currentDraft + "\n\n" : "") + s,
                  );
                  const editor =
                    shell.current?.querySelector<HTMLTextAreaElement>(
                      '[data-testid="composer-input"]',
                    );
                  if (rightReplacesChat) {
                    rightTrigger.current = editor ?? null;
                    closeWorkspace();
                  } else editor?.focus();
                  return true;
                }
              : undefined
          }
        />
      )}
      {problem && (
        <div className="toast" role="alert" inert={drawerOpen}>
          {problem}
          <IB n="close" label={tr("关闭提示")} onClick={() => fail("")} />
        </div>
      )}
      {((archiveFailure && !inlineArchiveFailure) || catalogNotice) && (
        <div
          className={
            "toast catalog-feedback" +
            (catalogNoticeVisible && catalogNotice?.lifetime === "transient"
              ? " catalog-success"
              : "")
          }
          role={
            !catalogNoticeVisible || catalogNotice?.lifetime === "persistent"
              ? "alert"
              : "status"
          }
          inert={drawerOpen}
          data-notice-id={catalogNoticeVisible ? catalogNotice?.id : undefined}
          data-testid={
            archiveFailure && !inlineArchiveFailure
              ? "archive-lock-conflict"
              : "catalog-notice"
          }
        >
          {archiveFailure && !inlineArchiveFailure
            ? archiveFailure.text
            : tr(catalogNotice?.text ?? "")}
          <IB
            n="close"
            label={
              archiveFailure && !inlineArchiveFailure
                ? tr("关闭归档提示")
                : "关闭操作提示"
            }
            onClick={() => {
              if (archiveFailure && !inlineArchiveFailure)
                clearArchiveFailure(
                  archiveFailure.projectId,
                  archiveFailure.threadId,
                );
              else if (catalogNotice)
                updateCatalogNotice((current) =>
                  dismissToastNotice(current, catalogNotice.id),
                );
            }}
          />
        </div>
      )}
      {archiveConfirmation && (
        <Dialog
          label={tr("停止并归档会话")}
          size="compact"
          description={tr(
            "此会话还有回合在运行。归档会停止当前回合，已保存的历史和草稿会保留。",
          )}
          close={() => setArchiveConfirmation(null)}
        >
          <footer className="nav-meta-actions">
            <button
              type="button"
              data-dialog-focus
              onClick={() => setArchiveConfirmation(null)}
            >
              {tr("取消")}
            </button>
            <button
              type="button"
              className="primary"
              onClick={() => {
                const { projectId, threadId } = archiveConfirmation;
                setArchiveConfirmation(null);
                void archiveAction(
                  projectId,
                  threadId,
                  true,
                  archiveConfirmation,
                );
              }}
            >
              {tr("停止并归档")}
            </button>
          </footer>
        </Dialog>
      )}
      {dlg === "remove-project" && removal && (
        <ProjectRemoveDialog
          label={removal.label}
          path={projects.find((project) => project.id === removal.id)?.path}
          busy={removeBusy}
          error={removeError}
          confirm={() => void confirmRemove()}
          close={() => {
            setRemoval(null);
            dialog("");
          }}
        />
      )}
      {p && dlg === "usage" && (
        <UsagePanel
          key={pid + ":" + sel}
          projectId={p.id}
          threadId={v?.tid || (v?.sid && live(v.sid).thread) || undefined}
          close={() => dialog("")}
        />
      )}
      {p && dlg === "skills" && (
        <SkillsCatalog
          key={p.id + ":" + sel}
          projectId={p.id}
          sessionId={visibleView?.sid}
          clear={() => {
            if (!visibleView || !dk || visibleView.archiveState === "archived")
              return;
            setLocal((old) =>
              withDraft(
                old,
                dk,
                clearDraftSkills(
                  old.drafts[dk] ?? "",
                  old.draftSkills?.[dk] ?? [],
                ),
                [],
              ),
            );
          }}
          close={() => dialog("")}
          insert={
            canInsertSkill
              ? (text) => {
                  if (!skillDraftIdle() || !skillsInsertion.insert(text))
                    return false;
                  dialog("");
                  return true;
                }
              : undefined
          }
        />
      )}
      {dlg === "search" && (
        <SessionSearch
          projects={projects.filter((p) => canReadProject(p.id))}
          close={() => dialog("")}
          open={(project, row) => {
            const existing =
              !row.archived &&
              sideRows(project).find((item) => item.id === row.id);
            if (existing) goRow(project, existing);
            else void openHistorical(project, row.id, row.title, row.archived);
          }}
        />
      )}
    </div>
  );
  const registeredProjects = settingsRoute
    ? projects
        .filter((project) => canReadProject(project.id))
        .map((project) => ({
          ...project,
          name: ui.projectLabels?.[project.id] || project.name,
        }))
    : [];
  return (
    <>
      <div className="workbench-root">{workbench}</div>
      {settingsRoute && (
        <SettingsPane
          browserActivity={
            controlSurface === "settings" ? controlBar : undefined
          }
          section={settingsRoute.section}
          onSection={(section) =>
            setSettingsRoute((route) =>
              route && route.section !== section
                ? { ...route, section }
                : route,
            )
          }
          close={closeSettings}
          closeDisabled={closeSettingsBlocked}
          switchDisabled={permissionSaving || isAdd || mcpBusy}
          theme={ui.theme || "system"}
          onTheme={(theme) => setLocal((old) => ({ ...old, theme }))}
          preferences={ui}
          onPreferences={(patch) => setLocal((old) => ({ ...old, ...patch }))}
          backgroundNotifications={{
            enabled: ui.backgroundNotifications === true,
            available:
              uiLoaded.current &&
              typeof api.setBackgroundNotifications === "function",
            saving: notificationSaving,
            problem:
              notificationProblem ||
              (uiLoaded.current ? "" : "无法读取本机通知设置。"),
            change: (enabled) => void changeBackgroundNotifications(enabled),
          }}
          archiveContent={
            <SettingsArchives
              projects={registeredProjects}
              open={(project, row) => {
                if (closeSettingsBlocked || dlg) return;
                closeSettings();
                void openHistorical(project, row.id, row.title, true);
              }}
              restore={(projectId, threadId) =>
                archiveAction(projectId, threadId, false)
              }
              onDeleted={(projectId, threadId) => {
                for (const view of Object.values(viewRefs.current))
                  if (view.pid === projectId && view.tid === threadId)
                    imageDrafts.discard(view.key);
                setViews((old) =>
                  Object.fromEntries(
                    Object.entries(old).filter(
                      ([, v]) => !(v.pid === projectId && v.tid === threadId),
                    ),
                  ),
                );
                removeActiveRow(projectId, threadId);
                void page(projectId);
              }}
            />
          }
          project={registeredProjects.find(
            (project) => project.id === settingsProject?.id,
          )}
          projects={registeredProjects}
          openingWorkspace={isAdd}
          workspaceOpenProblem={workspaceOpenProblem}
          onOpenWorkspace={() => {
            if (closeSettingsBlocked || dlg) return;
            setWorkspaceOpenProblem("");
            void add(false, {
              chosen: closeSettings,
              failed: () =>
                setWorkspaceOpenProblem(
                  "未能打开文件夹，请确认它仍在本机并可读取，然后重试。",
                ),
            });
          }}
          onRenameProject={() => {
            if (settingsProject)
              editMeta(
                "project",
                settingsProject.id,
                ui.projectLabels?.[settingsProject.id] || settingsProject.name,
              );
          }}
          permission={settings?.permission}
          permissionBusy={settingsBusy}
          permissionError={settingsProblem}
          onPermission={(mode) => void changePermission(mode)}
          retryPermission={() => setSettingsRetry((n) => n + 1)}
          mcpContent={
            <McpSettingsPane
              key={settingsProject?.id || "global-mcp"}
              projectId={settingsProject?.id}
              sessionId={
                settingsSession &&
                (settingsView?.tid || settingsSession.thread) &&
                settingsSession.status !== "closed"
                  ? settingsSid
                  : undefined
              }
              onWriting={setMcpBusy}
            />
          }
          modelContent={
            <ModelManagement
              key={settingsRoute.projectId || "global"}
              projectId={settingsRoute.projectId}
              embedded
              close={closeSettings}
              onExitBlockedChange={setModelExitBlocked}
              refreshVersion={permissionSharedVersion}
              initialServiceId={settingsRoute.modelServiceId}
              accepted={(snapshot) => {
                if (
                  snapshot.status !== "invalid" &&
                  settingsRoute.projectId &&
                  settingsRoute.projectId === p?.id
                ) {
                  const {
                    version,
                    diagnostic,
                    permission,
                    defaultProfile,
                    profiles,
                  } = snapshot;
                  // The permission panel loads independently on entry; a
                  // model snapshot must not replace its in-flight CAS base,
                  // and ModelSetup omits workingModel so preserve the current
                  // composer selection while its profile remains visible.
                  const nextProfiles = profiles.filter(
                    (profile) =>
                      profile.visible !== false &&
                      snapshot.services.some(
                        (service) =>
                          service.id === profile.service && service.visible,
                      ),
                  );
                  setComposerSettings((prev) => {
                    const previousWorking =
                      prev && prev.projectId === settingsRoute.projectId
                        ? prev.value.workingModel
                        : undefined;
                    const workingModel =
                      previousWorking &&
                      nextProfiles.some(
                        (profile) => profile.id === previousWorking.profile,
                      )
                        ? previousWorking
                        : undefined;
                    return {
                      projectId: settingsRoute.projectId!,
                      value: {
                        version,
                        diagnostic,
                        permission,
                        defaultProfile,
                        workingModel,
                        profiles: nextProfiles,
                      },
                    };
                  });
                }
              }}
            />
          }
        />
      )}
      {dlg === "fork" && forkSource && (
        <ForkDialog
          key={forkSource.generation}
          api={api}
          source={forkSource}
          mode={forkSource.mode}
          fixedCutoff={forkSource.fixedCutoff}
          pending={(cutoff) =>
            uiCurrent.current.pendingForks?.find(
              (r) =>
                r.projectId === forkSource.projectId &&
                r.threadId === forkSource.threadId &&
                r.cutoff === cutoff,
            )
          }
          prepare={async (cutoff) => {
            const existing = uiCurrent.current.pendingForks?.find(
              (r) =>
                r.projectId === forkSource.projectId &&
                r.threadId === forkSource.threadId &&
                r.cutoff === cutoff,
            );
            const request = existing || {
              projectId: forkSource.projectId,
              threadId: forkSource.threadId,
              operationId: crypto.randomUUID(),
              cutoff,
            };
            if (!existing) {
              if ((uiCurrent.current.pendingForks?.length || 0) >= 64)
                throw Error("fork_pending_limit");
              setLocal((old) => ({
                ...old,
                pendingForks: [...(old.pendingForks || []), request],
              }));
            }
            await persistDelivery();
            return request;
          }}
          settle={async (operationId) => {
            setLocal((old) => ({
              ...old,
              pendingForks: old.pendingForks?.filter(
                (r) => r.operationId !== operationId,
              ),
            }));
            await persistDelivery().catch((e) => fail(apiError(e)));
          }}
          success={(result) => {
            setCatalogNotice(tr("分叉会话已创建，可从左侧会话列表打开。"));
            refreshProject(forkSource.projectId, true);
            const origin = forkView.current,
              selected = liveSelection.current;
            if (
              activeFork.current === forkSource.generation &&
              selected.dlg === "fork" &&
              origin &&
              selected.pid === origin.pid &&
              selected.sel === origin.sel &&
              selected.settingsRoute === origin.settingsRoute &&
              selected.reviews === origin.reviews
            ) {
              dialog("");
              const project = projects.find(
                (p) => p.id === forkSource.projectId,
              );
              if (project)
                void openHistorical(project, result.threadId, tr("分叉会话"));
            }
          }}
          close={() => {
            activeFork.current = null;
            dialog("");
          }}
        />
      )}
      {dlg === "manage" && mg && (
        <RenameDialog
          kind={mg.kind}
          name={menuName}
          onName={setMenuName}
          busy={metaBusy}
          error={metaProblem}
          save={() => void rename()}
          close={() => dialog("")}
        />
      )}
    </>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
