import type { FollowUp, SendKey } from "./desktop-preferences";
import type { ModelCredentialStatus } from "./model-credential";
import type { PatchDetails, ToolActivity } from "./transcript-facts";

export type ManagedWorktree = {
  id: string;
  source: string;
  path: string;
  branch: string;
  base: string;
  owner: string;
  state: string;
};
export type WorktreeRequest = {
  action: "current" | "list" | "create" | "fork" | "diff" | "merge" | "cleanup";
  id?: string;
  thread?: string;
  cutoff?: number;
  discardIgnored?: boolean;
};
export type WorktreeReply = {
  current?: ManagedWorktree | null;
  worktrees?: ManagedWorktree[];
  worktree?: ManagedWorktree;
  files?: string[];
  ignoredFiles?: string[];
  summary?: string;
  diff?: string;
  merged?: boolean;
  conflicts?: string[];
  cleaned?: boolean;
  cleanupError?: string | null;
  project?: Project;
  threadId?: string | null;
};
export type Project = { id: string; path: string; name: string };
export type CatalogRevision = { catalog: string; project: string | null };
export type Page = {
  threads: { id: string; title: string; updatedAt: number }[];
  nextOffset: number | null;
};
export type ArchiveCursor = {
  projectId: string;
  id: string;
  updatedAt: number;
};
export type ArchiveRow = Page["threads"][number] & { projectId: string };
export type ArchivePage = {
  rows: ArchiveRow[];
  next: ArchiveCursor | null;
  incomplete: boolean;
};
export type SearchPage = {
  threads: (Page["threads"][number] & {
    archived: boolean;
    firstPrompt: string | null;
  })[];
  nextOffset: number | null;
  complete: boolean;
};
export type { LanguageState } from "./desktop-language";
import type { LanguageState } from "./desktop-language";
export type SubagentFeedbackKind =
  "message" | "completed" | "failed" | "cancelled";
export type EditInputAnchor = {
  sequence: number;
  inputId: string;
  sessionId: string;
  turnId: number;
};
export type MessageAction = {
  sessionId: string;
  turnId: number;
  stepId?: number;
  editInput?: EditInputAnchor;
  forkCutoff?: number;
};
export type EditInputDraft = {
  anchor: EditInputAnchor;
  text: string;
  attachments: ImageAttachmentRef[];
  unavailableIndexes: number[];
};
export type EditInputReceipt =
  | { status: "committed"; sequence: number }
  | { status: "not_committed"; code?: string }
  | { status: "unknown" };
export type EditInputCommit = {
  anchor: EditInputAnchor;
  operationId: string;
  inputId: string;
  text: string;
  retainedIndexes: number[];
  imageKeys: string[];
};
export type PeerTarget = {
  threadId: string;
  repo: string;
  dispatchId?: string;
};
export type RewindPoint = {
  recovery?: boolean;
  id: string;
  label: string;
  files?: number;
  cutoff?: number;
  protection: boolean;
};
export type RewindPreview = {
  nextDiffOffset?: number | null;
  id: string;
  files: { path: string; kind: string }[];
  diff: string;
  conflicts: string[];
  token: string;
  coverage: string;
};
export type RewindRequest =
  | { op: "list" }
  | { op: "preview"; id: string; diff_offset?: number }
  | { op: "set_retention"; turns: number }
  | {
      op: "confirm";
      id: string;
      token: string;
      mode: "code" | "code_and_conversation" | "conversation";
      overwrite: boolean;
      target_id: string;
    };
export type RewindResult = {
  points?: RewindPoint[];
  retention?: number;
  coverage?: string;
  restored?: boolean;
  undoId?: string;
  fork?: ForkResult;
} & Partial<RewindPreview>;
export type Entry = {
  id: string;
  kind:
    | "user"
    | "assistant"
    | "tool"
    | "status"
    | "subagent_feedback"
    | "peer_thread"
    | "command_activity";
  text: string;
  feedback?: SubagentFeedbackKind | null;
  source_thread_id?: string;
  source_title?: string;
  source_workspace?: string;
  is_result?: boolean;
  passive?: boolean;
  peerTarget?: PeerTarget;
  toolCallKey?: string;
  detail?: string;
  error?: boolean;
  activity?: ToolActivity;
  elapsedMs?: number;
  turnKey?: string;
  patch?: PatchDetails;
  attachments?: ImageAttachmentRef[];
  forkCutoff?: number;
  editInput?: EditInputAnchor;
};
export type ChildRecord = {
  id: string;
  name: string;
  state: string;
  model: string | null;
  task?: string | null;
  reason?: string | null;
};
export type ChildCatalog = {
  items: ChildRecord[];
  truncated: boolean;
  authority?: "parent_runtime_view" | "read_only_snapshot";
};
export type ChildView = History & {
  child?: ChildRecord;
  authority?: string;
  sequence?: number;
  partialTail?: boolean;
};
export type ArchiveState = "active" | "archived" | "unavailable";
export type ForkChoices = {
  points: { sequence: number; ordinal: number; label: string }[];
  active: boolean;
  truncated: boolean;
};
export type ForkResult = { threadId: string; cutoff: number };
export type History = {
  compatibilityWarning?: boolean;
  workingModel?: WorkingModel | null;
  forkOrigin?: {
    threadId: string;
    cutoff: number;
    repositoryRoot?: string | null;
  } | null;
  entries: Entry[];
  before: number | null;
  archiveState?: ArchiveState;
  occupied?: boolean;
};
/** Existing recorded main-thread tokens, never price or quota. */
export type UsageTokens = {
  input: string;
  cached: string | null;
  cacheWrite: string | null;
  output: string;
};
export type PrefixChange =
  "rules" | "tools" | "skills" | "model_protocol" | "checkpoint";
