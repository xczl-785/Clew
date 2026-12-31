import { userImageExtensions } from "../user-image-sources.ts";
import { editOperationId } from "../edit-input-facts.ts";
import {
  editAccepted,
  editAnchor,
  editDraft,
  editId,
  editReceipt,
  editRequest,
  messageActions,
} from "./edit-sent-input.ts";
import {
  forkOperation,
  forkCutoff,
  forkChoicesResult,
  forkResult,
} from "./conversation-fork.ts";
import {
  LocalPagePreviews,
  registerLocalPageScheme,
} from "./local-page-preview.ts";
import { agentOpenAddress } from "./browser-preview-url.ts";
import type { DesktopAPI, MemoryResult, HookSource } from "../shared";
import { applySkillPolicy } from "./skill-policy";
import {
  app,
  BrowserWindow,
  dialog,
  ipcMain,
  Menu,
  nativeTheme,
  Notification,
  session,
  shell,
  systemPreferences,
} from "electron";
import { randomUUID } from "node:crypto";
import path from "node:path";
import { lstat, open, realpath, stat, writeFile } from "node:fs/promises";
import { constants as fsFlags } from "node:fs";
import { pathToFileURL } from "node:url";
import { askProtectedSecret } from "./credential-prompt.ts";
import type { LanguageState } from "../desktop-language.ts";
import { askConfirmation, type ConfirmationCopy } from "./confirmation.ts";
import { ProtectedKeyInput } from "./credential-input.ts";
import {
  createChatgptLoginHandlers,
  startChatgptLogin,
} from "./chatgpt-login.ts";
import { createModelSetupHandlers } from "./model-settings.ts";
import {
  createMcpSettingsHandlers,
  visibleMcpRuntimeStatus,
} from "./mcp-settings.ts";
import {
  createPluginSettingsHandlers,
  visiblePluginSnapshot,
} from "./plugin-settings.ts";
import {
  createExternalPluginHandlers,
  MAX_PORTABLE_BYTES,
} from "./external-plugin-settings.ts";
import { checkedWebLink } from "./web-link.ts";
import { sameProject } from "./identity.ts";
import { Peer, query, startMcpLogin, startMcpProbe } from "./transport.ts";
import { DesktopStore } from "./store.ts";
import {
  PeerThreadBridge,
  registeredPeerTarget,
  type PeerBinding,
} from "./peer-thread-bridge.ts";
import { BackgroundNotifications } from "./background-notifications.ts";
import { sessionArgs, sessionProfile } from "./session-profile.ts";
import { readCatalogRevision } from "./catalog-revision.ts";
import { readArchiveCatalog } from "./archive-catalog.ts";
import { ProjectSessionGate } from "./project-session-gate.ts";
import { BrowserPreviews } from "./browser-preview";
import { DesktopDisplayOwner } from "./desktop-display";
import { LocalTerminals } from "./local-terminal.ts";
import {
  MAX_SOURCE_BYTES,
  UserImageDrafts,
  HistoryThumbnails,
  smallHistoryThumbnail,
  imagePreview,
  imageRefId,
  readPickedImage,
} from "./user-images.ts";
import {
  archiveFailureAfterResume,
  observeArchiveState,
} from "./thread-archive-failure.ts";
import { isReviewWorktree } from "./workspace-review.ts";
import { canPreviewWorkspaceFile } from "./workspace-files.ts";
import { createWorkspaceFileRoutes } from "./workspace-file-routes.ts";
import type {
  Decision,
  Page,
  DesktopSkillReference,
  DraftPermission,
  DraftImage,
  ImageDraftScope,
  PermissionMode,
  PermissionState,
  PublicFrame,
  Session,
  ShellUI,
} from "../shared.ts";

const html = path.join(__dirname, "renderer", "index.html");
const developmentIcon = app.isPackaged
  ? undefined
  : path.join(app.getAppPath(), "assets", "icon.png");
let viewURL = pathToFileURL(html).href;
const exe = process.platform === "win32" ? "clew.exe" : "clew";
const bin = app.isPackaged
  ? path.join(process.resourcesPath, "bin", exe)
  : path.join(__dirname, "..", "resources", "bin", exe);
const store = new DesktopStore(app.getPath("userData"));
const sessions = new Map<string, Peer>();
const sessionProjects = new WeakMap<Peer, string>();
const sessionThreads = new WeakMap<Peer, string>();
const peerThreadBindings = new Map<string, PeerBinding>();
const coldPeerSessions = new Set<string>();
const adoptPeerSession = new Map<string, (view: unknown) => Promise<Session>>();
const peerThreadStates = new Map<string, "idle" | "running">();
const peerThreadCommittedBytes = new Map<string, number>();
type PeerWorkspacePending = {
  peer: Peer;
  connection: string;
  requestId: string;
  repo: string;
  source: string;
  document: number;
  cancelling?: Promise<void>;
};
const peerWorkspaceApprovals = new Map<string, PeerWorkspacePending>();
function cancelPeerWorkspaceApproval(
  key: string,
  pending: PeerWorkspacePending,
) {
  if (peerWorkspaceApprovals.get(key) !== pending) return Promise.resolve();
  return (pending.cancelling ??= (async () => {
    try {
      if (sessions.get(pending.connection) !== pending.peer) return;
      const receipt = await pending.peer.ask({
        method: "peer_workspace_approval_decision",
        request_id: pending.requestId,
        approve: false,
      });
      if (
        !receipt ||
        typeof receipt !== "object" ||
        !("accepted" in receipt) ||
        receipt.accepted !== true
      )
        throw Error("workspace_approval_cancel_unconfirmed");
    } catch (error) {
      const code = error instanceof Error ? error.message : "";
      // Stale or disabled means there is no live request left to abandon.
      if (
        code !== "peer_workspace_approval_stale" &&
        code !== "peer_control_request_stale" &&
        code !== "peer_threads_disabled" &&
        sessions.get(pending.connection) === pending.peer &&
        peerWorkspaceApprovals.get(key) === pending
      ) {
        await release(pending.connection).catch(() => {});
        if (
          pending.document === workbenchDocument &&
          !sessions.has(pending.connection)
        )
          sendFrame(pending.connection, {
            kind: "disconnected",
            reason: "workspace_approval_cancel_unconfirmed",
          });
      }
    } finally {
      if (peerWorkspaceApprovals.get(key) === pending)
        peerWorkspaceApprovals.delete(key);
    }
  })());
}
const peerThreadLaunchId = randomUUID();
let peerThreadRevision = 1;
const peerThreadRoots = () =>
  store.registeredProjects().map((p) => ({ project_id: p.id, repo: p.path }));
const peerThreadBridge = new PeerThreadBridge({
  enabled: () => !closing,
  target: (repo) => registeredPeerTarget(peerThreadRoots(), repo),
  find: (thread) =>
    [...peerThreadBindings.values()].find((b) => b.threadId === thread),
  open: async (target, thread) => {
    store.registered(target.project_id);
    store.discover(target.repo);
    const shown = store
      .projects()
      .find((p) => sameProject(p.path, target.repo));
    if (!shown) throw Error("target_unavailable");
    const opened = await openBoundSession(
      shown,
      thread,
      undefined,
      undefined,
      undefined,
      true,
      target.project_id,
    );
    const binding = peerThreadBindings.get(opened.id);
    if (!binding) throw Error("target_unavailable");
    return binding;
  },
  valid: (binding) =>
    peerThreadBindings.get(binding.id) === binding && sessions.has(binding.id),
});
// Only handshaken Desktop writers take part in root publication. Serialize
// initial binds and updates so an older root snapshot cannot overtake a newer
// one or reach a connection before its metadata-only handshake.
const peerRootWriters = new Set<Peer>();
let peerRootPublication: Promise<void> = Promise.resolve();
function syncPeerThreadRoots(only?: Peer) {
  const update = peerRootPublication
    .catch(() => {})
    .then(async () => {
      if (closing) throw Error("authority_revoked");
      const revision = ++peerThreadRevision,
        roots = peerThreadRoots();
      let failed = false;
      for (const p of only ? [only] : [...peerRootWriters]) {
        if (!peerRootWriters.has(p)) continue;
        try {
          await p.ask({
            method: "enable_peer_threads",
            revision,
            roots,
            launch_id: peerThreadLaunchId,
          });
        } catch {
          failed = true;
          // A lost acknowledgement could leave an old grant active. Revoke
          // it on this writer only, or dispose that writer if not confirmed.
          try {
            await p.ask({
              method: "disable_peer_threads",
              revision: ++peerThreadRevision,
            });
          } catch {
            await p.dispose();
          }
        }
      }
      if (failed) throw Error("peer_authority_update_failed");
    });
  peerRootPublication = update;
  return update;
}
const desktopDisplayBinds = new WeakMap<Peer, Promise<void>>();
const browserControlPeers = new WeakSet<Peer>();
const conversationForkPeers = new WeakSet<Peer>();
const editSentInputPeers = new WeakSet<Peer>();
const editDisplayStarts = new WeakMap<
  Peer,
  { operationId: string; inputId: string; begin: () => void }
>();
const forkJobs = new Map<string, ReturnType<DesktopAPI["forkThread"]>>();
const unstartedSessions = new WeakSet<Peer>();
const startingSessions = new WeakSet<Peer>();
let projectFileQuery:
  { projectId: string; controller: AbortController } | undefined;

function cancelProjectFileQuery(projectId?: string) {
  if (
    projectFileQuery &&
    (!projectId || projectFileQuery.projectId === projectId)
  ) {
    projectFileQuery.controller.abort();
    projectFileQuery = undefined;
  }
}
const projectSessions = new ProjectSessionGate();
const localTerminals = new LocalTerminals();
const userImageDrafts = new UserImageDrafts();
const historyThumbnails = new HistoryThumbnails();
let browserControlLocale = "zh-CN";
const browserPreviews = new BrowserPreviews(
  () => browserControlLocale,
  () => {
    const theme = store.ui().theme;
    return theme === "dark" ||
      (theme !== "light" && nativeTheme.shouldUseDarkColors)
      ? "dark"
      : "light";
  },
);
registerLocalPageScheme();
const localPages = new LocalPagePreviews((ref, state) => {
  if (ref.document === workbenchDocument && readyWorkbenchWindow(ref.owner))
    ref.owner.webContents.send("cba:local-page", { id: ref.id, state });
});
let activeLocalSurface:
  | {
      owner: BrowserWindow;
      document: number;
      project: string;
      scope: string;
      id: string;
    }
  | undefined;

function hideLocalSurface() {
  const current = activeLocalSurface;
  activeLocalSurface = undefined;
  if (current)
    localPages.hide(
      current.owner,
      current.document,
      current.project,
      current.scope,
      current.id,
    );
}
let win: BrowserWindow | null = null,
  closing = false,
  canExit = false;
let flushRequest: { token: string; done: () => void } | null = null;
let protectedKeyInput: ProtectedKeyInput | undefined;
let notificationPreference = 0;
let workbenchDocument = 0;
let fullAccessGrant: { document: number; token: string } | undefined;
let accountHandlers: ReturnType<typeof createChatgptLoginHandlers> | undefined;
let mcpHandlers: ReturnType<typeof createMcpSettingsHandlers> | undefined;

function readyWorkbenchWindow(owner: BrowserWindow) {
  return (
    !closing &&
    win === owner &&
    !owner.isDestroyed() &&
    !owner.webContents.isDestroyed() &&
    !owner.webContents.isCrashed() &&
    !owner.webContents.isLoadingMainFrame() &&
    owner.webContents.getURL() === viewURL
  );
}

