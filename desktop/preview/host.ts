/** Browser-only, disposable fixture host. No Electron, filesystem, model or user data. */
import type {
  Body,
  BrowserAnnotationAnchor,
  BrowserAnnotationSelection,
  BrowserPreviewEvent,
  BrowserPreviewRect,
  BrowserPreviewState,
  DesktopAPI,
  DraftImage,
  Entry,
  ImageAttachmentPreview,
  Notice,
  PermissionMode,
  Settings,
  ShellUI,
  WorkingModel,
} from "../src/shared";
import type {
  AnnotationSurfaceAction,
  AnnotationSurfaceState,
} from "../src/main/browser-annotation-editor";
import {
  runBrowserAnnotation,
  type AnnotationLayout,
} from "../src/main/browser-annotation-dom";

const project = {
  id: "cccccccccccccccccccccccccccccccc",
  name: "Clew 界面预览",
  path: "/fixture/clew",
};
const model: WorkingModel = {
  profile: "preview",
  model: "preview",
  name: "预览模型",
  reasoning: { mode: "off" },
  userImages: true,
};
let settings: Settings = {
  diagnostic: "configured",
  profiles: [
    {
      id: "preview",
      model: "preview",
      displayName: model.name,
      credentialStatus: "not_required",
      protocol: "responses",
      reasoningLevels: ["none"],
    },
  ],
  defaultProfile: "preview",
  workingModel: model,
  version: "1",
  permission: "ask",
};
let ui: ShellUI = {
  drafts: {},
  theme: "light",
  followUp: "queue",
  lastView: { projectId: project.id, threadId: "preview-chat" },
};
const frames = new Set<(notice: Notice) => void>();
const browserEvents = new Set<(event: BrowserPreviewEvent) => void>();
const subscribe =
  <T>(listeners: Set<(event: T) => void>) =>
  (fn: (event: T) => void) => {
    listeners.add(fn);
    return () => {
      listeners.delete(fn);
    };
  };
const nothing = () => () => {};
const calls: string[] = [];
let serial = 0,
  sequence = 0,
  sentCount = 0;
let png: string | undefined;
const images = new Map<string, ImageAttachmentPreview>();
const staged = new Map<string, DraftImage>();
const histories = new Map<string, Entry[]>([
  [
    "preview-chat",
    [
      {
        id: "welcome-user",
        kind: "user",
        text: "我们先对齐聊天输入区和右侧网页的批注交互。",
      },
      {
        id: "welcome-assistant",
        kind: "assistant",
        text: "可以在右侧打开网页并添加批注。保存的批注和截图会显示在输入框中，发送后会进入当前对话。",
      },
    ],
  ],
  [
    "preview-other",
    [
      {
        id: "other-assistant",
        kind: "assistant",
        text: "这是第二个示例会话。切换会话可以检查草稿与批注的归属。所有数据仅保存在当前预览页面内。",
      },
    ],
  ],
]);
type Writer = {
  thread: string;
  turn: number;
  timer?: number;
  permission: PermissionMode;
};
const writers = new Map<string, Writer>();
type Browser = {
  id: string;
  state: BrowserPreviewState;
  guest: HTMLIFrameElement;
  surface: HTMLIFrameElement;
  loaded: Promise<void>;
  rect: BrowserPreviewRect | null;
  drafts: BrowserAnnotationSelection[];
  active: boolean;
  hidden: boolean;
  editing?: AnnotationSurfaceState["editing"];
  layout: AnnotationLayout;
  revision: number;
};
const browsers = new Map<string, Browser>();
const snapshot = () =>
  Object.freeze({
    drafts: [...browsers.values()].flatMap((b) =>
      b.drafts.map((d) => structuredClone(d)),
    ),
    editing: [...browsers.values()].some((b) => !!b.editing),
    sent: sentCount,
    calls: [...calls],
    browserIds: [...browsers.keys()],
  });
const log = (name: string) => {
  calls.push(name);
  if (calls.length > 200) calls.shift();
};
const notify = (event: BrowserPreviewEvent) =>
  browserEvents.forEach((fn) => fn(event));