export type Usage = UsageTokens & {
  recent?: (UsageTokens & { changes: PrefixChange[] | null })[];
  context?: {
    rules: string;
    tools: string;
    images: string;
    history: string;
  } | null;
  requests: string;
  last: (UsageTokens & { model: string | null }) | null;
  historyIncomplete: boolean;
  partialTail: boolean;
};
export type WorkingReasoning = {
  mode: "off" | "service_default" | "enabled";
  effort?: string;
};
export type WorkingModel = {
  profile: string;
  model: string;
  name: string;
  reasoning: WorkingReasoning;
  userImages?: true;
  /** Offline candidate only. Never permission to send before openSession preparation. */
  userImagesPending?: true;
};
export type ImageDraftScope = {
  projectId: string;
  threadId?: string;
  editId?: string;
};
export type ImageAttachmentRef = {
  id: string;
  mime: string;
  width: number;
  height: number;
  byte_len: number;
};
export type ImageAttachmentPreview = {
  ref: ImageAttachmentRef;
  preview: string;
};
export type DraftImage = ImageAttachmentPreview & { key: string };
export type WorkingModelResult = {
  workingModel: WorkingModel | null;
  replaced: boolean;
  problem: string | null;
  remembered: boolean;
};
export type Settings = {
  diagnostic?: "no_visible_profile" | "configured";
  profiles: {
    id: string;
    model: string;
    credentialStatus?: ModelCredentialStatus;
    displayName?: string | null;
    service?: string;
    serviceLabel?: string | null;
    backend?: string;
    reasoning?: unknown;
    reasoningLevels?: string[];
    reasoningChoices?: {
      value: string;
      mode: "off" | "service_default" | "enabled";
      effort?: string;
    }[];
    reasoningSource?:
      | "declared"
      | "official_reference"
      | "cached_catalog"
      | "cached_account"
      | "unknown";
    protocol?: string;
  }[];
  defaultProfile: string | null;
  workingModel?: WorkingModel | null;
  version: string;
  permission: string;
};
export type ModelProtocolId =
  | "chat_completions"
  | "responses"
  | "gemini_generate_content"
  | "anthropic_messages";
export type ModelServiceAuth =
  "none" | "environment" | "protected" | "account" | "google_adc";
export type ModelSetup = Omit<Settings, "profiles"> & {
  status: "empty" | "configured" | "invalid";
  serviceCleanupPending?: true;
  canRestore: boolean;
  protectedStorage: boolean;
  providers: {
    backend: string;
    label: string;
    baseUrl: string | null;
    protocols: ModelProtocolId[];
    protocolAutomatic?: boolean;
    authKind?: "key" | "google_adc";
    catalogAvailable?: boolean;
  }[];
  services: {
    id: string;
    backend: string;
    displayName: string | null;
    label?: string;
    baseUrl: string | null;
    authKind: ModelServiceAuth;
    vertex?: { project: string; location: string } | null;
    catalogAvailable?: boolean;
    catalogSource?:
      "endpoint" | "bundled_reference" | "vertex_publisher" | "models_dev";
    probeAvailable: boolean;
    additionalTools?: boolean;
    credentialStatus?: Settings["profiles"][number]["credentialStatus"];
    visible: boolean;
    reasoningDialect: string | null;
    reasoningLevels: string[];
    connected?: boolean;
    catalogError?: string | null;
    catalogErrorCode?: string | null;
    catalogAt?: string | null;
    catalogLoading?: boolean;
    catalogModels?: { id: string; label: string }[];
  }[];
  profiles: (Settings["profiles"][number] & {
    imageInput?: "auto" | "enabled" | "disabled";
    toolImageInput?: boolean;
    protocolChoice?: ModelProtocolId | "auto";
    visible: boolean;
    contextWindowTokens: number;
    maxOutputTokens: number;
    contextMode?: "manual" | "auto";
    compactThresholdMode?: "manual" | "auto";
  })[];
};
export type ModelSetupDraft = {
  profileId?: string;
  serviceId?: string;
  backend?: string;
  baseUrl?: string;
  serviceName?: string;
  vertex?: { project: string; location: string };
  model: string;
  displayName?: string;
  protocol: ModelProtocolId | "auto";
  // No secret or credential handle can enter the main renderer.
  auth:
    | { kind: "keep" | "none" | "protected" | "google_adc" }
    | { kind: "environment"; variable: string };
  reasoningDialect?: string;
  reasoningLevels?: string[];
  contextWindowTokens?: number;
  maxOutputTokens?: number;
  imageInput?: "auto" | "enabled" | "disabled";
  toolImageInput?: boolean;
  additionalTools?: boolean;
  makeDefault?: boolean;
};
export type SavedModelSetup = ModelSetup & { savedProfileId: string };
export type ModelServiceDraft = Pick<
  ModelSetupDraft,
  | "serviceId"
  | "backend"
  | "baseUrl"
  | "serviceName"
  | "vertex"
  | "auth"
  | "reasoningDialect"
  | "reasoningLevels"
  | "additionalTools"
>;
export type ModelKeyTarget = Pick<
  ModelSetupDraft,
  "serviceId" | "backend" | "baseUrl"
>;
export type KeyFieldBounds = {
  x: number;
  y: number;
  width: number;
  height: number;
};
export type KeyFieldState = { ready: boolean; hasValue: boolean };
export type ModelProbe = { status: "passed"; profileId: string };
export type Review = {
  kind: "git" | "not-repo";
  files: { path: string; status: string; staged: boolean; unstaged: boolean }[];
  truncated: boolean;
};
export type Patch = {
  path: string;
  patch: string;
  truncated: boolean;
  binary: boolean;
};
export type LastView = {
  projectId: string;
  threadId?: string;
  draftKey?: string;
};
/** Navigation only: native notification clicks cannot request execution. */
export type NotificationTarget = { projectId: string; threadId: string };
export type DesktopSkillReference = { id: string; name: string };
export type PendingDesktopInput = {
  id: string;
  sessionId: string;
  text: string;
  isSteer?: boolean;
  annotation?: true;
  /** References only; staging keys and image bytes never enter ShellUI. */
  images?: ImageAttachmentRef[];
  skills?: import("./draft-skills").DraftSkill[];
};
/** The original queue row remains the only recoverable copy until settlement. */
export type QueuedSteerClaim = {
  id: string;
  connection: string;
  thread: string;
  session: string;
  turn: number;
  uncertain?: true;
};
export type PendingFork = {
  projectId: string;
  threadId: string;
  operationId: string;
  cutoff?: number;
};
export type PendingSentEdit = {
  projectId: string;
  threadId: string;
  operationId: string;
  inputId: string;
};
export type ShellUI = {
  /** A confirmed click whose durable result has yet to be read back. */
  pendingSentEdits?: PendingSentEdit[];
  /** User-initiated fork reconciliation only; never replayed automatically. */
  pendingForks?: PendingFork[];
  queuedIds?: Record<string, string[]>;
  queuedSteers?: Record<string, QueuedSteerClaim>;
  pendingInputs?: Record<string, PendingDesktopInput[]>;
  queuedKinds?: Record<string, ("text" | "compact" | "annotation")[]>;
  queuedImages?: Record<string, ImageAttachmentRef[][]>;
  /** Navigation only: never a running session, permission, or execution request. */
  lastView?: LastView;
  drafts: Record<string, string>;
  draftSkills?: Record<string, import("./draft-skills").DraftSkill[]>;
  queuedDrafts?: Record<string, string[]>;
  queuedSkills?: Record<string, import("./draft-skills").DraftSkill[][]>;
  threadLabels?: Record<string, string>;
  projectLabels?: Record<string, string>;
  archivedThreads?: string[];
  favoriteThreads?: string[];
  sidebarWidth?: number;
  reviewWidth?: number;
  theme?: "light" | "dark" | "system";
  sendKey?: SendKey;
  followUp?: FollowUp;
  uiFontSize?: number;
  codeFontSize?: number;
  showContext?: boolean;
  backgroundNotifications?: boolean;
};
export type Body = {
  type: string;
  turn?: number;
  thread?: string;
  session?: string;
  step?: number;
  call?: number;
  input_id?: string;
  tool?: string;
  content?: string;
  text?: string;
  outcome?: string;
  is_error?: boolean;
  items?: { index: number; content: string }[];
  [key: string]: unknown;
};
export type Ask = {
  request_id: number;
  thread_id: string;
  session_id: string;
  turn: number;
  step: number;
  call: number;
  tool: string;
  arguments: unknown;
  reason?: string | null;
  command_policy_reason?: string | null;
  persistent_prefix?: string[] | null;
  forced_ask?: boolean;
  scope?: unknown;
  additional_permissions?: unknown;
};
export type PublicFrame =
  | { kind: "event"; seq: number; event: Body }
  | { kind: "approval"; request: Ask }
  | { kind: "approval_failed"; request_id: number; reason: string }
  | { kind: "approval_invalidated"; request_id: number }
  | { kind: "disconnected"; reason: string };