const notifications = new BackgroundNotifications<Peer, BrowserWindow>({
  background: (owner) => {
    if (!readyWorkbenchWindow(owner)) return false;
    const focused = BrowserWindow.getFocusedWindow();
    // A protected input or any other app-owned focused window is foreground.
    if (focused && focused.isVisible() && !focused.isMinimized()) return false;
    return !owner.isVisible() || owner.isMinimized() || !owner.isFocused();
  },
  create: (copy, events) => {
    if (!Notification.isSupported()) return;
    const notice = new Notification(copy);
    notice.once("click", events.click);
    notice.once("close", events.close);
    notice.once("failed", events.failed);
    return notice;
  },
  open: async (owner, route, valid) => {
    if (!valid() || !readyWorkbenchWindow(owner)) return;
    const p = project(route.projectId);
    if ((await ownsThread(p.path, route.threadId)).exists !== true) return;
    if (
      !valid() ||
      !readyWorkbenchWindow(owner) ||
      project(route.projectId).path !== p.path
    )
      return;
    if (owner.isMinimized()) owner.restore();
    owner.show();
    owner.focus();
    owner.webContents.send("cba:notification-open", route);
  },
});
// The page must never obtain a raw filesystem, shell, ipcRenderer or child-process handle.
function text(x: unknown, max = 1024) {
  if (typeof x !== "string" || !x.trim() || x.length > max || x.includes("\0"))
    throw Error("invalid_text");
  return x;
}
function integer(x: unknown, low = 0, high = Number.MAX_SAFE_INTEGER) {
  if (typeof x !== "number" || !Number.isSafeInteger(x) || x < low || x > high)
    throw Error("invalid_number");
  return x;
}
function opt(x: unknown, low = 0, high = Number.MAX_SAFE_INTEGER) {
  return x === undefined ? undefined : integer(x, low, high);
}
function optBool(x: unknown) {
  if (x !== undefined && typeof x !== "boolean") throw Error("invalid_boolean");
  return x;
}
function peer(id: unknown) {
  const p = sessions.get(text(id, 128));
  if (!p) throw Error("session_not_active");
  return p;
}
function project(id: unknown) {
  return store.get(text(id, 64));
}
const desktopDisplays = new Map<string, DesktopDisplayOwner>();
let archiveSearch: AbortController | undefined;
async function withWorkspaceFiles<T>(
  id: unknown,
  run: (root: string) => Promise<T>,
) {
  const p = project(id),
    document = workbenchDocument;
  const result = await run(p.path);
  if (
    closing ||
    document !== workbenchDocument ||
    project(p.id).path !== p.path
  )
    throw Error("workspace_files_unavailable");
  return result;
}
function threadId(id: unknown) {
  const s = text(id, 256);
  if (!/^[\w.:-]+$/.test(s) || s.startsWith("-"))
    throw Error("invalid_thread_id");
  return s;
}
async function release(id: string) {
  desktopDisplays.get(id)?.stop();
  browserPreviews.control.cancelConnection(id);
  const p = peer(id);
  notifications.unbind(p);
  try {
    await p.close();
  } catch (e) {
    await p.dispose();
    throw e;
  } finally {
    if (sessions.get(id) === p) sessions.delete(id);
  }
}
function sendFrame(id: string, frame: PublicFrame) {
  if (win && !win.isDestroyed() && !win.webContents.isDestroyed())
    win.webContents.send("cba:frame", { id, frame });
}
function ownsThread(repo: string, id: string) {
  return query(bin, { op: "owns", repo, id }) as Promise<{ exists: boolean }>;
}
function permissionMode(value: unknown): PermissionMode {
  if (value === "ask" || value === "auto" || value === "full_access")
    return value;
  throw Error("invalid_permission");
}
function permissionState(value: unknown): PermissionState {
  const state = value as PermissionState | null;
  if (
    !state ||
    !Number.isSafeInteger(state.version) ||
    state.version < 0 ||
    typeof state.autoAvailable !== "boolean"
  )
    throw Error("invalid_permission_state");
  return {
    mode: permissionMode(state.mode),
    version: state.version,
    autoAvailable: state.autoAvailable,
  };
}
function validatedDraftPermission(permission: DraftPermission): PermissionMode {
  const mode = permissionMode(permission?.mode);
  if (
    mode === "full_access" &&
    (!fullAccessGrant ||
      fullAccessGrant.document !== workbenchDocument ||
      permission.confirmation !== fullAccessGrant.token)
  )
    throw Error("confirmation_cancelled");
  return mode;
}
function browserOwnerScope(
  registered: { id: string; path: string },
  raw: unknown,
) {
  const scope: unknown = JSON.parse(text(raw, 16_384));
  if (
    !Array.isArray(scope) ||
    scope.length !== 3 ||
    scope[0] !== registered.id ||
    scope[1] !== registered.path ||
    typeof scope[2] !== "string" ||
    !scope[2] ||
    scope[2].length > 1024
  )
    throw Error("invalid_browser_workspace");
  return JSON.stringify(scope);
}

async function openSession(
  projectKey: unknown,
  thread?: unknown,
  requestedProfile?: unknown,
  permission?: DraftPermission,
  workbenchView?: unknown,
  ...extra: unknown[]
): Promise<Session> {
  if (extra.length) throw Error("invalid_session_request");
  return openBoundSession(
    project(projectKey),
    thread,
    requestedProfile,
    permission,
    workbenchView,
  );
}

async function openBoundSession(
  p: { id: string; path: string; name: string },
  thread?: unknown,
  requestedProfile?: unknown,
  permission?: DraftPermission,
  workbenchView?: unknown,
  background = false,
  registeredProjectId = p.id,
): Promise<Session> {
  if (background && closing) throw Error("authority_revoked");
  const owner = background ? undefined : win;
  const document = workbenchDocument;
  const tid = thread === undefined ? undefined : threadId(thread);
  // An open view's position is pinned to this writer at construction.
  // Identity still comes from the actual peer and accepted Rust Start, not
  // this renderer key or a tab selected after opening.
  if (workbenchView !== undefined) text(workbenchView, 1024);
  if (tid && permission !== undefined) throw Error("invalid_session_request");
  const mode =
    permission === undefined ? undefined : validatedDraftPermission(permission);
  const releaseGroup = projectSessions.beginSession(registeredProjectId);
  let releaseShown = () => {};
  try {
    if (p.id !== registeredProjectId)
      releaseShown = projectSessions.beginSession(p.id);
  } catch (error) {
    releaseGroup();
    throw error;
  }
  const finishSession = () => {
    releaseShown();
    releaseGroup();
  };
  if (!background && tid) {
    const existing = [...peerThreadBindings.values()].find(
      (b) =>
        b.threadId === tid &&
        sameProject(b.repo, p.path) &&
        coldPeerSessions.has(b.id),
    );
    if (existing) {
      finishSession();
      if (requestedProfile !== undefined)
        throw Error("peer_thread_running_model_is_fixed");
      const adopt = adoptPeerSession.get(existing.id);
      if (!adopt) throw Error("session_unavailable");
      return adopt(workbenchView);
    }
  }

  let childOwnsReservation = false;
  const owns = (id: string) => ownsThread(p.path, id);
  try {
    // Reserve synchronously before this probe, so remove cannot win while an
    // in-flight open is between the catalog and actual child creation.
    if (tid && (await owns(tid)).exists !== true) throw Error("missing_thread");
    // A reclaimed managed checkout remains a readable historical project.
    // Recreate its cwd only for this explicit session open, before child spawn.
    if (!(await stat(p.path).catch(() => undefined))?.isDirectory()) {
      const restored = (await query(bin, {
        op: "worktree",
        repo: p.path,
        action: "ensure",
      })) as { error?: string };
      if (restored.error) throw Error(restored.error);
    }
    const profile =
      requestedProfile === undefined
        ? undefined
        : await sessionProfile(requestedProfile, () =>
            query(bin, { op: "settings", repo: p.path }),
          );
    if (closing || sessions.size >= 16) throw Error("session_limit");
    if (
      mode === "full_access" &&
      (!owner || document !== workbenchDocument || !readyWorkbenchWindow(owner))
    )
      throw Error("confirmation_cancelled");
    const id = randomUUID(),
      args = sessionArgs(p.path, tid, profile, mode);
    let bindDisplayWhenIdle: (() => void) | undefined;
    let displayTerminalRevision = 0;
    const flushDeferredDisplay = () => {
      const bind = bindDisplayWhenIdle;
      bindDisplayWhenIdle = undefined;
      bind?.();
    };
    const child = new Peer(bin, args, p.path, (f) => {
      if (f.kind === "event" && f.event.thread) {
        unstartedSessions.delete(child);
        if (f.event.type === "turn_started") {
          sessionThreads.set(child, f.event.thread);
          peerThreadStates.set(id, "running");
          if (!peerThreadBindings.has(id))
            peerThreadBindings.set(id, {
              id,
              projectId: p.id,
              registeredProjectId,
              threadId: f.event.thread,
              repo: p.path,
              ask: (command) => child.ask(command),
            });
          userImageDrafts.bindThread(id, f.event.thread);
        }
      }
      if (
        f.kind === "event" &&
        (f.event.type === "edit_committed" || f.event.type === "edit_failed")
      ) {
        const pending = editDisplayStarts.get(child);
        if (
          pending &&
          pending.operationId === f.event.operationId &&
          pending.inputId === f.event.inputId
        ) {
          editDisplayStarts.delete(child);
          if (f.event.type === "edit_committed") {
            try {
              pending.begin();
            } catch {
              // A changed view can withhold display authority without undoing the edit.
            }
          }
        }
      }
      if (f.kind === "disconnected") {
        peerThreadStates.delete(id);
        peerThreadCommittedBytes.delete(id);
      }
      if (f.kind === "event" && f.event.type === "turn_result") {
        peerThreadStates.set(id, "idle");
        displayTerminalRevision = f.seq;
        const bytes = f.event.committed_bytes;
        if (
          typeof bytes === "number" &&
          Number.isSafeInteger(bytes) &&
          bytes > 0
        )
          peerThreadCommittedBytes.set(id, bytes);
        flushDeferredDisplay();
      }
      if (f.kind === "event" && f.event.type === "peer_thread_status_query") {
        const target = f.event.target_thread_id;
        if (!closing)
          void child
            .ask({
              method: "peer_thread_status_reply",
              request_id: f.event.request_id,
              states: [...peerThreadBindings.values()].flatMap((b) => {
                const state = peerThreadStates.get(b.id),
                  live = sessions.get(b.id);
                if (!state || !live || startingSessions.has(live)) return [];
                // Use the writer's last synced boundary from its own hello /
                // turn facts. A read never sends an RPC to the target.
                const bytes =
                  b.threadId === target
                    ? peerThreadCommittedBytes.get(b.id)
                    : undefined;
                return [
                  {
                    thread_id: b.threadId,
                    state,
                    ...(bytes !== undefined ? { committed_bytes: bytes } : {}),
                  },
                ];
              }),
            })
            .catch(() => {});
        return;
      }
      if (f.kind === "event" && f.event.type === "peer_workspace_approval") {
        if (closing || f.event.source_thread_id !== sessionThreads.get(child))
          return;
        const key = id + ":" + f.event.request_id;
        const pending: PeerWorkspacePending = {
          peer: child,
          connection: id,
          requestId: String(f.event.request_id),
          repo: String(f.event.repo),
          source: String(f.event.source_thread_id),
          document: workbenchDocument,
        };
        peerWorkspaceApprovals.set(key, pending);
        if (!win || !readyWorkbenchWindow(win)) {
          void cancelPeerWorkspaceApproval(key, pending);
          return;
        }
      }
      if (
        f.kind === "event" &&
        f.event.type === "peer_workspace_approval_closed"
      )
        peerWorkspaceApprovals.delete(id + ":" + f.event.request_id);
      if (f.kind === "event" && f.event.type === "peer_thread_wake") {
        // Only a validated Rust event on this existing connection may request routing.
        if (!closing)
          void peerThreadBridge
            .wake(child, {
              dispatch_id: String(f.event.dispatch_id),
              target_thread_id: String(f.event.target_thread_id),
              target_repo: String(f.event.target_repo),
            })
            .catch(() => {}); // Durable result remains in Rust if this connection disappears.
        return;
      }
      if (f.kind === "event" && f.event.type === "peer_thread_dispatched") {
        // Rust emits this only after the target exists. Project the known
        // destination while preserving the event's original routing identity.
        // This is display discovery, never permission or registration.
        const repo = f.event.target_repo;
        if (typeof repo === "string") {
          store.discover(repo);
          const targetProject = store
            .projects()
            .find((p) => sameProject(p.path, repo));
          if (targetProject)
            f = { ...f, event: { ...f.event, target_project: targetProject } };
        }
      }
      if (f.kind === "event" && f.event.type === "peer_thread_offer") {
        const binding = peerThreadBindings.get(id);
        if (!binding || closing) return;
        const dispatch =
          typeof f.event.dispatch_id === "string" ? f.event.dispatch_id : null;
        peerThreadBridge.offer(binding, dispatch);
        // Renderer receives scope from main-owned binding, never from message text.
        f = {
          ...f,
          event: {
            ...f.event,
            project_id: binding.projectId,
            thread: binding.threadId,
          },
        };
      }
      if (f.kind === "event" && f.event.type === "desktop_display_request") {
        // Display snapshots are local private payloads. Never copy them into
        // ordinary event delivery, subscriptions or conversation projection.
        desktopDisplays.get(id)?.observe(f);
        return;
      }
      if (f.kind !== "event" || f.event.type !== "desktop_browser_request")
        sendFrame(id, f);
      desktopDisplays.get(id)?.observe(f);
      if (browserControlPeers.has(child))
        browserPreviews.control.observe(
          id,
          f,
          (request_id, outcome, capture_png) =>
            child.ask({
              method: "desktop_browser_reply",
              request_id,
              outcome,
              ...(capture_png ? { capture_png } : {}),
            }),
        );
      // The side effect is best-effort and never controls protocol handling.
      try {
        notifications.observe(child, f);
      } catch {}
    });
    sessions.set(id, child);
    sessionProjects.set(child, p.id);
    if (tid) sessionThreads.set(child, tid);
    if (!tid) unstartedSessions.add(child);
    void child.done.then(() => {
      notifications.unbind(child);
      browserPreviews.control.cancelConnection(id);
      desktopDisplays.get(id)?.stop();
      desktopDisplays.delete(id);
      if (sessions.get(id) === child) sessions.delete(id);
      peerRootWriters.delete(child);
      peerThreadBridge.release(id);
      peerThreadBindings.delete(id);
      peerThreadStates.delete(id);
      peerThreadCommittedBytes.delete(id);
      for (const [key, pending] of peerWorkspaceApprovals)
        if (pending.peer === child) peerWorkspaceApprovals.delete(key);
      coldPeerSessions.delete(id);
      adoptPeerSession.delete(id);
      finishSession();
    });
    childOwnsReservation = true;
    try {
      const h = await child.hello();
      if (background && closing) throw Error("authority_revoked");
      if (h.conversationFork) conversationForkPeers.add(child);
      if (h.editSentInput) editSentInputPeers.add(child);
      if (
        !sameProject(await realpath(p.path), h.repo) ||
        (tid ?? null) !== h.thread
      )
        throw Error("session_binding_mismatch");
      try {
        registeredProjectId = (
          await registeredPeerTarget(peerThreadRoots(), h.repo)
        ).project_id;
      } catch {}
      if (h.thread)
        peerThreadBindings.set(id, {
          id,
          projectId: p.id,
          registeredProjectId,
          threadId: h.thread,
          repo: h.repo,
          ask: (command) => child.ask(command),
        });
      peerThreadStates.set(id, "idle");
      if (h.committedBytes !== undefined)
        peerThreadCommittedBytes.set(id, h.committedBytes);
      if (background) coldPeerSessions.add(id);
      peerRootWriters.add(child);
      try {
        await syncPeerThreadRoots(child);
      } catch (error) {
        // A confirmed peer revocation does not stop ordinary human work.
        // A background writer cannot run without the trusted peer binding.
        if (background || closing || sessions.get(id) !== child) throw error;
      }
      // Notifications can route to an existing writer without giving it
      // workbench display control or changing the selected conversation.
      let notificationBound = false;
      const bindNotification = (owner: BrowserWindow) => {
        if (
          notificationBound ||
          !readyWorkbenchWindow(owner) ||
          document !== workbenchDocument
        )
          return;
        notificationBound = true;
        notifications.bind(
          child,
          p.id,
          owner,
          tid,
          () =>
            sessions.get(id) === child &&
            document === workbenchDocument &&
            readyWorkbenchWindow(owner) &&
            project(p.id).path === p.path,
        );
      };
      if (background && win) bindNotification(win);
      const bindWorkbench = async (rawView: unknown): Promise<Session> => {
        const owner = win;
        const workspaceScope =
          rawView === undefined
            ? undefined
            : JSON.stringify([p.id, p.path, text(rawView, 1024)]);
        if (
          !owner ||
          !readyWorkbenchWindow(owner) ||
          document !== workbenchDocument ||
          sessions.get(id) !== child
        )
          throw Error("workbench_unavailable");
        const result = {
          id,
          projectId: p.id,
          threadId: tid,
          restored: null,
          workingModel: h.workingModel,
        };
        if (!desktopDisplays.has(id)) {
          bindNotification(owner);
          if (
            h.desktopDisplay &&
            owner &&
            readyWorkbenchWindow(owner) &&
            document === workbenchDocument
          ) {
            const deferDisplay = () => {
              bindDisplayWhenIdle = () => {
                void bindWorkbench(rawView).catch(() => {});
              };
            };
            if (background && peerThreadStates.get(id) === "running") {
              // A viewer can adopt the current writer without transferring
              // manual display/browser authority to its in-flight peer turn.
              deferDisplay();
              return result;
            }
            const installing = desktopDisplayBinds.get(child);
            if (installing) {
              await installing;
              return result;
            }
            const valid = () =>
              !closing &&
              sessions.get(id) === child &&
              document === workbenchDocument &&
              readyWorkbenchWindow(owner) &&
              project(p.id).path === p.path;
            const display = new DesktopDisplayOwner({
              connection: id,
              projectId: p.id,
              workspaceScope,
              valid,
              windowVisible: () => owner.isVisible() && !owner.isMinimized(),
              enrich: (receipt, scope, input, turn) => ({
                ...receipt,
                tabs: receipt.tabs.map((tab) => {
                  if (tab.kind === "local_page") {
                    const local = localPages.workspaceState(
                      document,
                      p.id,
                      scope,
                      tab.tab_id,
                    );
                    return {
                      ...tab,
                      label: local?.title ?? tab.label,
                      content_state: local?.content ?? "failed",
                      operable: false,
                      problem: !local
                        ? "unavailable"
                        : (local.notice ??
                          (Object.values(local.omissions).some(Boolean)
                            ? "assets_omitted"
                            : undefined)),
                    };
                  }
                  if (tab.kind !== "browser") return tab;
                  const state = browserPreviews.workspaceState(
                    document,
                    p.id,
                    scope,
                    tab.tab_id,
                  );
                  return {
                    ...tab,
                    content_state:
                      !state || state.problem
                        ? "failed"
                        : state.loading
                          ? "loading"
                          : state.url
                            ? "ready"
                            : "unloaded",
                    problem:
                      state?.problem ?? (!state ? "unavailable" : undefined),
                    operable:
                      !!state &&
                      !state.loading &&
                      !state.problem &&
                      browserPreviews.control.canOperate(
                        id,
                        input,
                        turn,
                        tab.tab_id,
                      ),
                  };
                }),
              }),
              verify: async (target) => {
                if (target.kind === "file")
                  return canPreviewWorkspaceFile(p.path, target.path);
                if (target.kind === "changes") return isReviewWorktree(p.path);
                return true;
              },
              offer: (notice) =>
                owner.webContents.send("cba:desktop-display", notice),
              reply: (request_id, outcome) =>
                child.ask({
                  method: "desktop_display_reply",
                  request_id,
                  outcome,
                }),
            });
            // Order the eventual channel install ahead of any explicit user
            // send, but allow owned history/status to appear during the turn.
            const installRevision = displayTerminalRevision;
            const install = (async () => {
              try {
                await child.ask({
                  method: "enable_desktop_display",
                  manual_only: true,
                });
                if (!valid()) return;
                desktopDisplays.set(id, display);
                if (h.desktopBrowserControl) browserControlPeers.add(child);
              } catch (error) {
                if (!background) throw error;
                if (
                  error instanceof Error &&
                  error.message === "invalid_active_command"
                )
                  deferDisplay();
              }
            })();
            desktopDisplayBinds.set(child, install);
            try {
              await install;
            } finally {
              desktopDisplayBinds.delete(child);
              // Rust's rejection and terminal may be in one stdout chunk,
              // so its terminal notice can precede the rejection microtask.
              // Retry only on a new idle boundary, never in a polling loop.
              if (
                installRevision !== displayTerminalRevision &&
                peerThreadStates.get(id) === "idle"
              )
                flushDeferredDisplay();
            }
          }
        }
        return result;
      };
      adoptPeerSession.set(id, bindWorkbench);
      if (
        !background &&
        owner &&
        readyWorkbenchWindow(owner) &&
        document === workbenchDocument
      )
        await bindWorkbench(workbenchView);
      return {
        id,
        projectId: p.id,
        threadId: tid,
        restored: null,
        workingModel: h.workingModel,
      };
    } catch (e) {
      await child.dispose();
      // The Rust writer lock is authoritative. If an external client archived
      // the thread after owns but before writer acquisition, recover a typed
      // diagnostic from the catalog, not raw process stderr or a fresh ID.
      throw await archiveFailureAfterResume(
        e,
        tid ? () => owns(tid) : undefined,
      );
    }
  } finally {
    if (!childOwnsReservation) finishSession();
  }
}