function emit(id: string, event: Body) {
  const writer = writers.get(id);
  const seq = ++sequence;
  frames.forEach((fn) =>
    fn({
      id,
      frame: {
        kind: "event",
        seq,
        event: {
          session: id,
          thread: writer?.thread,
          turn: writer?.turn || 1,
          ...event,
        },
      },
    }),
  );
}
function publish(b: Browser) {
  notify({
    id: b.id,
    kind: "annotation-drafts",
    documentRevision: b.revision,
    drafts: structuredClone(b.drafts),
    active: b.active,
    editing: !!b.editing,
    available: true,
  });
  const value: AnnotationSurfaceState = {
    locale: "zh-Hans",
    theme: ui.theme === "dark" ? "dark" : "light",
    active: b.active,
    hidden: b.hidden,
    drafts: b.drafts,
    layout: b.layout,
    zoom: 1,
    ...(b.editing ? { editing: b.editing } : {}),
  };
  b.surface.style.display =
    b.rect && (b.active || !!b.editing) ? "block" : "none";
  b.surface.contentWindow?.postMessage(
    { channel: "clew-preview-surface-state", value },
    location.origin,
  );
}
/** Adapt the production top-level guest program to a fixture iframe only.
 * This explicitly does NOT simulate or verify isolated-world/top-frame security. */
