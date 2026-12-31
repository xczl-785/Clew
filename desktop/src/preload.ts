import { contextBridge, ipcRenderer } from "electron";
import type {
  BrowserControlStatus,
  BrowserPreviewEvent,
  DesktopDisplayNotice,
  DesktopAPI,
  Notice,
  TerminalEvent,
} from "./shared.ts";
import { checkedLastView } from "./continuity.ts";
const call = (name: string, ...args: unknown[]) =>
  ipcRenderer.invoke("cba:" + name, ...args);
const api: DesktopAPI = {
  pickImages: (...args) => call("pickImages", ...args),
  prepareImage: (...args) => call("prepareImage", ...args),
  attachmentPreview: (...args) => call("attachmentPreview", ...args),
  attachmentThumbnail: (...args) => call("attachmentThumbnail", ...args),
  reattachImage: (...args) => call("reattachImage", ...args),
  releaseImages: (...args) => call("releaseImages", ...args),
  browserPreviewOpen: (...args) => call("browserPreviewOpen", ...args),
  browserPreviewNavigate: (...args) => call("browserPreviewNavigate", ...args),
  browserAnnotation: (...args) => call("browserAnnotation", ...args),
  browserPreviewPresent: (...args) => call("browserPreviewPresent", ...args),
  browserPreviewClose: (id) => call("browserPreviewClose", id),
  localPagePresent: (...args) => call("localPagePresent", ...args),
  localPageClose: (...args) => call("localPageClose", ...args),
  localPageState: (...args) => call("localPageState", ...args),
  onLocalPage: (fn) => {
    const listener = (
      _: Electron.IpcRendererEvent,
      value: Parameters<typeof fn>[0],
    ) => fn(value);
    ipcRenderer.on("cba:local-page", listener);
    return () => ipcRenderer.removeListener("cba:local-page", listener);
  },
  browserControlStop: (token) => call("browserControlStop", token),
  browserControlPause: (token, paused) =>
    call("browserControlPause", token, paused),
  onBrowserControl: (fn) => {
    const listener = (
      _: Electron.IpcRendererEvent,
      value: BrowserControlStatus | null,
    ) => fn(value);
    ipcRenderer.on("cba:browser-control", listener);
    return () => ipcRenderer.off("cba:browser-control", listener);
  },
  onBrowserPreview: (fn) => {
    const listener = (
      _event: Electron.IpcRendererEvent,
      value: BrowserPreviewEvent,
    ) => fn(value);
    ipcRenderer.on("cba:browser-preview-event", listener);
    return () => ipcRenderer.off("cba:browser-preview-event", listener);
  },
  terminalOpen: (project) => call("terminalOpen", project),
  terminalReady: (id) => call("terminalReady", id),
  terminalConsumed: (id, seq) => call("terminalConsumed", id, seq),
  terminalInput: (id, data) => call("terminalInput", id, data),
  terminalResize: (id, cols, rows) => call("terminalResize", id, cols, rows),
  terminalClose: (id) => call("terminalClose", id),
  onTerminal: (fn) => {
    const listener = (
      _event: Electron.IpcRendererEvent,
      value: TerminalEvent,
    ) => fn(value);
    ipcRenderer.on("cba:terminal-event", listener);
    return () => ipcRenderer.off("cba:terminal-event", listener);
  },
  openWebLink: (...a) => call("openWebLink", ...a),
  projects: () => call("projects"),
  catalogRevision: (...a) => call("catalogRevision", ...a),
  chooseProject: () => call("chooseProject"),
  removeProject: (...a) => call("removeProject", ...a),
  threads: (...a) => call("threads", ...a),
  archiveState: (...a) => call("archiveState", ...a),
  archiveCatalog: (...a) => call("archiveCatalog", ...a),
  archiveThread: (...a) => call("archiveThread", ...a),
  searchThreads: (...a) => call("searchThreads", ...a),
  deleteArchivedThread: (...a) => call("deleteArchivedThread", ...a),
  language: () => call("language"),
  projectMemory: (key, request) => call("projectMemory", key, request),
  verification: (...a) => call("verification", ...a),
  hooks: (...a) => call("hooks", ...a),

  policySnapshot: () => call("policySnapshot"),
  readPolicyFile: (name) => call("readPolicyFile", name),
  savePolicyFile: (name, revision, content) =>
    call("savePolicyFile", name, revision, content),
  setPolicyRule: (id, enabled) => call("setPolicyRule", id, enabled),
  removePolicyRule: (id) => call("removePolicyRule", id),
  globalRules: () => call("globalRules"),
  saveGlobalRules: (version, content) =>
    call("saveGlobalRules", version, content),
  setLanguage: (...a) => call("setLanguage", ...a),
  restoreThread: (...a) => call("restoreThread", ...a),
  history: (...a) => call("history", ...a),
  queuedSteerReceipt: (...a) => call("queuedSteerReceipt", ...a),
  usage: (...a) => call("usage", ...a),
  skills: (...a) => call("skills", ...a),
  collaborationView: (...a) => call("collaborationView", ...a),
  setSkillEnabled: (...a) => call("setSkillEnabled", ...a),
  refreshSessionSkills: (...a) => call("refreshSessionSkills", ...a),
  mcpPublishedTools: (...a) => call("mcpPublishedTools", ...a),
  childAgents: (...a) => call("childAgents", ...a),
  childHistory: (...a) => call("childHistory", ...a),
  chooseReference: (...a) => call("chooseReference", ...a),
  fileCandidates: (...a) => call("fileCandidates", ...a),
  projectFileCandidates: (...a) => call("projectFileCandidates", ...a),
  messageActions: (...a) => call("messageActions", ...a),
  editInputDraft: (...a) => call("editInputDraft", ...a),
  editInputReceipt: (...a) => call("editInputReceipt", ...a),
  editInputCommit: (...a) => call("editInputCommit", ...a),
  rewind: (...a) => call("rewind", ...a),
  forkChoices: (...a) => call("forkChoices", ...a),
  forkThread: (...a) => call("forkThread", ...a),
  worktree: (...a) => call("worktree", ...a),
  renameThread: (...a) => call("renameThread", ...a),
  setPermission: (...a) => call("setPermission", ...a),
  setReasoning: (...a) => call("setReasoning", ...a),
  pluginsCatalogList: (...a) => call("pluginsCatalogList", ...a),
  pluginsCatalogAdd: (...a) => call("pluginsCatalogAdd", ...a),
  pluginsCatalogRefresh: (...a) => call("pluginsCatalogRefresh", ...a),
  pluginsCatalogRemove: (...a) => call("pluginsCatalogRemove", ...a),
  pluginsCatalogSelect: (...a) => call("pluginsCatalogSelect", ...a),
  pluginsExternalPreview: (...a) => call("pluginsExternalPreview", ...a),
  pluginsExternalUpdateStatus: (...a) =>
    call("pluginsExternalUpdateStatus", ...a),
  pluginsExternalChoose: (...a) => call("pluginsExternalChoose", ...a),
  pluginsExternalInstall: (...a) => call("pluginsExternalInstall", ...a),
  pluginsExternalAuth: (...a) => call("pluginsExternalAuth", ...a),
  pluginsExternalKeyMount: (...a) => call("pluginsExternalKeyMount", ...a),
  pluginsExternalOAuthStart: (...a) => call("pluginsExternalOAuthStart", ...a),
  pluginsExternalOAuthCancel: (...a) =>
    call("pluginsExternalOAuthCancel", ...a),
  pluginsExternalProbe: (...a) => call("pluginsExternalProbe", ...a),
  pluginsExternalSetTools: (...a) => call("pluginsExternalSetTools", ...a),
  pluginsPortableExport: (...a) => call("pluginsPortableExport", ...a),
  pluginsPortablePreview: (...a) => call("pluginsPortablePreview", ...a),
  pluginsPortableImport: (...a) => call("pluginsPortableImport", ...a),
  pluginsSettings: (...a) => call("pluginsSettings", ...a),
  pluginsWrite: (...a) => call("pluginsWrite", ...a),
  pluginsCheck: (...a) => call("pluginsCheck", ...a),
  pluginsOAuthStart: (...a) => call("pluginsOAuthStart", ...a),
  pluginsOAuthCancel: (...a) => call("pluginsOAuthCancel", ...a),
  onGithubLoginProgress: (fn) => {
    const listener = (
      _: Electron.IpcRendererEvent,
      value: Parameters<typeof fn>[0],
    ) => fn(value);
    ipcRenderer.on("cba:github-login-progress", listener);
    return () => {
      ipcRenderer.off("cba:github-login-progress", listener);
    };
  },
  pluginsGhStatus: (...a) => call("pluginsGhStatus", ...a),
  pluginProtectedKeyMount: (...a) => call("pluginProtectedKeyMount", ...a),
  mcpSettings: (...a) => call("mcpSettings", ...a),
  mcpRuntimeStatus: (...a) => call("mcpRuntimeStatus", ...a),
  mcpWrite: (...a) => call("mcpWrite", ...a),
  mcpCheck: (...a) => call("mcpCheck", ...a),
  mcpLogin: (...a) => call("mcpLogin", ...a),
  mcpLogout: (...a) => call("mcpLogout", ...a),
  mcpCancelLogin: (...a) => call("mcpCancelLogin", ...a),
  modelSettings: (...a) => call("modelSettings", ...a),
  chatgptLogin: (...a) => call("chatgptLogin", ...a),
  cancelChatgptLogin: (...a) => call("cancelChatgptLogin", ...a),
  saveModelService: (...a) => call("saveModelService", ...a),
  modelServiceAction: (...a) => call("modelServiceAction", ...a),
  modelProfileAction: (...a) => call("modelProfileAction", ...a),
  probeModelSetup: (...a) => call("probeModelSetup", ...a),
  protectedKeyMount: (...a) => call("protectedKeyMount", ...a),
  protectedKeyPosition: (...a) => call("protectedKeyPosition", ...a),
  protectedKeyClear: (...a) => call("protectedKeyClear", ...a),
  protectedKeyUnmount: (...a) => call("protectedKeyUnmount", ...a),
  protectedKeyStatus: (...a) => call("protectedKeyStatus", ...a),
  protectedKeyFocus: (...a) => call("protectedKeyFocus", ...a),
  protectedKeyTheme: (...a) => call("protectedKeyTheme", ...a),
  onProtectedKeyTab: (listener) => {
    const handler = (_event: Electron.IpcRendererEvent, value: unknown) => {
      if (
        typeof value === "object" &&
        value !== null &&
        "fieldId" in value &&
        "backward" in value &&
        typeof value.fieldId === "string" &&
        typeof value.backward === "boolean"
      )
        listener({ fieldId: value.fieldId, backward: value.backward });
    };
    ipcRenderer.on("cba:protectedKeyTab", handler);
    return () => ipcRenderer.off("cba:protectedKeyTab", handler);
  },
  saveModelSetup: (...a) => call("saveModelSetup", ...a),
  probeModel: (...a) => call("probeModel", ...a),
  restoreModelConfig: (...a) => call("restoreModelConfig", ...a),
  settings: (...a) => call("settings", ...a),
  setProfile: (...a) => call("setProfile", ...a),
  openSession: (...a) => call("openSession", ...a),
  threadPermission: (...a) => call("threadPermission", ...a),
  sessionPermission: (...a) => call("sessionPermission", ...a),
  chooseDraftPermission: (...a) => call("chooseDraftPermission", ...a),
  setSessionPermission: (...a) => call("setSessionPermission", ...a),
  selectModel: (...a) => call("selectModel", ...a),
  send: (...a) => call("send", ...a),
  steer: (...a) => call("steer", ...a),
  resumeCommandCompletion: (...a) => call("resumeCommandCompletion", ...a),
  resumeCollaborationResult: (...a) => call("resumeCollaborationResult", ...a),
  peerInbox: (...a) => call("peerInbox", ...a),
  peerThreadTarget: (...a) => call("peerThreadTarget", ...a),
  approvePeerWorkspace: (...a) => call("approvePeerWorkspace", ...a),
  claimPeerThread: (...a) => call("claimPeerThread", ...a),
  compact: (...a) => call("compact", ...a),
  interrupt: (...a) => call("interrupt", ...a),
  approve: (...a) => call("approve", ...a),
  release: (...a) => call("release", ...a),
  reviewFiles: (...a) => call("reviewFiles", ...a),
  reviewPatch: (...a) => call("reviewPatch", ...a),
  openReviewFile: (...a) => call("openReviewFile", ...a),
  desktopDisplayOpenLocalPage: (...args) =>
    call("desktopDisplayOpenLocalPage", ...args),
  desktopDisplayOpenWeb: (connection, request) =>
    call("desktopDisplayOpenWeb", connection, request),
  onDesktopDisplay: (listener) => {
    const handle = (
      _: Electron.IpcRendererEvent,
      notice: DesktopDisplayNotice,
    ) => listener(notice);
    ipcRenderer.on("cba:desktop-display", handle);
    return () => ipcRenderer.off("cba:desktop-display", handle);
  },
  workbenchWindowPresentation: () => call("workbenchWindowPresentation"),
  onWorkbenchRestored: (listener) => {
    const handle = () => listener();
    ipcRenderer.on("cba:workbench-restored", handle);
    return () => ipcRenderer.off("cba:workbench-restored", handle);
  },
  claimDesktopDisplay: (...a) => call("claimDesktopDisplay", ...a),
  acknowledgeDesktopDisplay: (...a) => call("acknowledgeDesktopDisplay", ...a),
  workspaceFilesList: (...a) => call("workspaceFilesList", ...a),
  workspaceFilesSearch: (...a) => call("workspaceFilesSearch", ...a),
  workspaceFilesPreview: (...a) => call("workspaceFilesPreview", ...a),
  workspaceFilesReveal: (...a) => call("workspaceFilesReveal", ...a),
  desktopSources: () => call("desktopSources"),
  readUI: () => call("readUI"),
  saveUI: (s) => call("saveUI", s),
  setBackgroundNotifications: (enabled) =>
    call("setBackgroundNotifications", enabled),
  onNotificationOpen: (listener) => {
    const handler = (_event: Electron.IpcRendererEvent, value: unknown) => {
      const target = checkedLastView(value);
      if (target?.threadId)
        listener({ projectId: target.projectId, threadId: target.threadId });
    };
    ipcRenderer.on("cba:notification-open", handler);
    return () => ipcRenderer.off("cba:notification-open", handler);
  },
  onBeforeClose: (fn) => {
    const handler = (_: Electron.IpcRendererEvent, token: string) => {
      let v = null;
      try {
        v = fn();
      } catch {}
      void call("closeUI", token, v).catch(() => {});
    };
    ipcRenderer.on("cba:before-close", handler);
    return () => {
      ipcRenderer.off("cba:before-close", handler);
    };
  },
  onFrame: (fn) => {
    const listen = (_: Electron.IpcRendererEvent, notice: Notice) => fn(notice);
    ipcRenderer.on("cba:frame", listen);
    return () => {
      ipcRenderer.off("cba:frame", listen);
    };
  },
};
contextBridge.exposeInMainWorld("clew", Object.freeze(api));