export type Notice = { id: string; frame: PublicFrame };
export type Session = {
  id: string;
  projectId: string;
  threadId?: string;
  restored?: { history_entries: number; conversation: Body[] } | null;
  workingModel?: WorkingModel;
};
export type Decision = "once" | "session" | "persistent" | "deny" | "abort";
export type PolicyRule = {
  id: string;
  source: string;
  pattern: string[][];
  decision: "allow" | "prompt" | "forbidden";
  justification?: string | null;
  enabled: boolean;
};
export type PolicySnapshot = {
  revision: string;
  rules: PolicyRule[];
  files: string[];
  diagnostics: string[];
};
export type PolicyFile = { name: string; revision: string; content: string };
export type PolicyFileReply = { file: PolicyFile } | { problem: string };
export type PolicySaveReply =
  { snapshot: PolicySnapshot } | { problem: string };
export type PermissionMode = "ask" | "auto" | "full_access";
export type PermissionState = {
  mode: PermissionMode;
  version: number;
  autoAvailable: boolean;
};
export type DraftPermission = { mode: PermissionMode; confirmation?: string };
export type DesktopSources = {
  platform: string;
  sharedConfig: string | null;
  desktopState: string;
};
export type McpTransport = "streamable_http" | "stdio";
export type McpAuthorization =
  "signedOut" | "authorized" | "reauthorizationRequired" | "unavailable";
export type McpRuntimeStatus =
  | { state: "inactive" | "pending" | "refreshing" | "ready" }
  | { state: "partial"; serverErrors: Record<string, string> }
  | { state: "failed"; code: string };
export type McpDestination =
  | {
      transport: "streamable_http";
      url: string;
      oauth?: { issuer?: string; clientId?: string };
    }
  | {
      transport: "stdio";
      command: string;
      args?: string[];
      cwd?: string;
      envVars?: string[];
    };
export type McpEdit =
  | { action: "add"; id: string; destination: McpDestination }
  | {
      action: "update";
      id: string;
      destination?: McpDestination;
      enabledTools?: string[];
      /** Discovery is allowed by default except for these exact names. */
      deniedTools?: string[];
      allowResources?: boolean;
    }
  | { action: "setTrustReadOnlyHints"; id: string; trusted: boolean }
  | { action: "setEnabled"; id: string; enabled: boolean }
  | { action: "remove"; id: string };
export type PluginAction =
  | "install"
  | "enable"
  | "disable"
  | "uninstall"
  | "retry_cleanup"
  | "restore"
  | "credential_save"
  | "credential_clear"
  | "set_options"
  | "oauth_disconnect";
export type PluginGhStatus =
  | "notChecked"
  | "notInstalled"
  | "notAuthenticated"
  | "authenticated"
  | "unavailable";
export type PluginOptionValue = boolean | string[];
export type PluginOption = {
  id: string;
  label: string;
  labelZh?: string;
  description?: string;
  descriptionZh?: string;
} & (
  | { kind: "toggle"; value: boolean }
  | {
      kind: "multiSelect";
      value: string[];
      choices: { id: string; label: string; labelZh?: string }[];
    }
);
export type GoogleClientInput = {
  clientId: string;
  clientSecret: string;
  desktop?: boolean;
};
export type GithubLoginProgress = {
  attemptId: string;
  phase: "confirming" | "browser";
};
export type GoogleSetup = {
  callback: string;
  email?: string;
  hasClient: boolean;
  gmail: boolean;
  drive: boolean;
  writeState: Record<"drive" | "gmail", "ready" | "needsAuthorization">;
};
export type ExternalSourceKind = "github" | "registry" | "local";
export type ExternalSource =
  | {
      kind: "github";
      repository: string;
      commit: string;
      reference?: string;
      subdirectory?: string;
    }
  | { kind: "local"; path?: string };
export type PluginCatalog = {
  id: string;
  name: string;
  entries: { id: string; name: string; description?: string }[];
  diagnostics?: string[];
};
export type PluginCatalogSnapshot = {
  version: string;
  catalogs: PluginCatalog[];
};
export type PluginCatalogKind = "github" | "local" | "https";
export type ExternalUpdateStatus = {
  id: string;
  commit: string;
  status: "available" | "current" | "pinned";
};
export type ExternalSkill = { name: string; description?: string };
export type ExternalService = {
  id: string;
  transport: string;
  endpoint?: string;
  auth: "discover_at_connection" | "not_applicable";
  blockedReason?: string;
  envLiterals?: Record<string, string>;
  status?: string;
  hasCredential?: boolean;
  authMode?: "none" | "bearer" | "oauth";
  authorization?: "signedOut" | "authorized" | "expired" | "unavailable";
  enabledTools: string[];
  /** Presence (including an empty array) identifies default admission. */
  deniedTools?: string[];
  desiredDeniedTools?: string[];
  desiredTools?: string[];
};
export type ExternalPackage = {
  id: string;
  name: string;
  description?: string;
  version?: string;
  source?: ExternalSource;
  digest?: string;
  recoveryDigest?: string;
  packageReady?: boolean;
  skills: ExternalSkill[];
  services: ExternalService[];
};
export type ExternalRegistryChoice = { id: string; name: string };
export type ExternalInstallPreview =
  | { kind: "package"; ticket: string; package: ExternalPackage }
  | {
      kind: "registry";
      ticket: string;
      entries: ExternalRegistryChoice[];
      diagnostics?: string[];
    };