async function dom(
  b: Browser,
  input: Parameters<typeof runBrowserAnnotation>[1],
) {
  await b.loaded;
  return runBrowserAnnotation(
    {
      executeJavaScriptInIsolatedWorld: async (_world, scripts) => {
        const code = scripts[0].code;
        const guard = "window.top !== window";
        if (!code.includes(guard))
          throw Error("preview_annotation_guard_changed");
        return (
          b.guest.contentWindow as Window & { eval(code: string): unknown }
        ).eval(code.replace(guard, "false"));
      },
    },
    input,
  );
}
const href = (b: Browser) => b.guest.contentWindow!.location.href;
async function layout(b: Browser) {
  const result = await dom(b, { kind: "layout", href: href(b) });
  if (result && typeof result === "object" && "markers" in result)
    b.layout = result;
  publish(b);
}
async function display(b: Browser) {
  await dom(b, {
    kind: "display",
    href: href(b),
    visible: !!b.rect,
    hidden: b.hidden,
  });
  await layout(b);
}
function nextNumber(b: Browser) {
  return Math.max(0, ...b.drafts.map((d) => d.number)) + 1;
}
function selection(
  number: number,
  anchor: BrowserAnnotationAnchor,
): BrowserAnnotationSelection {
  return {
    number,
    anchor,
    draftRevision: String(++serial),
    ...(png
      ? { image: png.split(",")[1] }
      : { imageUnavailable: true as const }),
  };
}
async function cancel(b: Browser) {
  await dom(b, { kind: "clear-candidate", href: href(b) });
  b.editing = undefined;
  await layout(b);
}
async function pick(b: Browser, x: number, y: number, lock: boolean) {
  if (!b.active || b.editing) return;
  const number = nextNumber(b);
  const anchor = await dom(b, {
    kind: "pick",
    href: href(b),
    number,
    x,
    y,
    lock,
  });
  if (lock && anchor && typeof anchor === "object" && "tag" in anchor)
    b.editing = {
      key: String(++serial),
      selection: selection(number, anchor),
      removable: false,
    };
  await layout(b);
}
async function annotation(
  b: Browser,
  action: Parameters<DesktopAPI["browserAnnotation"]>[1],
  number?: number,
  token?: string | { documentRevision: number; draftRevision?: string },
) {
  log(`annotation:${action}`);
  if (action === "start") {
    b.active = true;
    b.hidden = false;
    notify({ id: b.id, kind: "annotation", active: true });
  } else if (action === "stop" || action === "finish") {
    await cancel(b);
    b.active = false;
    notify({ id: b.id, kind: "annotation", active: false });
    if (action === "finish")
      notify({
        id: b.id,
        kind: "annotation-finish",
        documentRevision: b.revision,
      });
  } else if (action === "hide") b.hidden = !b.hidden;
  else if (action === "clear") {
    b.drafts = [];
    b.editing = undefined;
    await dom(b, { kind: "clear" });
  } else if (action === "edit" && number !== undefined) {
    const draft = b.drafts.find((d) => d.number === number);
    if (draft && (await dom(b, { kind: "restore", href: href(b), number })))
      b.editing = {
        key: String(++serial),
        selection: structuredClone(draft),
        removable: true,
      };
  } else if (action === "remove" && number !== undefined) {
    const draft = b.drafts.find((d) => d.number === number);
    if (
      typeof token === "object" &&
      (token.documentRevision !== b.revision ||
        token.draftRevision !== draft?.draftRevision)
    )
      return { ok: false as const, reason: "document_unverified" as const };
    b.drafts = b.drafts.filter((d) => d.number !== number);
    if (b.editing?.selection.number === number) b.editing = undefined;
    await dom(b, { kind: "remove", href: href(b), number });
  } else if ((action === "parent" || action === "child") && b.editing) {
    const anchor = await dom(b, {
      kind: "step",
      href: href(b),
      number: b.editing.selection.number,
      parent: action === "parent",
    });
    if (anchor && typeof anchor === "object" && "tag" in anchor)
      b.editing.selection = { ...b.editing.selection, anchor };
  }
  await display(b);
  return { ok: true as const };
}
async function surfaceAction(b: Browser, action: AnnotationSurfaceAction) {
  if (!action || typeof action !== "object") return;
  if (action.action === "layout") return layout(b);
  if (action.action === "hover" || action.action === "pick") {
    if (!Number.isFinite(action.x) || !Number.isFinite(action.y)) return;
    return pick(b, action.x!, action.y!, action.action === "pick");
  }
  if (action.action === "scroll") {
    b.guest.contentWindow?.scrollBy(action.deltaX || 0, action.deltaY || 0);
    return layout(b);
  }
  if (action.action === "cancel") return cancel(b);
  if (
    action.action === "save" &&
    b.editing &&
    typeof action.note === "string"
  ) {
    const saved = {
      ...b.editing.selection,
      note: action.note.slice(0, 16000),
      draftRevision: String(++serial),
    };
    if (
      await dom(b, {
        kind: "commit",
        href: href(b),
        number: saved.number,
        note: saved.note,
      })
    ) {
      b.drafts = [
        ...b.drafts.filter((d) => d.number !== saved.number),
        saved,
      ].sort((a, c) => a.number - c.number);
      b.editing = undefined;
    }
    return layout(b);
  }
  if (
    [
      "edit",
      "remove",
      "finish",
      "stop",
      "clear",
      "hide",
      "parent",
      "child",
    ].includes(action.action)
  )
    return annotation(
      b,
      action.action as Parameters<DesktopAPI["browserAnnotation"]>[1],
      action.number ?? b.editing?.selection.number,
    );
}
function makeFrame(title: string, source: string, z: number) {
  const frame = document.createElement("iframe");
  frame.title = title;
  frame.src = source;
  Object.assign(frame.style, {
    position: "fixed",
    border: "0",
    display: "none",
    zIndex: String(z),
  });
  document.body.append(frame);
  return frame;
}
async function openBrowser() {
  const id = `preview-browser-${++serial}`;
  const guest = makeFrame("预览示例网页", "/page/", 100);
  const surface = makeFrame("正式批注交互层", "/surface/", 101);
  const loaded = new Promise<void>((resolve) =>
    guest.addEventListener("load", () => resolve(), { once: true }),
  );
  const state: BrowserPreviewState = {
    url: new URL("/page/", location.href).href,
    attempted: new URL("/page/", location.href).href,
    loading: false,
    canBack: false,
    canForward: false,
  };
  const b: Browser = {
    id,
    guest,
    surface,
    loaded,
    state,
    rect: null,
    drafts: [],
    active: false,
    hidden: false,
    layout: { markers: [] },
    revision: 1,
  };
  browsers.set(id, b);
  surface.addEventListener("load", () => publish(b));
  guest.addEventListener("load", () => {
    notify({ id, kind: "state", state });
    publish(b);
  });
  return { id, state };
}
async function prepare(bytes: ArrayBuffer): Promise<DraftImage> {
  const blob = new Blob([bytes], { type: "image/png" });
  const bitmap = await createImageBitmap(blob);
  const preview = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = reject;
    reader.readAsDataURL(blob);
  });
  const ref = {
    id: (++serial).toString(16).padStart(64, "0"),
    mime: "image/png",
    width: bitmap.width,
    height: bitmap.height,
    byte_len: bytes.byteLength,
  };
  bitmap.close();
  const image = { ref, preview, key: `preview-image-${serial}` };
  images.set(ref.id, image);
  staged.set(image.key, image);
  return image;
}
async function captureFixture() {
  try {
    const response = await fetch("/fixtures/page.png");
    if (!response.ok) return;
    const image = await prepare(await response.arrayBuffer());
    png = image.preview;
    staged.delete(image.key);
  } catch {
    /* Missing fixture image is represented explicitly, never fabricated. */
  }
}
const screenshotReady = captureFixture();
async function deliver(
  id: string,
  text: string,
  inputId?: string,
  imageKeys: string[] = [],
  steer = false,
) {
  log(steer ? "steer" : "send");
  const writer = writers.get(id);
  if (!writer) throw Error("preview_session_not_found");
  if (!steer) {
    writer.turn++;
    emit(id, { type: "turn_started" });
  }
  const attachments = imageKeys
    .map((key) => staged.get(key)?.ref)
    .filter((ref): ref is DraftImage["ref"] => !!ref);
  emit(id, {
    type: "input_recorded",
    input_id: inputId,
    content: text,
    ...(attachments.length ? { attachments } : {}),
  });
  histories.get(writer.thread)?.push({
    id: `sent-${++serial}`,
    kind: "user",
    text,
    ...(attachments.length ? { attachments } : {}),
  });
  sentCount++;
  if (writer.timer) clearTimeout(writer.timer);
  emit(id, { type: "model_requested", step: 1 });
  writer.timer = window.setTimeout(() => {
    const content =
      "已收到。这是预览宿主的固定演示回复，可继续检查批注、图片、发送与排队交互。";
    emit(id, { type: "assistant_committed", content, step: 1 });
    emit(id, { type: "turn_completed" });
    histories
      .get(writer.thread)
      ?.push({ id: `reply-${++serial}`, kind: "assistant", text: content });
    writer.timer = undefined;
  }, 2400);
}
const api = {
  projects: async () => [project],
  chooseProject: async () => null,
  readUI: async () => structuredClone(ui),
  saveUI: async (value) => {
    ui = structuredClone(value);
    browsers.forEach(publish);
  },
  language: async () => ({
    preference: "zh-Hans",
    locale: "zh-Hans",
    source: "preference",
    version: "1",
    writable: true,
  }),
  threads: async () => ({
    threads: [
      { id: "preview-chat", title: "聊天与网页批注", updatedAt: 2 },
      { id: "preview-other", title: "另一个示例会话", updatedAt: 1 },
    ],
    nextOffset: null,
  }),
  catalogRevision: async () => ({ catalog: "preview", project: "preview" }),
  archiveState: async () => "active",
  history: async (_project, thread) => ({
    workingModel: model,
    entries: structuredClone(histories.get(thread) || []),
    before: null,
    archiveState: "active",
  }),
  settings: async () => structuredClone(settings),
  usage: async () => ({
    input: "0",
    cached: null,
    cacheWrite: null,
    output: "0",
    requests: "0",
    last: null,
    historyIncomplete: false,
    partialTail: false,
  }),
  setProfile: async () => settings,
  setReasoning: async () => settings,
  setPermission: async (_project, permission) => {
    settings = { ...settings, permission, version: String(++serial) };
    return settings;
  },
  threadPermission: async () => ({
    mode: settings.permission as PermissionMode,
  }),
  sessionPermission: async (id) => ({
    mode: writers.get(id)?.permission || "ask",
    version: 1,
    autoAvailable: true,
  }),
  chooseDraftPermission: async (mode) => ({ mode }),
  setSessionPermission: async (id, mode) => {
    const writer = writers.get(id);
    if (writer) writer.permission = mode;
    return {
      state: { mode, version: ++serial, autoAvailable: true },
      choice: { mode },
    };
  },
  selectModel: async () => ({
    workingModel: model,
    replaced: false,
    problem: null,
    remembered: true,
  }),
  openSession: async (
    _project,
    thread = "preview-chat",
    _profile,
    permission,
  ) => {
    const id = `writer-${thread}`;
    if (!writers.has(id))
      writers.set(id, {
        thread,
        turn: 0,
        permission: permission?.mode || "ask",
      });
    return { id, projectId: project.id, threadId: thread, workingModel: model };
  },
  send: async (id, text, _skills, _permission, inputId, _scope, imageKeys) =>
    deliver(id, text, inputId, imageKeys),
  steer: async (id, _turn, text, _skills, inputId, imageKeys) =>
    deliver(id, text, inputId, imageKeys, true),
  interrupt: async (id) => {
    const writer = writers.get(id);
    if (writer?.timer) clearTimeout(writer.timer);
    emit(id, { type: "turn_cancelled" });
  },
  release: async () => {},
  onFrame: subscribe(frames),
  onBrowserPreview: subscribe(browserEvents),
  browserPreviewOpen: async () => {
    log("browserPreviewOpen");
    return openBrowser();
  },
  browserPreviewPresent: async (id, rect) => {
    const b = browsers.get(id);
    if (!b) return;
    b.rect = rect;
    for (const f of [b.guest, b.surface]) {
      if (rect)
        Object.assign(f.style, {
          left: `${rect.x}px`,
          top: `${rect.y}px`,
          width: `${rect.width}px`,
          height: `${rect.height}px`,
        });
      else f.style.display = "none";
    }
    b.guest.style.display = rect ? "block" : "none";
    await display(b);
  },
  browserPreviewNavigate: async (id, action, address) => {
    const b = browsers.get(id);
    if (!b) return;
    log("browserPreviewNavigate");
    if (
      action === "address" &&
      address &&
      new URL(address, location.href).pathname !== "/page/"
    ) {
      b.state = { ...b.state, attempted: address, problem: "outside" };
      notify({ id, kind: "state", state: b.state });
      return;
    }
    b.state = { ...b.state, problem: undefined };
    notify({ id, kind: "state", state: b.state });
  },
  browserPreviewClose: async (id) => {
    const b = browsers.get(id);
    b?.guest.remove();
    b?.surface.remove();
    browsers.delete(id);
  },
  browserAnnotation: async (id, action, number, token) => {
    const b = browsers.get(id);
    return b
      ? annotation(b, action, number, token)
      : { ok: false, reason: "not_presented" };
  },
  prepareImage: async (_scope, bytes) => prepare(bytes),
  pickImages: async () => {
    await screenshotReady;
    if (!png) return [];
    const response = await fetch("/fixtures/page.png");
    return [await prepare(await response.arrayBuffer())];
  },
  attachmentThumbnail: async (_project, _thread, ref) => {
    const image = images.get(ref);
    if (!image) throw Error("preview_image_missing");
    return image;
  },
  attachmentPreview: async (_project, _thread, ref) => {
    const image = images.get(ref);
    if (!image) throw Error("preview_image_missing");
    return image;
  },
  reattachImage: async (_scope, ref) => {
    const image = images.get(ref);
    if (!image) throw Error("preview_image_missing");
    const value = { ...image, key: `preview-image-${++serial}` };
    staged.set(value.key, value);
    return value;
  },
  releaseImages: async (keys) => {
    keys.forEach((key) => staged.delete(key));
  },
  childAgents: async () => ({ items: [], truncated: false }),
  collaborationView: async () => ({
    items: [],
    truncated: false,
    authority: "read_only_snapshot",
  }),
  peerInbox: async () => ({ items: [], hasMore: false }),
  fileCandidates: async () => ({ status: "empty", items: [] }),
  projectFileCandidates: async () => ({ status: "empty", items: [] }),
  messageActions: async () => [],
  skills: async () => ({
    items: [],
    complete: true,
    diagnosticCount: 0,
    version: "1",
  }),
  pluginsSettings: async () => ({ version: "1", items: [] }),
  mcpSettings: async () => ({ version: "1", servers: [] }),
  mcpRuntimeStatus: async () => ({ state: "inactive" }),
  reviewFiles: async () => ({ kind: "not-repo", files: [], truncated: false }),
  workbenchWindowPresentation: async () => "visible",
  setBackgroundNotifications: async () => {},
  onBeforeClose: nothing,
  onBrowserControl: nothing,
  onTerminal: nothing,
  onLocalPage: nothing,
  onDesktopDisplay: nothing,
  onWorkbenchRestored: nothing,
  onNotificationOpen: nothing,
  onProtectedKeyTab: nothing,
} satisfies Partial<DesktopAPI>;