function skillReferences(raw: unknown): DesktopSkillReference[] {
  if (raw === undefined) return [];
  if (!Array.isArray(raw) || raw.length > 64)
    throw Error("invalid_skill_selection");
  return raw.map((choice) => {
    if (
      !choice ||
      typeof choice.id !== "string" ||
      !/^[0-9a-f]{64}$/.test(choice.id) ||
      typeof choice.name !== "string" ||
      !/^[A-Za-z][A-Za-z0-9_-]{0,179}$/.test(choice.name)
    )
      throw Error("invalid_skill_selection");
    return { id: choice.id, name: choice.name };
  });
}
async function changeArchived(
  projectKey: unknown,
  id: unknown,
  archived: boolean,
) {
  const p = project(projectKey);
  await query(bin, {
    op: archived ? "archive" : "restore",
    repo: p.path,
    id: threadId(id),
  });
}
function modelSettingsRepo(projectKey: unknown) {
  // First-run Desktop settings need no opened project. The sidecar always
  // resolves its own fixed application data root, never one from renderer IPC.
  return projectKey === undefined ? undefined : project(projectKey).path;
}
function modelSettingsWindow() {
  if (!win || win.isDestroyed() || closing)
    throw Error("confirmation_cancelled");
  return win;
}
function imageScope(raw: unknown): ImageDraftScope {
  if (
    !raw ||
    typeof raw !== "object" ||
    !("projectId" in raw) ||
    Object.keys(raw).some(
      (key) => key !== "projectId" && key !== "threadId" && key !== "editId",
    )
  )
    throw Error("invalid_image_scope");
  const p = project(raw.projectId);
  const selected =
    "threadId" in raw && raw.threadId !== undefined
      ? threadId(raw.threadId)
      : undefined;
  const editId = "editId" in raw ? raw.editId : undefined;
  if (editId !== undefined && (!selected || !editOperationId(editId)))
    throw Error("invalid_image_scope");
  return { projectId: p.id, threadId: selected, editId };
}
function imageWorkbench(scope: ImageDraftScope) {
  const document = workbenchDocument;
  const owner = modelSettingsWindow();
  const repo = project(scope.projectId).path;
  const assertCurrent = () => {
    if (
      !readyWorkbenchWindow(owner) ||
      workbenchDocument !== document ||
      project(scope.projectId).path !== repo
    )
      throw Error("image_draft_unavailable");
  };
  return { document, owner, repo, assertCurrent };
}
async function historyImage(
  scope: ImageDraftScope,
  rawId: unknown,
  thumbnail = false,
) {
  const id = imageRefId(rawId);
  if (!scope.threadId) throw Error("invalid_image_scope");
  const workbench = imageWorkbench(scope);
  const read = async () => {
    workbench.assertCurrent();
    const result = await query(bin, {
      op: "imageAttachment",
      repo: workbench.repo,
      id: scope.threadId,
      refId: id,
      ...(thumbnail ? { thumbnail: true } : {}),
    });
    workbench.assertCurrent();
    if (thumbnail) return smallHistoryThumbnail(result, id);
    const image = imagePreview(result);
    if (image.ref.id !== id) throw Error("invalid_image_reply");
    return image;
  };
  const image = await (thumbnail ? historyThumbnails.read(read) : read());
  return { workbench, image };
}
async function mcpRegisteredRepo(id: string): Promise<string> {
  if (!/^[a-f0-9]{32}$/.test(id)) throw Error("mcp_project_required");
  const project = store.registered(id);
  try {
    const repo = await realpath(project.path);
    if (
      !(await stat(repo)).isDirectory() ||
      !sameProject(repo, project.path) ||
      !sameProject(repo, store.registered(id).path)
    )
      throw Error("mcp_project_required");
    return repo;
  } catch {
    throw Error("mcp_project_required");
  }
}