export type PluginPortableFacts = {
  enabled: boolean;
  options?: {
    readonly?: boolean;
    drive?: boolean;
    gmail?: boolean;
    drive_write?: boolean;
    gmail_write?: boolean;
    toolsets?: string[];
  };
  source?:
    | { kind: "local"; digest: string }
    | {
        kind: "github";
        repository: string;
        commit: string;
        digest: string;
        reference?: string;
        subdirectory?: string;
      };
  tools?: {
    serverId: string;
    enabledTools: string[];
    deniedTools?: string[];
  }[];
};
export type PluginPortableField =
  | "enabled"
  | "drive"
  | "gmail"
  | "drive_write"
  | "gmail_write"
  | "readonly"
  | "toolsets"
  | "wanted_tools"
  | "local_tools"
  | "wanted_denied_tools"
  | "local_denied_tools"
  | "builtin_tools";
export type PluginPortableDetail = {
  field: PluginPortableField;
  serverId?: string;
  before: boolean | string[] | null;
  after: boolean | string[] | null;
};
export type PluginPortablePrerequisite =
  | "package_required"
  | "local_tool_confirmation"
  | "workspace_check_required"
  | "drive_write_scope_required"
  | "gmail_write_scope_required"
  | "credentials_required"
  | "oauth_required";
export type PluginImportPreview = {
  ticket: string;
  changes: {
    id: string;
    kind: "add" | "update" | "skip" | "conflict" | "needs_review_update";
    reason?: string;
    desired?: PluginPortableFacts;
    previous?: PluginPortableFacts;
    details: PluginPortableDetail[];
    prerequisites: PluginPortablePrerequisite[];
  }[];
};
export type ExternalProbe = {
  status: string;
  diagnostic?: string;
  tools: McpProbeReport["tools"];
};
export type PluginSettings = {
  version: string;
  diagnostics?: { entry: string; code: string }[];
  items: {
    id: string;
    name: string;
    description: string;
    descriptionZh?: string;
    version: string;
    homepage?: string;
    icon: string;
    localCli?: boolean;
    githubDeviceLogin?: boolean;
    githubDeviceConnected?: boolean;
    authKind:
      "optionalKey" | "githubDevice" | "oauth" | "googleWorkspace" | "none";
    external?: ExternalPackage;
    google?: GoogleSetup;
    ghStatus?: PluginGhStatus;
    toolDiagnostics?: {
      name: string;
      diagnostic: { code: string; path: string } | null;
    }[];
    authorization?: "signedOut" | "authorized" | "expired" | "unavailable";
    options: PluginOption[];
    cleanupPending?: boolean;
    installed: boolean;
    enabled: boolean;
    hasCredential: boolean;
    status:
      | "not_installed"
      | "enabled"
      | "connected"
      | "ready"
      | "disabled"
      | "error"
      | "needs_setup"
      | "auth_expired";
    mcpStatus:
      | "unavailable"
      | "not_checked"
      | "connected"
      | "ready"
      | "error"
      | "disabled"
      | "needs_setup"
      | "auth_expired";
    skillStatus:
      "mounted" | "disabled" | "not_installed" | "unavailable" | "error";
    diagnostic?: string;
    mcp?: {
      id: string;
      enabledTools: string[];
    } & (
      | { transport: "streamable_http"; endpoint: string }
      | { transport: "google" }
    );
    skill?: { name: string; description: string };
  }[];
};
export type McpSettings = {
  version: string;
  servers: {
    id: string;
    transport: McpTransport | "google";
    enabled: boolean;
    enabledTools: string[];
    /** Presence (including an empty array) identifies default admission. */
    deniedTools?: string[];
    allowResources: boolean;
    trustReadOnlyHints?: boolean;
    configurationError?: "invalid_configuration";
    owner?: string;
    /** An HTTP origin only. Saved full path and local launch data are write-only. */
    httpOrigin?: string;
    authorization?: McpAuthorization;
  }[];
};
export type McpProbeReport = {
  status:
    | "available"
    | "unavailable"
    | "unsupportedPlatform"
    | "policyDenied"
    | "cancelled"
    | "needsAuthorization"
    | "insufficientScope";
  tools: {
    name: string;
    description?: string;
    schemaSupported: boolean;
    schemaDiagnostic?: { code: string; path: string };
  }[];
  /** A verified initialize declaration, not current runtime availability. */
  resources?: "advertised" | "notAdvertised";
  code: string | null;
  /** Bounded, redacted diagnostics from an explicit local probe only. */
  stderrTail?: string;
  cleanup:
    "notStarted" | "processGroupReclaimed" | "transportClosed" | "unconfirmed";
};

export type TerminalEvent =
  | { id: string; kind: "data"; seq: number; data: string }
  | { id: string; kind: "exit"; code: number; signal?: number };

export type BrowserPreviewState = {
  url: string;
  attempted: string;
  loading: boolean;
  canBack: boolean;
  canForward: boolean;
  problem?:
    | "address"
    | "outside"
    | "insecure"
    | "private"
    | "certificate"
    | "popup"
    | "download"
    | "load"
    | "authentication"
    | "controlBoundary"
    | "unavailable"
    | "stopped";
};
export type BrowserPreviewRect = {
  x: number;
  y: number;
  width: number;
  height: number;
};
export type LocalPagePreviewState = {
  content: "loading" | "ready" | "failed";
  title: string;
  visible: boolean;
  notice?: "outside" | "other_page" | "popup" | "load";
  omissions: { unavailable: number; unsupported: number; too_large: number };
};
export type BrowserAnnotationAnchor = {
  tag: string;
  id?: string;
  classes: string[];
  selector: string;
  rect: BrowserPreviewRect;
  text: string;
  styles: { display: string; fontSize: string; color: string; padding: string };
};
export type BrowserAnnotationRefusal =
  | "loading"
  | "not_presented"
  | "viewport_too_small"
  | "editor_unavailable"
  | "private_traffic"
  | "document_unverified"
  | "busy"
  | "element_restricted";