// Unsupported operations fail explicitly; no implicit success or native bridge.
window.clew = new Proxy(api, {
  get(target, property) {
    if (property in target) return Reflect.get(target, property);
    return async () => {
      log(`unsupported:${String(property)}`);
      throw Error(`preview_operation_unavailable:${String(property)}`);
    };
  },
}) as unknown as DesktopAPI;

async function seed() {
  await screenshotReady;
  const b = [...browsers.values()].find((item) => item.rect);
  if (!b) return false;
  await b.loaded;
  await annotation(b, "clear");
  await annotation(b, "start");
  const elements = [
    ...b.guest.contentDocument!.querySelectorAll("#count, #secondary"),
  ];
  for (const [index, element] of elements.entries()) {
    const rect = element.getBoundingClientRect();
    await pick(b, rect.left + rect.width / 2, rect.top + rect.height / 2, true);
    if (b.editing)
      await surfaceAction(b, {
        action: "save",
        note: index
          ? "增加一些留白，让信息层级更清楚。"
          : "按钮增加一点圆角，主操作更突出一些。",
      });
  }
  return b.drafts.length > 0;
}
async function sent() {
  if (!(await seed())) return false;
  setInput(
    document.querySelector<HTMLTextAreaElement>(
      '[data-testid="composer-input"]',
    )!,
    "请按这些批注调整界面。",
  );
  await new Promise((resolve) => setTimeout(resolve, 100));
  document.querySelector<HTMLButtonElement>('[data-testid="send"]')?.click();
  return true;
}
async function waitFor<T>(read: () => T | undefined | null): Promise<T> {
  for (let attempt = 0; attempt < 200; attempt++) {
    const value = read();
    if (value) return value;
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  throw Error("preview_ui_initialization_timeout");
}
function setInput(
  input: HTMLInputElement | HTMLTextAreaElement,
  value: string,
) {
  const prototype =
    input instanceof HTMLTextAreaElement
      ? HTMLTextAreaElement.prototype
      : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}
async function initialize() {
  const toggle = await waitFor(() =>
    document.querySelector<HTMLButtonElement>(
      '[data-testid="right-workspace-toggle"]',
    ),
  );
  toggle.click();
  const input = await waitFor(() =>
    document.querySelector<HTMLInputElement>(
      '[data-testid="workspace-home-input"]',
    ),
  );
  setInput(input, new URL("/page/", location.href).href);
  await new Promise((resolve) => setTimeout(resolve, 100));
  input.closest("form")!.requestSubmit();
  await waitFor(() => [...browsers.values()].find((b) => b.rect));
  window.parent.postMessage({ channel: "clew-preview-ready" }, location.origin);
}
const control = {
  reset: () => location.reload(),
  seed,
  sent,
  theme: (value: "light" | "dark" = ui.theme === "dark" ? "light" : "dark") => {
    ui.theme = value;
    document.documentElement.dataset.theme = value;
    document.documentElement.style.colorScheme = value;
    browsers.forEach(publish);
  },
  get state() {
    return snapshot();
  },
};
Object.defineProperty(window, "CLEW_PREVIEW_HOST", {
  value: control,
  writable: false,
});
window.addEventListener("message", (event) => {
  if (
    event.origin !== location.origin ||
    !event.data ||
    typeof event.data !== "object"
  )
    return;
  const b = [...browsers.values()].find(
    (item) => item.surface.contentWindow === event.source,
  );
  if (b && event.data.channel === "clew-preview-surface-ready") {
    publish(b);
    return;
  }
  if (b && event.data.channel === "clew-preview-surface-action") {
    void surfaceAction(b, event.data.value).catch(console.error);
    return;
  }
  if (
    event.source !== window.parent ||
    event.data.channel !== "clew-preview-control"
  )
    return;
  const action = event.data.action;
  if (action === "reset") control.reset();
  else if (action === "seed") void seed();
  else if (action === "sent") void sent();
  else if (action === "theme")
    control.theme(
      event.data.value === "light" || event.data.value === "dark"
        ? event.data.value
        : undefined,
    );
});
void initialize().catch((error) => {
  window.parent.postMessage(
    { channel: "clew-preview-status", text: String(error) },
    location.origin,
  );
  console.error(error);
});