function routes() {
  let activeLanguage: LanguageState | undefined;
  const language = async (preference?: string, version?: string) => {
    const state = (await query(bin, {
      op: "language",
      ...(preference === undefined
        ? {}
        : { preference: text(preference, 32), version: text(version, 128) }),
    })) as LanguageState;
    activeLanguage = state;
    browserControlLocale = state.locale;
    return state;
  };
  const confirmAction = async (
    owner: BrowserWindow,
    copy: Omit<ConfirmationCopy, "theme">,
  ) => {
    const epoch = workbenchDocument;
    if (!readyWorkbenchWindow(owner)) return false;
    const accepted = await askConfirmation(owner, {
      ...copy,
      theme: store.ui().theme,
    });
    return (
      accepted && epoch === workbenchDocument && readyWorkbenchWindow(owner)
    );
  };
  const confirmFullAccess = async (owner: BrowserWindow | null) => {
    if (!owner) throw Error("confirmation_cancelled");
    const locale = (activeLanguage ?? (await language())).locale;
    const copy = (zh: string, en: string, hant: string) =>
      locale === "en" ? en : locale === "zh-Hant" ? hant : zh;
    if (
      !(await confirmAction(owner, {
        warning: true,
        locale,
        action: copy("启用完全访问", "Enable full access", "啟用完全存取"),
        cancel: copy("取消", "Cancel", "取消"),
        message: copy(
          "启用完全访问？",
          "Enable full access?",
          "啟用完全存取？",
        ),
        detail: copy(
          "关闭命令沙箱并允许联网。显式 forbidden、prompt 仍拒绝命令。此选择也用于本次运行之后新建的会话。",
          "Disables command sandboxing and permits network access. Explicit forbidden and prompt rules still block commands. Also applies to new conversations in this run.",
          "關閉命令沙箱並允許連網。顯式 forbidden、prompt 仍拒絕命令。此選擇也用於本次執行之後新建的對話。",
        ),
      }))
    )
      throw Error("confirmation_cancelled");
  };
  const rememberPermission = (mode: PermissionMode): DraftPermission => {
    if (mode !== "full_access") return { mode };
    if (fullAccessGrant?.document !== workbenchDocument)
      fullAccessGrant = { document: workbenchDocument, token: randomUUID() };
    return { mode, confirmation: fullAccessGrant.token };
  };
  const mcp = createMcpSettingsHandlers({
    owner: () => {
      const owner = modelSettingsWindow();
      const epoch = workbenchDocument;
      const valid = () =>
        epoch === workbenchDocument && readyWorkbenchWindow(owner);
      return {
        valid,
        confirm: async (intent, id) => {
          if (!valid()) return false;
          const check = intent === "check";
          const accepted = await confirmAction(owner, {
            warning: true,
            action: check ? "启动并检查" : "启用",
            message: check
              ? "启动本地 MCP 服务进行检查？"
              : "启用本地 MCP 服务？",
            detail: check
              ? `服务「${id}」将从已保存的配置，在当前已登记工作区受限启动。只检查工具列表，不调用工具。`
              : `服务「${id}」可能在之后的新会话中受限启动。现在不会启动，调用工具仍须逐次批准。`,
          });
          return accepted && valid();
        },
        githubLoginProgress: (progress) =>
          owner.webContents.send("cba:github-login-progress", progress),
        openAuthorization: async (id, url, checked, githubCode) => {
          if (!valid()) throw Error("oauth_cancelled");
          const accepted = await confirmAction(
            owner,
            githubCode
              ? {
                  locale: browserControlLocale,
                  ...(browserControlLocale === "en"
                    ? {
                        action: "Open GitHub",
                        cancel: "Cancel",
                        message: `GitHub device code: ${githubCode}`,
                        detail:
                          "Note this code before opening your browser. Enter it only at github.com/login/device. Never share it with anyone.",
                      }
                    : browserControlLocale === "zh-Hant"
                      ? {
                          action: "開啟 GitHub",
                          cancel: "取消",
                          message: `GitHub 裝置碼　${githubCode}`,
                          detail:
                            "請先記下此碼，再開啟瀏覽器。僅在 github.com/login/device 輸入，請勿與他人分享。",
                        }
                      : {
                          action: "打开 GitHub",
                          message: `GitHub 设备码　${githubCode}`,
                          detail:
                            "请先记下此码，再打开浏览器。仅在 github.com/login/device 输入，请勿与他人分享。",
                        }),
                }
              : {
                  action: "打开浏览器",
                  message: "在浏览器中授权 MCP 服务？",
                  detail: `服务「${id}」将前往 ${url.origin}。授权完成后返回此窗口。`,
                },
          );
          if (!accepted || !valid()) throw Error("oauth_cancelled");
          await checked();
          if (!valid()) throw Error("oauth_cancelled");
          try {
            await shell.openExternal(url.href);
          } catch {
            throw Error(
              githubCode ? "github_browser_unavailable" : "oauth_unavailable",
            );
          }
        },
      };
    },
    checkRepo: mcpRegisteredRepo,
    query: (request) => {
      modelSettingsWindow();
      return query(bin, request);
    },
    startProbe: (request) => startMcpProbe(bin, request),
    startLogin: (request, open) => startMcpLogin(bin, request, open),
  });
  mcpHandlers = mcp;
  const models = createModelSetupHandlers({
    resolveRepo: modelSettingsRepo,
    query: (request, options) => {
      modelSettingsWindow();
      return query(bin, request, options);
    },
    confirm: async (message, detail) => {
      const owner = modelSettingsWindow();
      const accepted = await confirmAction(owner, {
        action: "继续",
        message,
        detail,
      });
      if (!accepted || owner !== modelSettingsWindow())
        throw Error("confirmation_cancelled");
    },
    requestProtectedSecret: () => askProtectedSecret(modelSettingsWindow()),
    protectedSupported:
      process.platform === "win32" || process.platform === "darwin",
    protectedInput: () =>
      (protectedKeyInput ??= new ProtectedKeyInput(modelSettingsWindow())),
  });
  const plugins = createPluginSettingsHandlers({
    // These are exclusion hints, never a CLI cwd or a policy source.
    cliExcludedRepos: () =>
      store.registeredProjects().map((project) => project.path),
    owner: modelSettingsWindow,
    query: (request) => query(bin, request),
    startOAuth: mcp.startPluginLogin,
    cancelOAuth: mcp.routes.mcpCancelLogin,
    protectedInput: () =>
      (protectedKeyInput ??= new ProtectedKeyInput(modelSettingsWindow())),
  });
  const reviewedPlugins = createExternalPluginHandlers({
    checkRepo: mcpRegisteredRepo,
    owner: () => {
      const owner = modelSettingsWindow();
      if (!readyWorkbenchWindow(owner)) throw Error("confirmation_cancelled");
      return workbenchDocument;
    },
    query: (request) =>
      query(
        bin,
        request,
        // Only an already-confirmed external STDIO project reaches these
        // requests with repo; allow the host's bounded cold runner bootstrap.
        typeof request.repo === "string" &&
          (request.op === "pluginsExternalProbe" ||
            request.op === "pluginsExternalSetTools")
          ? { timeoutMs: 85_000 }
          : undefined,
      ),
    snapshot: visiblePluginSnapshot,
    protectedInput: () =>
      (protectedKeyInput ??= new ProtectedKeyInput(modelSettingsWindow())),
    oauth: mcp.startExternalPluginLogin,
    cancelOAuth: mcp.routes.mcpCancelLogin,
    selectDirectory: async () => {
      const picked = await dialog.showOpenDialog(modelSettingsWindow(), {
        title: "选择 Agent Plugins 目录",
        properties: ["openDirectory", "noResolveAliases"],
      });
      return picked.canceled ? null : (picked.filePaths[0] ?? null);
    },
    readPortable: async () => {
      const picked = await dialog.showOpenDialog(modelSettingsWindow(), {
        title: "导入插件配置",
        properties: ["openFile", "noResolveAliases"],
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      const file = picked.canceled ? undefined : picked.filePaths[0];
      if (!file) return null;
      const selected = await lstat(file);
      if (!selected.isFile() || selected.isSymbolicLink())
        throw Error("plugin_import_invalid_file");
      if (selected.size > MAX_PORTABLE_BYTES)
        throw Error("plugin_import_too_large");
      const handle = await open(
        file,
        fsFlags.O_RDONLY | (fsFlags.O_NOFOLLOW ?? 0),
      );
      try {
        const opened = await handle.stat();
        if (
          !opened.isFile() ||
          selected.dev !== opened.dev ||
          selected.ino !== opened.ino
        )
          throw Error("plugin_import_invalid_file");
        if (opened.size > MAX_PORTABLE_BYTES)
          throw Error("plugin_import_too_large");
        const bytes = Buffer.alloc(MAX_PORTABLE_BYTES + 1);
        let size = 0;
        while (size < bytes.length) {
          const next = await handle.read(
            bytes,
            size,
            bytes.length - size,
            size,
          );
          if (!next.bytesRead) break;
          size += next.bytesRead;
        }
        if (size > MAX_PORTABLE_BYTES) throw Error("plugin_import_too_large");
        try {
          return new TextDecoder("utf-8", { fatal: true }).decode(
            bytes.subarray(0, size),
          );
        } finally {
          bytes.fill(0);
        }
      } finally {
        await handle.close();
      }
    },
    savePortable: async (document, content) => {
      const owner = modelSettingsWindow();
      const picked = await dialog.showSaveDialog(owner, {
        title: "导出插件配置",
        defaultPath: "clew-plugins.json",
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      if (picked.canceled || !picked.filePath) return false;
      if (document !== workbenchDocument || !readyWorkbenchWindow(owner))
        throw Error("confirmation_cancelled");
      try {
        await writeFile(picked.filePath, content, {
          flag: "wx",
          mode: 0o600,
        });
      } catch (error) {
        if (
          error instanceof Error &&
          "code" in error &&
          error.code === "EEXIST"
        )
          throw Error("plugin_export_exists");
        throw Error("plugin_export_failed");
      }
      return true;
    },
    confirm: async (_document, action, detail) => {
      const copy = {
        install: { action: "确认安装", message: "安装此外部插件？", detail },
        import: {
          action: "应用更改",
          message: "导入并应用这些插件配置？",
          detail: `将尝试应用 ${detail} 项更改。不会导入凭证或覆盖手动 MCP 服务。`,
        },
        stdio: {
          action: "确认启动",
          message: "在项目受管环境中启动插件的本地 MCP 服务？",
          detail,
        },
        tools: {
          action: "确认工具范围",
          message: "保存此外部服务的工具白名单？",
          detail,
        },
      };
      return confirmAction(modelSettingsWindow(), {
        ...copy[action],
        warning: true,
      });
    },
  });
  const account = createChatgptLoginHandlers({
    platform: process.platform,
    repo: modelSettingsRepo,
    valid: () => !!win && readyWorkbenchWindow(win),
    confirm: async () => {
      const owner = modelSettingsWindow();
      return await confirmAction(owner, {
        action: "继续登录",
        message: "在系统浏览器中登录 ChatGPT？",
        detail:
          "使用与 TUI 相同的 Windows 账号登录通道。授权信息由本机受保护存储管理，不交给对话或网页。",
      });
    },
    query: (request) => query(bin, request),
    start: (request) => startChatgptLogin(bin, request),
  });
  accountHandlers = account;
  const handlers: Record<string, (...args: any[]) => unknown> = {
    ...models,
    ...account.routes,
    ...mcp.routes,
    ...plugins,
    ...reviewedPlugins,
    ...createWorkspaceFileRoutes({
      projectPath: (id) => project(id).path,
      text,
      withWorkspaceFiles,
      showItemInFolder: (location) => shell.showItemInFolder(location),
    }),
    prepareImage: async (rawScope, bytes: unknown) => {
      const scope = imageScope(rawScope);
      const workbench = imageWorkbench(scope);
      if (!(bytes instanceof ArrayBuffer)) throw Error("invalid_image_input");
      if (bytes.byteLength > MAX_SOURCE_BYTES)
        throw Error("image_source_too_large");
      const image = await userImageDrafts.prepare(
        bin,
        workbench.document,
        Buffer.from(bytes),
      );
      workbench.assertCurrent();
      return userImageDrafts.stage(workbench.document, scope, image);
    },
    pickImages: async (rawScope) => {
      const scope = imageScope(rawScope);
      const workbench = imageWorkbench(scope);
      const choice = await dialog.showOpenDialog(workbench.owner, {
        properties: ["openFile", "multiSelections"],
        filters: [
          {
            name: "PNG / JPEG / WebP / BMP / GIF",
            extensions: userImageExtensions,
          },
        ],
      });
      if (choice.canceled) return [];
      workbench.assertCurrent();
      if (choice.filePaths.length > 4) throw Error("image_count_limit");
      const staged: DraftImage[] = [];
      try {
        for (const path of choice.filePaths) {
          workbench.assertCurrent();
          const raw = await readPickedImage(path);
          workbench.assertCurrent();
          const image = await userImageDrafts.prepare(
            bin,
            workbench.document,
            raw,
          );
          workbench.assertCurrent();
          staged.push(userImageDrafts.stage(workbench.document, scope, image));
        }
        return staged;
      } catch (error) {
        userImageDrafts.release(
          workbench.document,
          staged.map(({ key }) => key),
        );
        throw error;
      }
    },
    attachmentPreview: async (projectId, threadId, refId) =>
      (await historyImage(imageScope({ projectId, threadId }), refId)).image,
    attachmentThumbnail: async (projectId, threadId, refId) =>
      (await historyImage(imageScope({ projectId, threadId }), refId, true))
        .image,
    reattachImage: async (rawScope, refId) => {
      const scope = imageScope(rawScope);
      const { workbench, image } = await historyImage(scope, refId);
      return userImageDrafts.stage(workbench.document, scope, image);
    },
    releaseImages: (keys) => userImageDrafts.release(workbenchDocument, keys),
    openWebLink: async (raw) => {
      const u = checkedWebLink(raw);
      if (!win) return;
      const accepted = await confirmAction(win, {
        action: "在浏览器打开",
        message: "在默认浏览器打开外部网站？",
        detail: u.origin + "\n" + u.pathname + u.search + u.hash,
      });
      if (accepted) await shell.openExternal(u.href);
    },
    projects: async () => {
      const rows = (await query(bin, { op: "projects" })) as {
        projects: { repo: string }[];
      };
      for (const r of rows.projects) {
        if (typeof r.repo === "string") store.discover(r.repo);
      }
      return store.projects();
    },
    catalogRevision: (key, ...extra) => {
      if (extra.length) throw Error("invalid_revision_request");
      return readCatalogRevision(key, project, (request) =>
        query(bin, request),
      );
    },
    worktree: async (key, request) => {
      const p = project(key);
      const actions = [
        "current",
        "list",
        "create",
        "fork",
        "diff",
        "merge",
        "cleanup",
      ];
      if (!request || !actions.includes(request.action))
        throw Error("invalid_worktree_request");
      const result = (await query(bin, {
        op: "worktree",
        repo: p.path,
        action: request.action,
        id: request.id === undefined ? undefined : text(request.id, 256),
        discardIgnored: request.discardIgnored === true,
        thread:
          request.thread === undefined ? undefined : threadId(request.thread),
        cutoff:
          request.cutoff === undefined ? undefined : forkCutoff(request.cutoff),
      })) as import("../shared").WorktreeReply & { error?: string };
      if (result.error) throw Error(result.error);
      if (result.worktree && ["create", "fork"].includes(request.action)) {
        result.project = await store.register(result.worktree.path);
        await syncPeerThreadRoots();
      }
      return result;
    },
    chooseProject: async () => {
      if (!win) return null;
      const r = await dialog.showOpenDialog(win, {
        title: "打开项目文件夹",
        properties: ["openDirectory"],
      });
      if (r.canceled || !r.filePaths.length) return null;
      const registered = await store.register(r.filePaths[0]);
      await syncPeerThreadRoots();
      return registered;
    },
    removeProject: async (k) => {
      const p = project(k);
      if (localTerminals.hasRunning(p.id))
        throw Error("project_has_running_terminals");
      const finishRemoval = projectSessions.beginRemoval(p.id);
      try {
        const remaining = await store.remove(p.id);
        await syncPeerThreadRoots();
        cancelProjectFileQuery(p.id);
        localTerminals.removeProject(p.id);
        browserPreviews.removeProject(p.id);
        if (win) localPages.closeScopes(win, undefined, p.id);
        userImageDrafts.removeProject(p.id);
        notifications.removeProject(p.id);
        void mcp.cancel(p.id);
        return remaining;
      } finally {
        finishRemoval();
      }
    },
    archiveState: (k, id) =>
      observeArchiveState(() => ownsThread(project(k).path, threadId(id))),
    archiveCatalog: async (ids, rawQuery, rawCursor) => {
      if (!Array.isArray(ids)) throw Error("invalid_archive_scope");
      const projectIds = ids.map((id) => text(id, 64));
      if (
        typeof rawQuery !== "string" ||
        rawQuery.length > 256 ||
        rawQuery.includes("\0")
      )
        throw Error("invalid_archive_query");
      const after = rawCursor && {
        projectId: text(rawCursor.projectId, 64),
        id: text(rawCursor.id, 240),
        updatedAt: integer(rawCursor.updatedAt),
      };
      if (after && !projectIds.includes(after.projectId))
        throw Error("invalid_archive_cursor");
      archiveSearch?.abort();
      const controller = new AbortController();
      archiveSearch = controller;
      const document = workbenchDocument;
      try {
        const page = await readArchiveCatalog(
          projectIds,
          after,
          async (id, cursor, limit) => {
            const p = project(id);
            const reply = (await query(
              bin,
              {
                op: "archivedTitles",
                repo: p.path,
                query: rawQuery.trim(),
                after: cursor,
                limit,
              },
              { signal: controller.signal },
            )) as { threads: Page["threads"]; hasMore: boolean };
            if (project(id).path !== p.path) throw Error("unknown_project");
            return reply;
          },
          controller.signal,
        );
        if (document !== workbenchDocument) throw Error("stale_workbench");
        const stillKnown = new Set(store.projects().map((p) => p.id));
        const rows = page.rows.filter((row) => stillKnown.has(row.projectId));
        return {
          ...page,
          rows,
          incomplete: page.incomplete || rows.length !== page.rows.length,
        };
      } finally {
        if (archiveSearch === controller) archiveSearch = undefined;
      }
    },
    searchThreads: (k, q, offset) =>
      query(bin, {
        op: "search",
        repo: project(k).path,
        query: text(q, 1024),
        offset: opt(offset),
        limit: 60,
      }),
    deleteArchivedThread: async (k, id) => {
      const p = project(k),
        thread = threadId(id);
      const locale = (activeLanguage ?? (await language())).locale;
      const copy = (zh: string, en: string, hant: string) =>
        locale === "en" ? en : locale === "zh-Hant" ? hant : zh;
      // Main-owned confirmation is bound to this exact identity; renderer
      // cannot substitute a selected row after the question has opened.
      if (
        !(await confirmAction(modelSettingsWindow(), {
          action: copy("永久删除", "Delete permanently", "永久刪除"),
          cancel: copy("取消", "Cancel", "取消"),
          locale,
          warning: true,
          message: copy(
            "永久删除这条已归档会话？",
            "Permanently delete this archived conversation?",
            "永久刪除這則已封存對話？",
          ),
          detail: `${p.name} · ${thread}\n${copy("会话和本地标题、权限、归档记录将删除，无法恢复。不会删除项目文件。", "The conversation and local title, permission and archive records will be deleted permanently. Project files will not be deleted.", "對話與本機標題、權限、封存記錄將永久刪除，無法還原。不會刪除專案檔案。")}`,
        }))
      )
        return { deleted: false };
      if (project(k).path !== p.path) throw Error("invalid_project");
      return query(bin, { op: "deleteArchived", repo: p.path, id: thread });
    },
    language: () => language(),
    setLanguage: (preference, version) => language(preference, version),
    archiveThread: (k, id) => changeArchived(k, id, true),
    restoreThread: (k, id) => changeArchived(k, id, false),
    threads: (k, offset, limit, archived) =>
      query(bin, {
        op: "list",
        repo: project(k).path,
        offset: opt(offset),
        limit: opt(limit, 1, 100),
        archived: optBool(archived),
      }),
    history: (k, id, before, limit, beforeEditSequence) =>
      query(bin, {
        op: "read",
        repo: project(k).path,
        id: threadId(id),
        before: opt(before),
        limit: opt(limit, 1, 100),
        beforeEditSequence: opt(beforeEditSequence, 1),
      }),
    queuedSteerReceipt: async (k, id, runtimeSessionId, turn, inputId) => {
      const uncertain = { status: "uncertain" } as const;
      try {
        const p = project(k),
          document = workbenchDocument;
        const reply = await query(bin, {
          op: "queuedSteerReceipt",
          repo: p.path,
          id: threadId(id),
          runtimeSessionId: text(runtimeSessionId, 256),
          turn: integer(turn, 1),
          inputId: text(inputId, 160),
        });
        if (
          closing ||
          document !== workbenchDocument ||
          project(k).path !== p.path ||
          !reply ||
          typeof reply !== "object" ||
          !("status" in reply)
        )
          return uncertain;
        const { status } = reply;
        return status === "recorded" || status === "not_recorded"
          ? { status }
          : uncertain;
      } catch {
        return uncertain;
      }
    },
    usage: (k, id) =>
      query(bin, {
        op: "usage",
        repo: project(k).path,
        id: threadId(id),
      }),
    skills: (k) => query(bin, { op: "skills", repo: project(k).path }),
    collaborationView: (id, parent, child, before) =>
      peer(id).ask({
        method: "children_view",
        parent: text(parent, 240),
        child: child === undefined ? null : text(child, 240),
        before:
          before === undefined
            ? null
            : integer(before, 0, Number.MAX_SAFE_INTEGER),
      }) as Promise<
        import("../shared").ChildCatalog | import("../shared").ChildView
      >,
    setSkillEnabled: async (k, id, enabled, version, sid) => {
      if (
        typeof enabled !== "boolean" ||
        typeof id !== "string" ||
        !/^[a-f0-9]{64}$/.test(id)
      )
        throw Error("invalid_skill_selection");
      const p = project(k);
      const active = sid === undefined ? undefined : peer(sid);
      if (active && sessionProjects.get(active) !== p.id)
        throw Error("invalid_project");
      return applySkillPolicy(
        () =>
          query(bin, {
            op: "setSkillEnabled",
            repo: p.path,
            id,
            enabled,
            version: text(version, 256),
          }) as ReturnType<DesktopAPI["skills"]>,
        active
          ? () => active.ask({ method: "set_skill_policy", id, enabled })
          : undefined,
      );
    },
    refreshSessionSkills: (sid) => peer(sid).ask({ method: "refresh_skills" }),
    mcpPublishedTools: async (sid) => {
      const result = (await peer(sid).ask({
        method: "mcp_published_tools",
      })) as { tools?: unknown };
      if (
        !Array.isArray(result?.tools) ||
        result.tools.length > 4096 ||
        result.tools.some((t) => typeof t !== "string" || t.length > 512)
      )
        throw Error("invalid_mcp_runtime_tools");
      return { tools: result.tools };
    },
    childAgents: (k, id) =>
      query(bin, {
        op: "childAgents",
        repo: project(k).path,
        id: threadId(id),
      }),
    childHistory: (k, id, child, before, limit) =>
      query(bin, {
        op: "childHistory",
        repo: project(k).path,
        id: threadId(id),
        child: threadId(child),
        before: opt(before),
        limit: opt(limit, 1, 100),
      }),
    chooseReference: async (k) => {
      if (!win) return null;
      const root = await realpath(project(k).path);
      const res = await dialog.showOpenDialog(win, {
        title: "选择要引用的文件",
        defaultPath: root,
        properties: ["openFile"],
      });
      if (res.canceled || !res.filePaths.length) return null;
      const selected = res.filePaths[0],
        abs = await realpath(selected);
      const relative = (q: string) => path.relative(root, q);
      const bad = (p: string) =>
        !p ||
        path.isAbsolute(p) ||
        p
          .split(path.sep)
          .some(
            (x) =>
              x === ".." ||
              x.toLowerCase() === ".git" ||
              /[\x00-\x1f\x7f]/.test(x),
          );
      if (
        bad(relative(selected)) ||
        bad(relative(abs)) ||
        !(await stat(abs)).isFile()
      )
        throw Error("reference_outside_project");
      return relative(abs).split(path.sep).join("/");
    },
    fileCandidates: (id, q, include) => {
      if (
        typeof q !== "string" ||
        [...q].length > 256 ||
        q.includes("\0") ||
        (include !== undefined && typeof include !== "boolean")
      )
        throw Error("invalid_search");
      return peer(id).ask({
        method: "file_candidates",
        query: q,
        include_ignored: include === true,
      });
    },
    projectFileCandidates: async (id, q, include) => {
      const p = project(id);
      if (
        typeof q !== "string" ||
        [...q].length > 256 ||
        /[\s\p{Cc}]/u.test(q) ||
        (include !== undefined && typeof include !== "boolean")
      )
        throw Error("invalid_search");
      if (!q) {
        cancelProjectFileQuery(p.id);
        return { status: "empty", items: [] };
      }
      cancelProjectFileQuery();
      const controller = new AbortController();
      projectFileQuery = { projectId: p.id, controller };
      try {
        const repo = await realpath(p.path);
        if (!sameProject(repo, p.path) || project(id).path !== p.path)
          throw Error("invalid_project");
        return await query(
          bin,
          {
            op: "projectFileCandidates",
            repo,
            query: q,
            includeIgnored: include === true,
          },
          { signal: controller.signal, immediate: true },
        );
      } finally {
        if (projectFileQuery?.controller === controller)
          projectFileQuery = undefined;
      }
    },
    messageActions: async (id) => {
      const owner = peer(id);
      return editSentInputPeers.has(owner)
        ? messageActions(await owner.ask({ method: "message_actions" }))
        : [];
    },
    editInputDraft: async (k, id, rawAnchor) => {
      const p = project(k),
        tid = threadId(id),
        anchor = editAnchor(rawAnchor);
      const owner = [...sessions.values()].find(
        (peer) =>
          sessionProjects.get(peer) === p.id &&
          sessionThreads.get(peer) === tid,
      );
      if (owner && !editSentInputPeers.has(owner))
        throw Error("edit_sidecar_unsupported");
      const result = owner
        ? await owner.ask({ method: "edit_input", anchor })
        : await query(bin, { op: "editInput", repo: p.path, id: tid, anchor });
      return editDraft(result, anchor);
    },
    editInputReceipt: async (k, id, rawOperationId, rawInputId) => {
      const p = project(k),
        tid = threadId(id);
      const operationId = editId(rawOperationId),
        inputId = editId(rawInputId);
      const owner = [...sessions.values()].find(
        (peer) =>
          sessionProjects.get(peer) === p.id &&
          sessionThreads.get(peer) === tid,
      );
      try {
        const result = owner
          ? editSentInputPeers.has(owner)
            ? await owner.ask({
                method: "edit_receipt",
                operation_id: operationId,
                input_id: inputId,
              })
            : undefined
          : await query(bin, {
              op: "editReceipt",
              repo: p.path,
              id: tid,
              operationId,
              inputId,
            });
        return editReceipt(result, operationId, inputId);
      } catch {
        return { status: "unknown" };
      }
    },
    editInputCommit: async (
      k,
      id,
      connection,
      rawDraftId,
      rawRequest,
      browserScope,
    ) => {
      const p = project(k),
        tid = threadId(id),
        owner = peer(connection);
      if (
        sessionProjects.get(owner) !== p.id ||
        sessionThreads.get(owner) !== tid
      )
        throw Error("edit_invalid_source");
      if (!editSentInputPeers.has(owner))
        throw Error("edit_sidecar_unsupported");
      const draftId = editId(rawDraftId);
      const request = editRequest(rawRequest);
      const document = workbenchDocument;
      const images = userImageDrafts.payload(
        document,
        p.id,
        tid,
        connection,
        false,
        request.imageKeys,
        draftId,
      );
      const display = desktopDisplays.get(connection);
      const window = win;
      let scoped: string | undefined;
      if (display && window && readyWorkbenchWindow(window)) {
        try {
          scoped = browserOwnerScope(p, browserScope);
        } catch {
          // A stale display context does not make an ordinary edit invalid.
        }
      }
      if (scoped && display && window) {
        const scope = scoped;
        editDisplayStarts.set(owner, {
          operationId: request.operationId,
          inputId: request.inputId,
          begin: () => {
            const current = () =>
              document === workbenchDocument &&
              readyWorkbenchWindow(window) &&
              project(p.id).path === p.path &&
              sessions.get(connection) === owner;
            if (!current()) return;
            const task = display.beginStart(request.inputId, scope, tid);
            notifications.expectStart(owner);
            if (task && browserControlPeers.has(owner)) {
              const targets = browserPreviews.agentTargets(
                document,
                p.id,
                task.workspaceScope,
              );
              for (const target of targets) {
                const valid = target.current;
                target.current = () => current() && valid();
              }
              browserPreviews.control.beginTurn(task, targets);
            }
          },
        });
      }
      try {
        const result = editAccepted(
          await owner.askEdit({
            method: "edit_start",
            anchor: request.anchor,
            operation_id: request.operationId,
            input_id: request.inputId,
            text: request.text,
            retained_indexes: request.retainedIndexes,
            images,
            ...(scoped ? { desktop_user: true } : {}),
          }),
          request.operationId,
          request.inputId,
        );
        if (result.receipt) editDisplayStarts.delete(owner);
        return result;
      } catch (error) {
        // A soft timeout does not prove the command never ran. Its original
        // display binding can still be installed on its exact committed event.
        if (
          !(error instanceof Error) ||
          error.message !== "edit_result_unknown"
        )
          editDisplayStarts.delete(owner);
        throw error;
      }
    },
    rewind: async (k, id, request) => {
      const p = project(k),
        tid = threadId(id);
      const owner = [...sessions.values()].find(
        (peer) =>
          sessionProjects.get(peer) === p.id &&
          sessionThreads.get(peer) === tid,
      );
      const result = owner
        ? await owner.askFork({ method: "rewind", request }, 300000)
        : await query(
            bin,
            { op: "rewind", repo: p.path, id: tid, request },
            { timeoutMs: 300000 },
          );
      return result as import("../shared").RewindResult;
    },
    forkChoices: async (k, id) => {
      const p = project(k),
        tid = threadId(id);
      const owner = [...sessions.values()].find(
        (peer) =>
          sessionProjects.get(peer) === p.id &&
          sessionThreads.get(peer) === tid,
      );
      if (owner && !conversationForkPeers.has(owner))
        throw Error("fork_sidecar_unsupported");
      const result = owner
        ? await owner.askFork({ method: "fork_points" })
        : await query(bin, { op: "forkPoints", repo: p.path, id: tid });
      return forkChoicesResult(result);
    },
    forkThread: async (k, id, operationId, selectedCutoff) => {
      const p = project(k),
        tid = threadId(id),
        targetId = forkOperation(operationId),
        cutoff = forkCutoff(selectedCutoff);
      const key = JSON.stringify([p.id, tid, targetId, cutoff]);
      const existing = forkJobs.get(key);
      if (existing) return existing;
      const run = async () => {
        const end = projectSessions.beginSession(p.id);
        try {
          const owner = [...sessions.values()].find(
            (peer) =>
              sessionProjects.get(peer) === p.id &&
              sessionThreads.get(peer) === tid,
          );
          if (owner && !conversationForkPeers.has(owner))
            throw Error("fork_sidecar_unsupported");
          const result = owner
            ? await owner.askFork({
                method: "fork_conversation",
                target_id: targetId,
                cutoff,
              })
            : await query(bin, {
                op: "fork",
                repo: p.path,
                id: tid,
                targetId,
                cutoff,
              });
          return forkResult(result, targetId, cutoff);
        } finally {
          end();
        }
      };
      const job = run();
      forkJobs.set(key, job);
      try {
        return await job;
      } finally {
        if (forkJobs.get(key) === job) forkJobs.delete(key);
      }
    },
    renameThread: (k, id, title) => {
      if (
        typeof title !== "string" ||
        [...title].length > 112 ||
        title.includes("\0")
      )
        throw Error("invalid_title");
      return query(bin, {
        op: "rename",
        repo: project(k).path,
        id: threadId(id),
        title,
      });
    },
    setReasoning: (k, profile, effort, version) =>
      query(bin, {
        op: "setReasoning",
        repo: modelSettingsRepo(k),
        profile: text(profile, 512),
        effort: text(effort, 128),
        version: text(version, 256),
      }),
    setPermission: async (k, mode, version) => {
      if (!["ask", "auto", "full_access"].includes(mode))
        throw Error("invalid_permission");
      const repo = project(k).path,
        v = text(version, 256),
        current = (await query(bin, { op: "settings", repo })) as {
          permission: string;
          version: string;
        };
      if (current.version !== v) throw Error("stale_version");
      const ranks = ["ask", "auto", "full_access"];
      if (ranks.indexOf(mode) > ranks.indexOf(current.permission)) {
        if (!win) throw Error("confirmation_cancelled");
        const locale = (activeLanguage ?? (await language())).locale;
        const copy = (zh: string, en: string, hant: string) =>
          locale === "en" ? en : locale === "zh-Hant" ? hant : zh;
        const accepted = await confirmAction(win, {
          warning: true,
          locale,
          action: copy(
            "更改默认权限",
            "Change default permissions",
            "變更預設權限",
          ),
          cancel: copy("取消", "Cancel", "取消"),
          message: copy(
            "放宽新会话的默认权限？",
            "Relax default permissions for new conversations?",
            "放寬新對話的預設權限？",
          ),
          detail:
            mode === "full_access"
              ? copy(
                  "关闭命令沙箱并允许联网。显式 forbidden、prompt 仍拒绝命令。不会更改已打开的会话。",
                  "Disables command sandboxing and permits network access. Explicit forbidden and prompt rules still block commands. Open conversations are unchanged.",
                  "關閉命令沙箱並允許連網。顯式 forbidden、prompt 仍拒絕命令。不會變更已開啟的對話。",
                )
              : copy(
                  "后续会话的审批请求将由模型审核；显式 prompt 仍需人工确认。不会更改已打开的会话。",
                  "A model will review approval requests in new conversations; explicit prompt rules still require human confirmation. Open conversations are unchanged.",
                  "後續對話的審批請求將由模型審核；顯式 prompt 仍需人工確認。不會變更已開啟的對話。",
                ),
        });
        if (!accepted) throw Error("confirmation_cancelled");
      }
      return query(bin, { op: "setPermission", repo, mode, version: v });
    },
    settings: (k) => query(bin, { op: "settings", repo: project(k).path }),
    projectMemory: async (key, request) => {
      const repo = project(key).path;
      if (
        !request ||
        typeof request !== "object" ||
        ![
          "list",
          "read",
          "write",
          "update",
          "delete",
          "search",
          "set_enabled",
          "preview_promote",
          "confirm_promote",
        ].includes(request.op)
      )
        throw Error("memory_invalid_request");
      if (request.op === "confirm_promote") {
        const preview = (await query(bin, {
          op: "projectMemory",
          repo,
          request: { op: "preview_promote", name: request.name },
        })) as MemoryResult;
        if (!win) throw Error("confirmation_cancelled");
        if (preview.version !== request.version)
          throw Error("memory_version_conflict");
        const locale = (activeLanguage ?? (await language())).locale;
        const copy = (zh: string, en: string, hant: string) =>
          locale === "en" ? en : locale === "zh-Hant" ? hant : zh;
        const accepted = await confirmAction(win, {
          warning: true,
          action: copy("写入 AGENTS.md", "Write AGENTS.md", "寫入 AGENTS.md"),
          message: copy(
            "将这份记忆沉淀为项目规则？",
            "Promote this memory into project rules?",
            "將這份記憶沉澱為專案規則？",
          ),
          detail: `${preview.target}\n\n${preview.content}`,
        });
        if (!accepted) throw Error("confirmation_cancelled");
      }
      return query(bin, { op: "projectMemory", repo, request });
    },
    verification: (k, thread, change) => query(bin, {op:"verification",repo:project(k).path,thread:text(thread,1024),change}),
    hooks: async (k, change) => {
      const reply = (await query(bin, {
        op: "hooks",
        repo: project(k).path,
        change,
      })) as { sources?: HookSource[] };
      if (!Array.isArray(reply.sources)) throw Error("invalid_data_reply");
      return reply.sources;
    },

    policySnapshot: () => query(bin, { op: "policySnapshot" }),
    readPolicyFile: (name) =>
      query(bin, { op: "readPolicyFile", name: text(name, 1024) }),
    savePolicyFile: (name, revision, content) => {
      if (
        typeof content !== "string" ||
        typeof revision !== "string" ||
        !/^[a-f0-9]{64}$/.test(revision)
      )
        throw Error("invalid_policy_action");
      return query(bin, {
        op: "savePolicyFile",
        name: text(name, 1024),
        revision,
        content,
      });
    },
    setPolicyRule: (id, enabled) => {
      if (typeof enabled !== "boolean") throw Error("invalid_policy_action");
      return query(bin, { op: "setPolicyRule", id: text(id, 512), enabled });
    },
    removePolicyRule: (id) =>
      query(bin, { op: "removePolicyRule", id: text(id, 512) }),
    globalRules: () => query(bin, { op: "globalRules" }),
    saveGlobalRules: (version: unknown, content: unknown) => {
      if (
        typeof version !== "string" ||
        !/^[a-f0-9]{64}$/.test(version) ||
        typeof content !== "string" ||
        Buffer.byteLength(content, "utf8") > 32 * 1024 ||
        content.includes("\0")
      )
        throw Error("global_rules_invalid");
      const bytes = Buffer.from(content, "utf8");
      if (bytes.toString("utf8") !== content)
        throw Error("global_rules_invalid");
      // A full 32 KiB UTF-8 file still fits the bounded desktop-data frame.
      return query(bin, {
        op: "saveGlobalRules",
        version,
        contentBase64: bytes.toString("base64"),
      });
    },
    setProfile: (k, profile, version) =>
      query(bin, {
        op: "setProfile",
        repo: modelSettingsRepo(k),
        profile: text(profile, 512),
        version: text(version, 256),
      }),
    openSession,
    mcpRuntimeStatus: async (id) =>
      visibleMcpRuntimeStatus(
        await peer(id).ask({ method: "mcp_runtime_status" }),
      ),
    threadPermission: (k, tid) =>
      query(bin, {
        op: "threadPermission",
        repo: project(k).path,
        id: threadId(tid),
      }),
    sessionPermission: async (id) =>
      permissionState(await peer(id).ask({ method: "permission_state" })),
    chooseDraftPermission: async (requested) => {
      const mode = permissionMode(requested);
      if (mode === "full_access") await confirmFullAccess(win);
      return rememberPermission(mode);
    },
    setSessionPermission: async (id, requested, version) => {
      const child = peer(id);
      if (startingSessions.has(child)) throw Error("turn_busy");
      const owner = win;
      const document = workbenchDocument;
      const mode = permissionMode(requested);
      const current = permissionState(
        await child.ask({ method: "permission_state" }),
      );
      if (current.version !== version) throw Error("stale_version");
      if (current.mode === mode) throw Error("stale_version");
      if (mode === "auto" && !current.autoAvailable)
        throw Error("auto_reviewer_unavailable");
      if (
        !owner ||
        !readyWorkbenchWindow(owner) ||
        document !== workbenchDocument ||
        peer(id) !== child
      )
        throw Error("session_not_active");
      if (mode === "full_access") await confirmFullAccess(owner);
      if (peer(id) !== child) throw Error("session_not_active");
      if (startingSessions.has(child)) throw Error("turn_busy");
      const state = permissionState(
        await child.ask({ method: "set_permission_mode", mode, version }),
      );
      if (document !== workbenchDocument || !readyWorkbenchWindow(owner))
        throw Error("session_not_active");
      return { state, choice: rememberPermission(state.mode) };
    },
    selectModel: (id, profile, revision, reasoning) => {
      if (
        reasoning !== undefined &&
        (!reasoning ||
          !["off", "service_default", "enabled"].includes(reasoning.mode) ||
          (reasoning.effort !== undefined &&
            (reasoning.mode !== "enabled" ||
              !/^[a-z0-9_-]{1,32}$/i.test(reasoning.effort))))
      )
        throw Error("invalid_model_choice");
      return peer(text(id, 64)).ask({
        method: "select_model",
        profile: text(profile, 256),
        revision: text(revision, 100),
        ...(reasoning === undefined
          ? {}
          : {
              reasoning: {
                mode: reasoning.mode,
                ...(reasoning.effort ? { effort: reasoning.effort } : {}),
              },
            }),
      });
    },
    send: async (
      id,
      s,
      selectedSkills,
      draftPermission,
      inputId,
      browserScope,
      imageKeys,
    ) => {
      const p = peer(id);
      if (startingSessions.has(p)) throw Error("turn_busy");
      const unstarted = unstartedSessions.has(p);
      const staged = userImageDrafts.payload(
        workbenchDocument,
        sessionProjects.get(p),
        sessionThreads.get(p),
        id,
        unstarted,
        imageKeys,
      );
      const input =
        staged.length &&
        typeof s === "string" &&
        s.length <= 260000 &&
        !s.trim()
          ? ""
          : text(s, 260000);
      const originInputId =
        inputId === undefined ? randomUUID() : text(inputId, 160);
      // An explicit send from the trusted workbench is independent of
      // whether this writer also has a usable browser-control binding.
      if (browserScope !== undefined) {
        for (
          let installing = desktopDisplayBinds.get(p);
          installing;
          installing = desktopDisplayBinds.get(p)
        )
          await installing;
      }
      const display = desktopDisplays.get(id);
      const fromWorkbench = browserScope !== undefined && display !== undefined;
      const skills = skillReferences(selectedSkills);
      if (draftPermission !== undefined && !unstarted)
        throw Error("invalid_session_request");
      if (unstarted) startingSessions.add(p);
      let rejected = () => {};
      let task: ReturnType<DesktopDisplayOwner["beginStart"]>;
      try {
        if (draftPermission !== undefined) {
          // Model selection may have prepared this writer before a later
          // workbench permission choice. Bind the selected draft mode before Start.
          const document = workbenchDocument;
          const owner = win;
          const mode = validatedDraftPermission(draftPermission);
          const current = permissionState(
            await p.ask({ method: "permission_state" }),
          );
          if (
            !owner ||
            document !== workbenchDocument ||
            !readyWorkbenchWindow(owner) ||
            peer(id) !== p
          )
            throw Error("session_not_active");
          if (mode !== current.mode)
            await p.ask({
              method: "set_permission_mode",
              mode,
              version: current.version,
            });
        }
        rejected = notifications.expectStart(p);
        const projectId = sessionProjects.get(p);
        if (fromWorkbench && projectId) {
          const owner = modelSettingsWindow();
          const document = workbenchDocument;
          const registered = project(projectId);
          let scoped: string | undefined;
          try {
            scoped = browserOwnerScope(registered, browserScope);
          } catch {
            // A stale view does not fail ordinary chat, but cannot grant
            // workspace placement or browser access to another view.
          }
          if (scoped && readyWorkbenchWindow(owner))
            task = display.beginStart(
              originInputId,
              scoped,
              sessionThreads.get(p),
            );
          if (task && browserControlPeers.has(p)) {
            const targets = browserPreviews.agentTargets(
              document,
              projectId,
              task.workspaceScope,
            );
            for (const target of targets) {
              const current = target.current;
              target.current = () =>
                document === workbenchDocument &&
                readyWorkbenchWindow(owner) &&
                current() &&
                project(projectId).path === registered.path;
            }
            browserPreviews.control.beginTurn(task, targets);
          }
        }
        await p.ask({
          method: staged.length ? "start_images" : "start",
          ...(staged.length ? { images: staged } : {}),
          ...(task ? { desktop_user: true } : {}),
          input_id: originInputId,
          text: input,
          ...(skills.length ? { skills } : {}),
        });
        unstartedSessions.delete(p);
      } catch (error) {
        rejected();
        if (task) {
          display?.rejectStart(task);
          browserPreviews.control.cancelStart(task);
        }
        throw error;
      } finally {
        startingSessions.delete(p);
      }
    },
    steer: async (id, t, s, selectedSkills, inputId, imageKeys) => {
      const p = peer(id);
      const images = userImageDrafts.payload(
        workbenchDocument,
        sessionProjects.get(p),
        sessionThreads.get(p),
        id,
        false,
        imageKeys,
      );
      const input =
        images.length &&
        typeof s === "string" &&
        s.length <= 260000 &&
        !s.trim()
          ? ""
          : text(s, 260000);
      const skills = skillReferences(selectedSkills);
      await p.ask({
        method: images.length ? "steer_images" : "steer",
        ...(images.length ? { images } : {}),
        turn: integer(t),
        input_id: inputId === undefined ? randomUUID() : text(inputId, 160),
        text: input,
        ...(skills.length ? { skills } : {}),
      });
    },
    resumeCommandCompletion: async (id, session) => {
      const p = peer(id);
      if (startingSessions.has(p)) return { accepted: false };
      const result = await p.ask({
        method: "resume_command_completion",
        session: text(session, 256),
      });
      return {
        accepted:
          !!result &&
          typeof result === "object" &&
          "accepted" in result &&
          result.accepted === true,
      };
    },
    resumeCollaborationResult: async (id, session, resultId) => {
      const p = peer(id);
      if (startingSessions.has(p)) return { accepted: false };
      const result = await p.ask({
        method: "resume_collaboration_result",
        session: text(session, 256),
        result_id: text(resultId, 256),
      });
      return {
        accepted:
          !!result &&
          typeof result === "object" &&
          "accepted" in result &&
          result.accepted === true,
      };
    },
    approvePeerWorkspace: async (connection, rawRequest, approve) => {
      const id = text(connection, 128),
        requestId = text(rawRequest, 256),
        p = peer(id);
      if (typeof approve !== "boolean" || closing)
        throw Error("authority_revoked");
      const key = id + ":" + requestId,
        pending = peerWorkspaceApprovals.get(key);
      if (!pending) throw Error("approval_expired");
      const assertCurrent = () => {
        if (
          closing ||
          peerWorkspaceApprovals.get(key) !== pending ||
          pending.peer !== p ||
          sessions.get(id) !== p ||
          pending.source !== sessionThreads.get(p) ||
          pending.document !== workbenchDocument ||
          pending.cancelling
        )
          throw Error("approval_expired");
      };
      assertCurrent();
      const canonical = approve ? await realpath(pending.repo) : undefined;
      if (
        canonical !== undefined &&
        (!sameProject(canonical, pending.repo) ||
          !(await stat(canonical)).isDirectory())
      )
        throw Error("approval_path_changed");
      assertCurrent();
      const raw = await p.ask({
        method: "peer_workspace_approval_decision",
        request_id: requestId,
        approve,
      });
      if (
        !raw ||
        typeof raw !== "object" ||
        !("accepted" in raw) ||
        raw.accepted !== true
      )
        throw Error("approval_expired");
      if (!approve) {
        if (peerWorkspaceApprovals.get(key) === pending)
          peerWorkspaceApprovals.delete(key);
        return;
      }
      try {
        assertCurrent();
        if (
          !("repo" in raw) ||
          raw.repo !== pending.repo ||
          canonical === undefined
        )
          throw Error("approval_expired");
        if (!sameProject(await realpath(pending.repo), canonical))
          throw Error("approval_path_changed");
        assertCurrent();
        // The user approves both registration and creation, but a saved root
        // does not confirm this dispatch unless its exact request still lives.
        const registered = await store.register(canonical, (resolved) => {
          if (!sameProject(resolved, canonical))
            throw Error("approval_path_changed");
          assertCurrent();
        });
        await syncPeerThreadRoots();
        assertCurrent();
        await p.ask({
          method: "peer_workspace_approval_registered",
          request_id: requestId,
          revision: peerThreadRevision,
        });
        if (peerWorkspaceApprovals.get(key) === pending)
          peerWorkspaceApprovals.delete(key);
        return registered;
      } catch (error) {
        // A successful decision is not a registration receipt. Cancel this
        // exact still-pending approval rather than leave an unusable card.
        await cancelPeerWorkspaceApproval(key, pending);
        throw error;
      }
    },
    peerInbox: async (rawProject, rawThread) => {
      if (closing) throw Error("peer_threads_disabled");
      const p = project(rawProject),
        tid = threadId(rawThread),
        document = workbenchDocument;
      const target = await registeredPeerTarget(peerThreadRoots(), p.path);
      const reply = await query(bin, {
        op: "peer_inbox",
        repo: target.repo,
        thread: tid,
      });
      if (
        closing ||
        document !== workbenchDocument ||
        !sameProject(project(rawProject).path, target.repo)
      )
        throw Error("peer_threads_disabled");
      await registeredPeerTarget(peerThreadRoots(), target.repo);
      return reply;
    },
    peerThreadTarget: async (rawThread, rawWorkspace) => {
      const tid = threadId(rawThread);
      const target = await registeredPeerTarget(
        peerThreadRoots(),
        text(rawWorkspace, 4096),
      );
      if (!(await ownsThread(target.repo, tid)).exists)
        throw Error("missing_thread");
      store.discover(target.repo);
      const shown = store
        .projects()
        .find((p) => sameProject(p.path, target.repo));
      if (!shown) throw Error("unknown_project");
      const binding = [...peerThreadBindings.values()].find(
        (b) => b.threadId === tid && sameProject(b.repo, target.repo),
      );
      const adopt = binding && adoptPeerSession.get(binding.id);
      const session = adopt ? await adopt(shown.id + ":" + tid) : undefined;
      return { project: shown, threadId: tid, ...(session ? { session } : {}) };
    },
    claimPeerThread: async (id, dispatchId) => {
      const connection = text(id, 128);
      const p = peer(connection);
      if (startingSessions.has(p)) return { accepted: false, status: "busy" };
      const binding = peerThreadBindings.get(connection);
      if (!binding) throw Error("peer_thread_offer_required");
      const dispatch = text(dispatchId, 256);
      // A host-accepted peer start can deliver Ask before its turn trace.
      const cancelExpected = notifications.expectStart(p);
      try {
        const receipt = await peerThreadBridge.claim(binding, dispatch);
        if (!receipt.accepted) cancelExpected();
        return receipt;
      } catch (error) {
        cancelExpected();
        throw error;
      }
    },
    compact: async (id) => {
      await peer(id).ask({ method: "compact" });
    },
    interrupt: async (id, t) => {
      const owner = peer(id);
      const turn = integer(t);
      desktopDisplays.get(text(id, 128))?.cancel(turn);
      browserPreviews.control.cancelConnection(id, turn);
      await owner.ask({ method: "interrupt", turn });
    },
    approve: async (id, r, d: Decision) => {
      if (!["once", "session", "persistent", "deny", "abort"].includes(d))
        throw Error("invalid_decision");
      const p = peer(id);
      const request = integer(r);
      notifications.approvalDeciding(p, request);
      await p.ask({ method: "approval", request_id: request, decision: d });
    },
    closeUI: async (token, ui) => {
      const pending = flushRequest;
      if (!closing || !pending || pending.token !== token)
        throw Error("unexpected_close");
      try {
        if (ui !== null) await store.saveUI(ui);
      } finally {
        pending.done();
      }
    },
    release: (id) => release(text(id, 128)),
    desktopSources: (...args) => {
      if (args.length) throw Error("invalid_sources_request");
      // Matches LocalDataRoot::resolve and the environment inherited by the sidecar.
      // This projects fixed locations only; it opens no config, rules, or credentials.
      const home =
        process.platform === "win32"
          ? process.env.USERPROFILE
          : process.env.HOME;
      return {
        platform: process.platform,
        sharedConfig:
          home && path.isAbsolute(home)
            ? path.join(home, ".clew", "config.json")
            : null,
        desktopState: store.file,
      };
    },
    readUI: () => store.ui(),
    setBackgroundNotifications: async (enabled, ...extra) => {
      if (typeof enabled !== "boolean" || extra.length)
        throw Error("invalid_notification_preference");
      const revision = ++notificationPreference;
      if (!enabled) notifications.setEnabled(false);
      try {
        await store.setBackgroundNotifications(enabled);
      } finally {
        if (revision === notificationPreference && !closing)
          notifications.setEnabled(store.ui().backgroundNotifications === true);
      }
    },
    saveUI: async (ui: ShellUI) => {
      await store.saveUI(ui);
      syncWindowCaption?.();
    },
    browserPreviewOpen: (key, scope) => {
      const registered = project(key);
      return browserPreviews.open(
        modelSettingsWindow(),
        workbenchDocument,
        registered.id,
        browserOwnerScope(registered, scope),
      );
    },
    browserControlPause: async (token, paused) => {
      if (typeof paused !== "boolean")
        throw Error("invalid_browser_control_state");
      browserPreviews.control.setPaused(token, paused);
    },
    browserControlStop: async (token) => {
      browserPreviews.stopControl(token);
    },
    browserAnnotation: (id, action, number, payload) =>
      browserPreviews.annotation(
        workbenchDocument,
        id,
        action,
        number,
        payload,
      ),
    browserPreviewNavigate: (id, action, address) =>
      browserPreviews.navigate(workbenchDocument, id, action, address),
    browserPreviewPresent: (id, bounds, escape) => {
      browserPreviews.present(workbenchDocument, id, bounds, escape);
      if (bounds) hideLocalSurface();
    },
    localPagePresent: (projectId, scope, id, bounds) => {
      const owner = modelSettingsWindow();
      const registered = project(projectId);
      const workspace = browserOwnerScope(registered, scope);
      const document = workbenchDocument;
      if (!readyWorkbenchWindow(owner)) return false;
      if (!bounds) {
        if (activeLocalSurface?.id === id) activeLocalSurface = undefined;
        return localPages.hide(owner, document, registered.id, workspace, id);
      }
      if (!localPages.workspaceState(document, registered.id, workspace, id))
        return false;
      browserPreviews.hidePresented(document);
      activeLocalSurface = {
        owner,
        document,
        project: registered.id,
        scope: workspace,
        id,
      };
      return localPages.show(
        owner,
        document,
        registered.id,
        workspace,
        id,
        bounds,
      );
    },
    localPageState: (projectId, scope, id) => {
      const owner = modelSettingsWindow();
      if (!readyWorkbenchWindow(owner)) return null;
      const registered = project(projectId);
      const workspace = browserOwnerScope(registered, scope);
      return (
        localPages.workspaceState(
          workbenchDocument,
          registered.id,
          workspace,
          id,
        ) ?? null
      );
    },
    localPageClose: (projectId, scope, id) => {
      const owner = modelSettingsWindow();
      const registered = project(projectId);
      const workspace = browserOwnerScope(registered, scope);
      const closed = localPages.close(
        owner,
        workbenchDocument,
        registered.id,
        workspace,
        id,
      );
      if (closed && activeLocalSurface?.id === id)
        activeLocalSurface = undefined;
      return closed;
    },
    browserPreviewClose: (id) => browserPreviews.close(workbenchDocument, id),
    terminalOpen: async (key) => {
      const owner = modelSettingsWindow(),
        document = workbenchDocument;
      const p = project(key);
      const releaseProject = projectSessions.beginSession(p.id);
      try {
        const cwd = await realpath(p.path);
        if (
          !(await stat(cwd)).isDirectory() ||
          !sameProject(cwd, p.path) ||
          !sameProject(cwd, project(p.id).path)
        )
          throw Error("terminal_project_unavailable");
        return await localTerminals.open(
          p.id,
          cwd,
          {
            document,
            valid: () =>
              document === workbenchDocument && readyWorkbenchWindow(owner),
            deliver: (event) =>
              owner.webContents.send("cba:terminal-event", event),
          },
          releaseProject,
        );
      } catch (error) {
        releaseProject();
        throw error;
      }
    },
    terminalReady: (id) => localTerminals.ready(workbenchDocument, id),
    terminalConsumed: (id, seq) =>
      localTerminals.consumed(workbenchDocument, id, seq),
    terminalInput: (id, data) =>
      localTerminals.write(workbenchDocument, id, data),
    terminalResize: (id, cols, rows) =>
      localTerminals.resize(workbenchDocument, id, cols, rows),
    terminalClose: (id) => localTerminals.close(workbenchDocument, id),
    desktopDisplayOpenLocalPage: async (connection, request, showing) => {
      const action = desktopDisplays
        .get(text(connection, 128))
        ?.takeLocalPage(request);
      if (!action) return null;
      try {
        const owner = modelSettingsWindow();
        const registered = project(action.project);
        const scope = browserOwnerScope(registered, action.scope);
        if (!readyWorkbenchWindow(owner)) throw Error("local_page_unavailable");
        return localPages.open({
          owner,
          document: workbenchDocument,
          project: registered.id,
          scope,
          snapshotId: action.snapshotId,
          snapshot: action.snapshot,
          preserveVisible: action.presentation !== "show" || showing !== true,
        });
      } catch {
        await action.reply("target_unavailable");
        return null;
      }
    },
    desktopDisplayOpenWeb: async (connection, request) => {
      const id = text(connection, 128);
      const action = desktopDisplays.get(id)?.takeWeb(request);
      if (!action) return null;
      const address = agentOpenAddress(action.url);
      if (!address) {
        await action.reply("browser_target_blocked");
        return null;
      }
      const grant = browserPreviews.control.reserveOpen(
        id,
        action.inputId,
        action.turn,
        address.url,
      );
      if ("problem" in grant) {
        await action.reply(grant.problem);
        return null;
      }
      let result;
      try {
        result = await browserPreviews.openForTask(
          modelSettingsWindow(),
          workbenchDocument,
          address,
          grant,
          action.current,
        );
      } catch {
        if ("release" in grant) grant.release();
      }
      if (result && "problem" in result) {
        await action.reply(result.problem);
        return null;
      }
      if (!result)
        await action.reply(
          grant.signal.aborted ? "browser_stopped" : "client_unavailable",
        );
      return result ?? null;
    },
    workbenchWindowPresentation: () => {
      const owner = modelSettingsWindow();
      return owner.isMinimized()
        ? "minimized"
        : owner.isVisible()
          ? "visible"
          : "hidden";
    },
    claimDesktopDisplay: (id, request) =>
      desktopDisplays.get(text(id, 128))?.claim(request) ?? false,
    acknowledgeDesktopDisplay: (id, request, outcome) =>
      desktopDisplays.get(text(id, 128))?.acknowledge(request, outcome) ??
      false,
  };
  for (const [key, handler] of Object.entries(handlers))
    ipcMain.handle("cba:" + key, (e, ...args) => {
      if (
        (closing && key !== "closeUI") ||
        !win ||
        e.sender !== win.webContents ||
        e.senderFrame !== e.sender.mainFrame ||
        e.senderFrame.url !== viewURL
      )
        throw Error("untrusted_caller");
      return handler(...args);
    });
}
let syncWindowCaption: (() => void) | undefined;

function captionPalette() {
  if (nativeTheme.shouldUseHighContrastColors) {
    return {
      color: systemPreferences.getColor("window"),
      symbolColor: systemPreferences.getColor("window-text"),
    };
  }
  const theme = store.ui().theme;
  const dark =
    theme === "dark" || (theme !== "light" && nativeTheme.shouldUseDarkColors);
  return { color: "#00000000", symbolColor: dark ? "#e6eaf0" : "#1d2026" };
}

function createWindow() {
  const windows = process.platform === "win32";
  const options: Electron.BrowserWindowConstructorOptions = {
    width: 1330,
    height: 870,
    minWidth: 680,
    minHeight: 510,
    show: false,
    title: "Clew Desktop",
    icon: developmentIcon,
    // Keep application menu roles/Alt distinct from the native caption buttons.
    ...(windows ? { autoHideMenuBar: true } : {}),
    backgroundColor: "#191a1c",
    webPreferences: {
      preload: path.join(__dirname, "preload.cjs"),
      sandbox: true,
      contextIsolation: true,
      nodeIntegration: false,
      webviewTag: false,
      webSecurity: true,
      devTools: !app.isPackaged,
    },
  };
  // Accessibility, explicit recovery, or a rejected native overlay start
  // all use the same standard caption. No fallback is attempted after load.
  let candidate: BrowserWindow | undefined;
  let palette: ReturnType<typeof captionPalette> | undefined;
  if (windows && !app.commandLine.hasSwitch("cba-native-titlebar")) {
    try {
      if (!nativeTheme.shouldUseHighContrastColors) {
        const colors = captionPalette();
        candidate = new BrowserWindow({
          ...options,
          titleBarStyle: "hidden",
          titleBarOverlay: colors,
        });
        palette = colors;
      }
    } catch {
      // BrowserWindow has not been shown; retry only its normal constructor.
    }
  }
  const w = (win = candidate ?? new BrowserWindow(options));
  browserPreviews.control.setStatusListener((status) => {
    if (readyWorkbenchWindow(w))
      w.webContents.send("cba:browser-control", status);
  });
  w.on("minimize", () => browserPreviews.hideActiveMarker());
  w.on("hide", () => browserPreviews.hideActiveMarker());
  w.on("restore", () => {
    if (readyWorkbenchWindow(w)) w.webContents.send("cba:workbench-restored");
  });
  const overlay = !!candidate;
  const url = pathToFileURL(html);
  if (overlay) url.searchParams.set("cba-window", "overlay");
  viewURL = url.href;
  if (palette) {
    let current = palette;
    const update = () => {
      if (w.isDestroyed()) return;
      try {
        const next = captionPalette();
        if (
          current.color === next.color &&
          current.symbolColor === next.symbolColor
        )
          return;
        w.setTitleBarOverlay(next);
        current = next;
      } catch {
        // A cosmetic update must not break draft or theme persistence.
      }
    };
    syncWindowCaption = update;
    nativeTheme.on("updated", update);
    w.once("closed", () => {
      nativeTheme.removeListener("updated", update);
      syncWindowCaption = undefined;
    });
  }
  w.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
  w.webContents.on("will-navigate", (event) => event.preventDefault());
  w.webContents.on("did-start-navigation", (event) => {
    if (event.isMainFrame && !event.isSameDocument) {
      const departed = workbenchDocument++;
      for (const [key, pending] of peerWorkspaceApprovals)
        if (pending.document === departed)
          void cancelPeerWorkspaceApproval(key, pending);
      userImageDrafts.clear(departed);
      void localTerminals.drain(departed);
      browserPreviews.drain(departed);
      hideLocalSurface();
      localPages.closeScopes(w, departed);
      cancelProjectFileQuery();
      void mcpHandlers?.cancel();
      void accountHandlers?.cancel();
    }
  });
  w.webContents.on("will-attach-webview", (event) => event.preventDefault());
  w.webContents.on("render-process-gone", () => {
    void shutdown();
  });
  w.once("ready-to-show", () => w.show());
  w.on("close", (e) => {
    if (!canExit) {
      e.preventDefault();
      void shutdown();
    }
  });
  w.on("closed", () => {
    protectedKeyInput = undefined;
    userImageDrafts.clear(workbenchDocument);
    win = null;
    void shutdown();
  });
  // The IPC check still binds to this exact, main-created local URL. The
  // query carries only a presentation mode; it never widens sender trust.
  void (overlay ? w.loadURL(viewURL) : w.loadFile(html)).catch(() => {
    void shutdown();
  });
}
async function waitMcpShutdown(closed: Promise<void> | undefined) {
  if (!closed) return;
  let timer: NodeJS.Timeout | undefined;
  try {
    // EOF is already sent. Give Rust its actual group/HTTP cleanup window;
    // never signal or hard-kill an incompletely reaped diagnostic owner.
    await Promise.race([
      closed,
      new Promise<void>((resolve) => {
        timer = setTimeout(resolve, 4_000);
      }),
    ]);
  } finally {
    clearTimeout(timer);
  }
}

async function shutdown() {
  if (closing) return;
  closing = true;
  // End the transient credential draft before waiting on other shutdown work.
  protectedKeyInput?.dispose();
  cancelProjectFileQuery();
  const mcpClosed = waitMcpShutdown(mcpHandlers?.cancel());
  const accountClosed = waitMcpShutdown(accountHandlers?.cancel());
  notifications.setEnabled(false);
  browserPreviews.drain();
  hideLocalSurface();
  const w = win;
  if (w) localPages.closeScopes(w);
  // Persist the authoritative renderer draft once, before it or its bridge disappears.
  // Do not let a crashed or failed-to-load renderer hold shutdown forever.
  if (
    w &&
    !w.isDestroyed() &&
    !w.webContents.isDestroyed() &&
    !w.webContents.isCrashed() &&
    !w.webContents.isLoadingMainFrame()
  ) {
    await new Promise<void>((resolve) => {
      const token = randomUUID();
      const end = () => {
        if (flushRequest?.token === token) flushRequest = null;
        clearTimeout(t);
        resolve();
      };
      const t = setTimeout(end, 1200);
      flushRequest = { token, done: end };
      try {
        w.webContents.send("cba:before-close", token);
      } catch {
        end();
      }
    });
  }
  await Promise.allSettled([
    mcpClosed,
    accountClosed,
    localTerminals.drain(),
    ...[...sessions.keys()].map(release),
  ]);
  canExit = true;
  app.quit();
}
if (!app.requestSingleInstanceLock()) {
  app.quit();
} else {
  app.on("second-instance", () => {
    if (win) {
      if (win.isMinimized()) win.restore();
      win.show();
      win.focus();
    }
  });
  app.on("before-quit", (e) => {
    if (!canExit) {
      e.preventDefault();
      void shutdown();
    }
  });
  app.on("window-all-closed", () => {
    void shutdown();
  });
  app
    .whenReady()
    .then(async () => {
      if (developmentIcon) app.dock?.setIcon(developmentIcon);
      session.defaultSession.setPermissionRequestHandler((_c, _p, cb) =>
        cb(false),
      );
      session.defaultSession.setPermissionCheckHandler(() => false);
      session.defaultSession.on("will-download", (ev) => ev.preventDefault());
      await store.load();
      // Loading opt-in is state only; it never requests OS permission or
      // reopens a notification. Actual presentation requires a new live fact.
      notifications.setEnabled(store.ui().backgroundNotifications === true);
      routes();
      Menu.setApplicationMenu(
        Menu.buildFromTemplate([
          ...(process.platform === "darwin"
            ? [{ role: "appMenu" as const }]
            : []),
          { role: "editMenu" },
          { role: "windowMenu" },
        ]),
      );
      createWindow();
    })
    .catch((e) => {
      dialog.showErrorBox(
        "Clew Desktop",
        "Unable to start the local workspace: " +
          String(e.message).slice(0, 180),
      );
      app.quit();
    });
}