export type BrowserAnnotationResult =
  { ok: true } | { ok: false; reason: BrowserAnnotationRefusal };
export type BrowserAnnotationSelection = {
  number: number;
  draftRevision?: string;
  anchor: BrowserAnnotationAnchor;
  note?: string;
  image?: string;
  imageUnavailable?: true;
};
export type BrowserPreviewEvent =
  | { id: string; kind: "state"; state: BrowserPreviewState }
  | { id: string; kind: "escape" }
  | { id: string; kind: "annotation"; active: boolean; reset?: true }
  | {
      id: string;
      kind: "annotation-drafts";
      documentRevision: number;
      drafts: BrowserAnnotationSelection[];
      active: boolean;
      editing: boolean;
      available: boolean;
    }
  | { id: string; kind: "annotation-finish"; documentRevision: number }
  | {
      id: string;
      kind: "annotation-pick";
      selection?: BrowserAnnotationSelection;
      reason?: BrowserAnnotationRefusal;
    }
  | { id: string; kind: "annotation-shortcut" };

export type BrowserControlStatus = {
  connection: string;
  scope: string;
  tab: string;
  stopToken: string;
  origin: string;
  phase: "running" | "observing" | "acting" | "opening" | "paused";
};

export type WorkspaceAction =
  | { action: "query" }
  | { action: "activate"; tab_id: string; line?: number }
  | { action: "close"; tab_id: string };
export type WorkspaceContentState =
  "unloaded" | "loading" | "ready" | "failed" | "unsupported";
export type WorkspaceTabInfo = {
  tab_id: string;
  kind: string;
  label: string;
  content_state: WorkspaceContentState;
  can_close: boolean;
  problem?: string;
  operable?: boolean;
};
export type WorkspaceLineStatus =
  "presented" | "line_unavailable" | "not_presented";
export type WorkspaceReceipt = {
  status:
    | "opened"
    | "queried"
    | "activated"
    | "closed"
    | "unknown_tab"
    | "unsupported_tab"
    | "close_failed"
    | "not_presented"
    | "line_unavailable"
    | "snapshot_limit";
  tab_id?: string;
  reused?: boolean;
  snapshot_preserved?: true;
  presentation_reason?: string;
  presentation_pending?: true;
  line_status?: WorkspaceLineStatus;
  selected_tab_id: string | null;
  panel_visible: boolean;
  tabs: WorkspaceTabInfo[];
  truncated?: boolean;
};
export type DesktopDisplayTarget = (
  | { kind: "file"; path: string; line?: number }
  | {
      kind: "external_file";
      snapshot_id: string;
      snapshot: WorkspaceFileSnapshot;
      line?: number;
    }
  | { kind: "local_page" }
  | { kind: "web"; url: string }
  | { kind: "changes" }
  | {
      kind: "turn_diff";
      diff: string;
      receipt_call: number;
      truncated: boolean;
    }
  | { kind: "workspace"; action: WorkspaceAction }
) & { presentation?: "background" | "show" };
export type DesktopDisplayOutcome =
  | "displayed"
  | "opened_in_workspace"
  | "browser_open_limit"
  | "browser_stopped"
  | "browser_route_unmatched"
  | "browser_target_blocked"
  | "target_unavailable"
  | "client_unavailable"
  | { workspace: WorkspaceReceipt };
export type WorkbenchWindowPresentation = "visible" | "minimized" | "hidden";
export type DesktopDisplayNotice = {
  id: number;
  connection: string;
  projectId: string;
  thread: string;
  session: string;
  turn: number;
  call: number;
  target: DesktopDisplayTarget;
  expiresAt: number;
  windowVisible: boolean;
  workspaceScope: string;
};
export type WorkspaceFileEntry = { path: string; kind: "directory" | "file" };
export type WorkspaceFileList = {
  items: WorkspaceFileEntry[];
  limited: boolean;
};
export type WorkspaceFilePreview =
  | { kind: "text" | "markdown"; text: string; size: number }
  | { kind: "image"; data: string; size: number }
  | { kind: "unsupported" | "large"; size: number };

export type WorkspaceFileSnapshot = Readonly<{
  name: string;
  preview: WorkspaceFilePreview;
}>;

export type GlobalRuleFile = {
  path: string;
  content: string;
  version: string;
  exists: boolean;
  active: boolean;
};

export interface DesktopAPI {
  pickImages(scope: ImageDraftScope): Promise<DraftImage[]>;
  prepareImage(scope: ImageDraftScope, bytes: ArrayBuffer): Promise<DraftImage>;
  attachmentPreview(
    projectId: string,
    threadId: string,
    refId: string,
  ): Promise<ImageAttachmentPreview>;
  attachmentThumbnail(
    projectId: string,
    threadId: string,
    refId: string,
  ): Promise<ImageAttachmentPreview>;
  reattachImage(scope: ImageDraftScope, refId: string): Promise<DraftImage>;
  releaseImages(keys: string[]): Promise<void>;
  browserPreviewOpen(
    project: string,
    scope: string,
  ): Promise<{ id: string; state: BrowserPreviewState }>;
  browserPreviewNavigate(
    id: string,
    action: "address" | "back" | "forward" | "reload",
    address?: string,
  ): Promise<void>;
  browserPreviewPresent(
    id: string,
    bounds: BrowserPreviewRect | null,
    escape?: boolean,
  ): Promise<void>;
  browserPreviewClose(id: string): Promise<void>;
  browserAnnotation(
    id: string,
    action:
      | "start"
      | "stop"
      | "parent"
      | "child"
      | "edit"
      | "remove"
      | "finish"
      | "clear"
      | "hide",
    number?: number,
    note?: string | { documentRevision: number; draftRevision?: string },
  ): Promise<BrowserAnnotationResult>;
  localPagePresent(
    project: string,
    scope: string,
    id: string,
    bounds: BrowserPreviewRect | null,
  ): Promise<boolean>;
  localPageClose(project: string, scope: string, id: string): Promise<boolean>;
  localPageState(
    project: string,
    scope: string,
    id: string,
  ): Promise<LocalPagePreviewState | null>;
  onLocalPage(
    fn: (event: { id: string; state: LocalPagePreviewState }) => void,
  ): () => void;
  browserControlStop(token: string): Promise<void>;
  browserControlPause(token: string, paused: boolean): Promise<void>;
  onBrowserControl(
    fn: (status: BrowserControlStatus | null) => void,
  ): () => void;
  onBrowserPreview(fn: (event: BrowserPreviewEvent) => void): () => void;
  terminalOpen(project: string): Promise<{ id: string; shell: string }>;
  terminalReady(id: string): Promise<void>;
  terminalConsumed(id: string, seq: number): Promise<void>;
  terminalInput(id: string, data: string): Promise<void>;
  terminalResize(id: string, cols: number, rows: number): Promise<void>;
  terminalClose(id: string): Promise<void>;
  onTerminal(fn: (event: TerminalEvent) => void): () => void;
  desktopSources(): Promise<DesktopSources>;
  openWebLink(url: string): Promise<void>;
  projects(): Promise<Project[]>;
  catalogRevision(projectId?: string): Promise<CatalogRevision>;
  chooseProject(): Promise<Project | null>;
  worktree?(
    projectId: string,
    request: WorktreeRequest,
  ): Promise<WorktreeReply>;
  removeProject(projectId: string): Promise<Project[]>;
  threads(
    projectId: string,
    offset?: number,
    limit?: number,
    archived?: boolean,
  ): Promise<Page>;
  archiveCatalog(
    projectIds: string[],
    query: string,
    after: ArchiveCursor | null,
  ): Promise<ArchivePage>;
  searchThreads(
    projectId: string,
    query: string,
    offset?: number,
  ): Promise<SearchPage>;
  deleteArchivedThread(
    projectId: string,
    threadId: string,
  ): Promise<{ deleted: boolean; cleanupWarning?: boolean }>;
  language(): Promise<LanguageState>;
  projectMemory(
    projectId: string,
    request: MemoryRequest,
  ): Promise<MemoryResult>;
  verification(
    projectId: string,
    thread: string,
    change?: VerifyAction,
  ): Promise<VerifyView>;
  hooks(projectId: string, change?: HookAction): Promise<HookSource[]>;

  policySnapshot(): Promise<PolicySnapshot>;
  readPolicyFile(name: string): Promise<PolicyFileReply>;
  savePolicyFile(
    name: string,
    revision: string,
    content: string,
  ): Promise<PolicySaveReply>;
  setPolicyRule(id: string, enabled: boolean): Promise<PolicySnapshot>;
  removePolicyRule(id: string): Promise<PolicySnapshot>;
  globalRules(): Promise<GlobalRuleFile>;
  saveGlobalRules(version: string, content: string): Promise<GlobalRuleFile>;
  setLanguage(preference: string, version: string): Promise<LanguageState>;
  archiveState(projectId: string, threadId: string): Promise<ArchiveState>;
  archiveThread(projectId: string, threadId: string): Promise<void>;
  restoreThread(projectId: string, threadId: string): Promise<void>;
  history(
    projectId: string,
    threadId: string,
    before?: number,
    limit?: number,
    beforeEditSequence?: number,
  ): Promise<History>;
  queuedSteerReceipt(
    projectId: string,
    threadId: string,
    runtimeSessionId: string,
    turn: number,
    inputId: string,
  ): Promise<{ status: "recorded" | "not_recorded" | "uncertain" }>;
  usage(projectId: string, threadId: string): Promise<Usage>;
  skills(projectId: string): Promise<{
    items: {
      id: string;
      name: string;
      displayName: string;
      shortDescription: string;
      description: string;
      source: string;
      pluginId?: string;
      pluginOrigin?: "builtin" | "external";
      origin: string | null;
      enabled: boolean;
      implicit: boolean;
    }[];
    complete: boolean;
    diagnosticCount: number;
    version: string;
  }>;
  collaborationView(
    sessionId: string,
    parent: string,
    child?: string,
    before?: number,
  ): Promise<ChildCatalog | ChildView>;
  setSkillEnabled(
    projectId: string,
    id: string,
    enabled: boolean,
    version: string,
    sessionId?: string,
  ): Promise<
    Awaited<ReturnType<DesktopAPI["skills"]>> & {
      sessionUpdate?: "applied" | "unavailable";
    }
  >;
  refreshSessionSkills(
    sessionId: string,
  ): Promise<{ status: "queued" | "refreshed" }>;
  mcpPublishedTools(sessionId: string): Promise<{ tools: string[] }>;
  childAgents(
    projectId: string,
    threadId: string,
  ): Promise<{
    items: { id: string; name: string; state: string; model: string | null }[];
    truncated: boolean;
  }>;
  childHistory(
    projectId: string,
    threadId: string,
    childId: string,
    before?: number,
    limit?: number,
  ): Promise<History>;
  chooseReference(projectId: string): Promise<string | null>;
  pluginsExternalPreview(
    projectId: string | undefined,
    version: string,
    kind: ExternalSourceKind,
    url?: string,
    reference?: string,
    subdirectory?: string,
    trackedReference?: string,
  ): Promise<ExternalInstallPreview | null>;
  pluginsCatalogList(): Promise<PluginCatalogSnapshot>;
  pluginsCatalogAdd(
    version: string,
    kind: PluginCatalogKind,
    url?: string,
  ): Promise<PluginCatalogSnapshot | null>;
  pluginsCatalogRefresh(
    version: string,
    id: string,
  ): Promise<PluginCatalogSnapshot>;
  pluginsCatalogRemove(
    version: string,
    id: string,
  ): Promise<PluginCatalogSnapshot>;
  pluginsCatalogSelect(
    version: string,
    id: string,
    entry: string,
  ): Promise<ExternalInstallPreview>;
  pluginsExternalUpdateStatus(version: string): Promise<ExternalUpdateStatus[]>;
  pluginsExternalChoose(
    projectId: string | undefined,
    ticket: string,
    entryId: string,
  ): Promise<ExternalInstallPreview>;
  pluginsExternalInstall(
    projectId: string | undefined,
    ticket: string,
  ): Promise<PluginSettings | null>;
  pluginsExternalAuth(
    projectId: string | undefined,
    version: string,
    pluginId: string,
    serverId: string,
    action: "oauth_disconnect" | "bearer_save" | "clear",
  ): Promise<PluginSettings>;
  pluginsExternalKeyMount(
    projectId: string | undefined,
    version: string,
    pluginId: string,
    serverId: string,
    fieldId: string,
    bounds: { x: number; y: number; width: number; height: number },
  ): Promise<{ ready: boolean; hasValue: boolean }>;
  pluginsExternalOAuthStart(
    projectId: string | undefined,
    version: string,
    pluginId: string,
    serverId: string,
    attempt: string,
  ): Promise<PluginSettings>;
  pluginsExternalOAuthCancel(attempt: string): Promise<void>;
  pluginsExternalProbe(
    projectId: string | undefined,
    version: string,
    pluginId: string,
    serverId: string,
  ): Promise<ExternalProbe>;
  pluginsExternalSetTools(
    projectId: string | undefined,
    version: string,
    pluginId: string,
    serverId: string,
    policy: string[] | { deniedTools: string[] },
  ): Promise<PluginSettings>;
  pluginsPortableExport(
    projectId: string | undefined,
    version: string,
  ): Promise<boolean>;
  pluginsPortablePreview(
    projectId: string | undefined,
    version: string,
  ): Promise<PluginImportPreview | null>;
  pluginsPortableImport(
    projectId: string | undefined,
    ticket: string,
  ): Promise<PluginSettings | null>;
  pluginsSettings(projectId?: string): Promise<PluginSettings>;
  pluginsWrite(
    projectId: string | undefined,
    version: string,
    pluginId: string,
    action: PluginAction,
    options?: Record<string, PluginOptionValue>,
  ): Promise<PluginSettings>;
  pluginsOAuthStart(
    projectId: string | undefined,
    version: string,
    pluginId: string,
    attemptId: string,
    google?: GoogleClientInput,
  ): Promise<PluginSettings>;
  pluginsOAuthCancel(attemptId: string): Promise<void>;
  onGithubLoginProgress(
    listener: (progress: GithubLoginProgress) => void,
  ): () => void;
  pluginsGhStatus(
    projectId: string | undefined,
    version: string,
    pluginId: string,
  ): Promise<{ status: PluginGhStatus }>;
  pluginsCheck(
    projectId: string | undefined,
    version: string,
    pluginId: string,
  ): Promise<PluginSettings>;
  pluginProtectedKeyMount(
    projectId: string | undefined,
    version: string,
    pluginId: string,
    fieldId: string,
    bounds: KeyFieldBounds,
  ): Promise<KeyFieldState>;
  mcpSettings(projectId?: string): Promise<McpSettings>;
  mcpRuntimeStatus(sessionId: string): Promise<McpRuntimeStatus>;
  mcpWrite(
    projectId: string | undefined,
    version: string,
    edit: McpEdit,
  ): Promise<McpSettings>;
  mcpCheck(
    projectId: string | undefined,
    version: string,
    id: string,
  ): Promise<McpProbeReport>;
  mcpLogin(
    projectId: string | undefined,
    version: string,
    id: string,
  ): Promise<McpSettings>;
  mcpLogout(
    projectId: string | undefined,
    version: string,
    id: string,
  ): Promise<McpSettings>;
  mcpCancelLogin(
    projectId: string | undefined,
    version: string,
    id: string,
  ): Promise<void>;
  modelSettings(projectId?: string): Promise<ModelSetup>;
  chatgptLogin(
    projectId: string | undefined,
    version: string,
    serviceId: string | undefined,
    attemptId: string,
  ): Promise<ModelSetup & { accountNotice?: string }>;
  cancelChatgptLogin(attemptId: string): Promise<void>;
  saveModelService(
    projectId: string | undefined,
    version: string,
    draft: ModelServiceDraft,
  ): Promise<ModelSetup & { savedServiceId: string }>;
  modelServiceAction(
    projectId: string | undefined,
    version: string,
    action: {
      serviceId: string;
      action:
        | "refresh"
        | "disconnect"
        | "visibility"
        | "delete"
        | "forget_disconnected_sdk";
      visible?: boolean;
    },
  ): Promise<ModelSetup>;
  modelProfileAction(
    projectId: string | undefined,
    version: string,
    action:
      | { profileId: string; action: "visibility"; visible: boolean }
      | { profileId: string; action: "automaticBudget" },
  ): Promise<ModelSetup>;
  probeModelSetup(
    projectId: string | undefined,
    version: string,
    draft: ModelSetupDraft,
  ): Promise<{ status: "passed" }>;
  protectedKeyMount(
    projectId: string | undefined,
    version: string,
    target: ModelKeyTarget,
    fieldId: string,
    bounds: KeyFieldBounds,
  ): Promise<KeyFieldState>;
  protectedKeyPosition(
    fieldId: string,
    bounds: KeyFieldBounds | null,
    sequence: number,
  ): Promise<void>;
  protectedKeyClear(fieldId: string): Promise<void>;
  protectedKeyUnmount(fieldId: string): Promise<void>;
  protectedKeyStatus(fieldId: string): Promise<KeyFieldState>;
  protectedKeyFocus(fieldId: string): Promise<void>;
  protectedKeyTheme(
    fieldId: string,
    theme: "light" | "dark" | "system",
  ): Promise<void>;
  onProtectedKeyTab(
    listener: (event: { fieldId: string; backward: boolean }) => void,
  ): () => void;
  saveModelSetup(
    projectId: string | undefined,
    version: string,
    draft: ModelSetupDraft,
  ): Promise<SavedModelSetup>;
  probeModel(
    projectId: string | undefined,
    profileId: string,
    version: string,
  ): Promise<ModelProbe>;
  restoreModelConfig(
    projectId: string | undefined,
    version: string,
  ): Promise<ModelSetup>;
  settings(projectId: string): Promise<Settings>;
  setProfile(
    projectId: string | undefined,
    profile: string,
    version: string,
  ): Promise<Settings>;
  setPermission(
    projectId: string,
    mode: "ask" | "auto" | "full_access",
    version: string,
  ): Promise<Settings>;
  setReasoning(
    projectId: string | undefined,
    profile: string,
    effort: string,
    version: string,
  ): Promise<Settings>;
  messageActions(connection: string): Promise<MessageAction[]>;
  editInputDraft(
    projectId: string,
    threadId: string,
    anchor: EditInputAnchor,
  ): Promise<EditInputDraft>;
  editInputReceipt(
    projectId: string,
    threadId: string,
    operationId: string,
    inputId: string,
  ): Promise<EditInputReceipt>;
  editInputCommit(
    projectId: string,
    threadId: string,
    sessionId: string,
    draftId: string,
    request: EditInputCommit,
    browserScope: string,
  ): Promise<{ receipt?: EditInputReceipt }>;
  rewind(
    projectId: string,
    threadId: string,
    request: RewindRequest,
  ): Promise<RewindResult>;
  forkChoices(projectId: string, threadId: string): Promise<ForkChoices>;
  forkThread(
    projectId: string,
    threadId: string,
    operationId: string,
    cutoff?: number,
  ): Promise<ForkResult>;
  renameThread(
    projectId: string,
    id: string,
    title: string,
  ): Promise<{ id: string; title: string }>;
  fileCandidates(
    id: string,
    query: string,
    includeIgnored?: boolean,
  ): Promise<{
    status:
      | "empty"
      | "searching"
      | "ready"
      | "limited"
      | "deferred"
      | "failed"
      | "restricted";
    items: { path: string; isDirectory: boolean }[];
  }>;
  projectFileCandidates(
    projectId: string,
    query: string,
    includeIgnored?: boolean,
  ): ReturnType<DesktopAPI["fileCandidates"]>;
  openSession(
    projectId: string,
    threadId?: string,
    profile?: string,
    permission?: DraftPermission,
    workbenchView?: string,
  ): Promise<Session>;
  threadPermission(
    projectId: string,
    threadId: string,
  ): Promise<{ mode: PermissionMode }>;
  sessionPermission(id: string): Promise<PermissionState>;
  chooseDraftPermission(mode: PermissionMode): Promise<DraftPermission>;
  setSessionPermission(
    id: string,
    mode: PermissionMode,
    version: number,
  ): Promise<{ state: PermissionState; choice: DraftPermission }>;
  selectModel(
    id: string,
    profile: string,
    revision: string,
    reasoning?: WorkingReasoning,
  ): Promise<WorkingModelResult>;
  send(
    id: string,
    text: string,
    skills?: DesktopSkillReference[],
    draftPermission?: DraftPermission,
    inputId?: string,
    browserScope?: string,
    imageKeys?: string[],
  ): Promise<void>;
  steer(
    id: string,
    turn: number,
    text: string,
    skills?: DesktopSkillReference[],
    inputId?: string,
    imageKeys?: string[],
  ): Promise<void>;
  resumeCommandCompletion(
    id: string,
    session: string,
  ): Promise<{ accepted: boolean }>;
  resumeCollaborationResult(
    id: string,
    session: string,
    resultId: string,
  ): Promise<{ accepted: boolean }>;
  approvePeerWorkspace(
    connection: string,
    requestId: string,
    approve: boolean,
  ): Promise<Project | undefined>;
  peerInbox(
    projectId: string,
    threadId: string,
  ): Promise<{ items: Entry[]; hasMore?: boolean }>;
  peerThreadTarget(
    thread: string,
    workspace: string,
  ): Promise<{ project: Project; threadId: string; session?: Session }>;
  claimPeerThread(
    id: string,
    dispatchId: string,
  ): Promise<{ accepted: boolean; status: string }>;
  compact(id: string): Promise<void>;
  interrupt(id: string, turn: number): Promise<void>;
  approve(id: string, requestId: number, decision: Decision): Promise<void>;
  release(id: string): Promise<void>;
  onBeforeClose(fn: () => ShellUI | null): () => void;
  onFrame(fn: (notice: Notice) => void): () => void;
  reviewFiles(projectId: string): Promise<Review>;
  reviewPatch(projectId: string, path: string): Promise<Patch>;
  openReviewFile(projectId: string, path: string): Promise<void>;
  desktopDisplayOpenLocalPage(
    connection: string,
    request: number,
    showing: boolean,
  ): Promise<{
    id: string;
    state: LocalPagePreviewState;
    reused: boolean;
    snapshotPreserved?: boolean;
  } | null>;
  desktopDisplayOpenWeb(
    connection: string,
    request: number,
  ): Promise<{
    id: string;
    state: BrowserPreviewState;
    reused: boolean;
  } | null>;
  onDesktopDisplay(fn: (notice: DesktopDisplayNotice) => void): () => void;
  workbenchWindowPresentation(): Promise<WorkbenchWindowPresentation>;
  onWorkbenchRestored(fn: () => void): () => void;
  claimDesktopDisplay(connection: string, id: number): Promise<boolean>;
  acknowledgeDesktopDisplay(
    connection: string,
    id: number,
    outcome: DesktopDisplayOutcome,
  ): Promise<boolean>;
  workspaceFilesList(
    projectId: string,
    path: string,
  ): Promise<WorkspaceFileList>;
  workspaceFilesSearch(
    projectId: string,
    query: string,
  ): Promise<WorkspaceFileList>;
  workspaceFilesPreview(
    projectId: string,
    path: string,
  ): Promise<WorkspaceFilePreview>;
  workspaceFilesReveal(projectId: string, path: string): Promise<void>;
  readUI(): Promise<ShellUI>;
  saveUI(state: ShellUI): Promise<void>;
  setBackgroundNotifications(enabled: boolean): Promise<void>;
  onNotificationOpen(
    listener: (target: NotificationTarget) => void,
  ): () => void;
}
declare global {
  interface Window {
    clew: DesktopAPI;
  }
}

export type MemoryRequest =
  | { op: "list" }
  | { op: "read"; name: string; offset?: number }
  | { op: "write"; name: string; content: string; version?: string }
  | { op: "update"; name: string; old: string; new: string; version: string }
  | { op: "delete"; name: string; version: string }
  | { op: "search"; query: string; offset?: number }
  | { op: "set_enabled"; enabled: boolean }
  | { op: "preview_promote"; name: string }
  | { op: "confirm_promote"; name: string; version: string };
export type MemoryView = {
  directory: string;
  enabled: boolean;
  files: { name: string; bytes: number; version: string }[];
  notices: string[];
  indexNeedsCleanup: boolean;
};
export type MemoryResult = Partial<MemoryView> & {
  name?: string;
  content?: string;
  version?: string;
  target?: string;
  saved?: boolean;
  exists?: boolean;
  indexWarning?: string | null;
  nextOffset?: number | null;
  matches?: { name: string; line: number; text: string }[];
};
export type HookSource = {
  layer: string;
  path: string;
  hash: string;
  content: string;
  exists: boolean;
  trusted: boolean;
  enabled: boolean;
  problem?: string | null;
};
export type HookAction =
  | { action: "trust"; layer: string; hash: string }
  | { action: "revoke"; layer: string }
  | { action: "enable"; layer: string; enabled: boolean };

export type VerifyConfig = {
  enabled: boolean;
  commands: { command: string; timeout: number }[];
  maxRetries: number;
  review: boolean;
  reviewMaxRetries: number;
};
export type VerifySource = {
  layer: string;
  path: string;
  content: string;
  hash: string;
  exists: boolean;
  trusted: boolean;
  problem?: string | null;
};
export type VerifyView = {
  sources: VerifySource[];
  config: VerifyConfig;
  suggestions: VerifyConfig["commands"];
  evidence: unknown[];
};
export type VerifyAction =
  | { action: "trust"; layer: string; hash: string }
  | { action: "revoke"; layer: string }
  | { action: "save"; layer: string; content: string; hash: string }
  | { action: "session"; enabled?: boolean; review?: boolean };
