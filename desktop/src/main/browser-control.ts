import { randomUUID } from "node:crypto";
import {
  type DesktopTaskSource,
  type DesktopTaskTurn,
  desktopTaskTurnOf,
} from "./desktop-task-source.ts";
import type { BrowserControlStatus, PublicFrame } from "../shared";
import {
  type BrowserControlAction,
  runBrowserProgram,
} from "./browser-control-dom.ts";

export type CaptureRefusal =
  | "address_policy"
  | "private_traffic"
  | "document_revision_mismatch"
  | "navigation_in_progress"
  | "document_response_mismatch"
  | "non_html_or_unverified_document"
  | "document_unavailable"
  | "viewport_bounds_exceeded"
  | "viewport_unavailable";
export type BrowserTarget = {
  tab: string;
  project: string;
  scope: string;
  origin: string;
  zone: "local" | "public";
  label: string;
  contents: Electron.WebContents;
  current: () => boolean;
  visible: () => boolean;
  navigatePublic: (raw: unknown) => Promise<boolean>;
  ordinaryPublicDocument?: () => string | undefined;
  loadReadingDocument: (
    current: () => boolean,
    started: () => void,
    destination?: string,
  ) => Promise<ReplyValue>;
  captureSource: (task: DesktopTaskSource) => boolean;
  captureCurrent: () => CaptureRefusal | null;
  captureViewport: (current: () => boolean) => Promise<ReplyValue>;
};
type Binding = {
  task: DesktopTaskSource;
  stopToken: string;
  stopped: boolean;
  startedNavigations: number;
  targets: BrowserTarget[];
  lastTarget?: string;
  lastRequest: number;
  nextReference: number;
};
type Lease = {
  target: BrowserTarget;
  token: string;
  binding: Binding;
  changed: number;
  busy: boolean;
  paused?: boolean;
  navigating?: boolean;
  needsObservation?: boolean;
  point?: { x: number; y: number };
  cancelPending?: () => void;
  cancelVisualDelay?: () => void;
};
export type OriginPin = { origin: string; current: () => boolean };

export type TaskOpen = {
  originPin: OriginPin;
  task: DesktopTaskSource;
  project: string;
  scope: string;
  signal: AbortSignal;
  current: () => boolean;
  present: (tab: string) => void;
  newNavigationProblem: () => NewNavigationProblem | undefined;
  dispatch: () => boolean;
  ready: (target: BrowserTarget) => void;
  release: () => void;
};
export type LoadingTaskTab = Pick<
  TaskOpen,
  "project" | "scope" | "signal" | "current"
> & { loadingTab: string };

type OpenProblem =
  "browser_route_unmatched" | "browser_stopped" | "client_unavailable";

type NewNavigationProblem = "client_unavailable" | "browser_open_limit";
const MAX_TASK_NEW_NAVIGATIONS = 4;
// UUIDs and origin-only labels stay within Rust's 12 KiB reply budget.
const TAB_PAGE_SIZE = 32;

type OpenState = {
  binding: Binding;
  url: string;
  controller: AbortController;
  tab?: string;
  dispatched: boolean;
};
type ReplyValue = { status: string; [key: string]: unknown };
type Reply = (
  id: number,
  outcome: ReplyValue,
  capturePng?: string,
) => Promise<unknown>;

const SAFE_STRING = (x: unknown): x is string =>
  typeof x === "string" && x.length > 0 && x.length <= 256;
type RequestedAction =
  | { action: "list"; offset?: number }
  | { action: "navigate"; tab: string; url: string }
  | (BrowserControlAction & { tab?: string });
function parsedAction(raw: unknown): RequestedAction | undefined {
  if (!raw || typeof raw !== "object" || !("action" in raw)) return;
  const keys = Object.keys(raw);
  const positiveRef = (x: unknown): x is number =>
    typeof x === "number" && Number.isSafeInteger(x) && x > 0;
  if (raw.action === "list") {
    if (keys.length === 1) return { action: "list" };
    if (
      keys.length === 2 &&
      "offset" in raw &&
      typeof raw.offset === "number" &&
      Number.isInteger(raw.offset) &&
      raw.offset >= 0 &&
      raw.offset <= 0xffffffff
    )
      return { action: "list", offset: raw.offset };
    return;
  }
  if (
    (raw.action === "refresh" || raw.action === "screenshot") &&
    keys.length === 1
  )
    return raw.action === "refresh"
      ? { action: "refresh" }
      : { action: "screenshot" };
  if (raw.action === "navigate") {
    if (
      keys.length === 3 &&
      "tab" in raw &&
      SAFE_STRING(raw.tab) &&
      "url" in raw &&
      typeof raw.url === "string" &&
      raw.url.length > 0 &&
      raw.url.length <= 2048
    )
      return { action: "navigate", tab: raw.tab, url: raw.url };
    return;
  }
  if (raw.action === "observe") {
    if (keys.length === 1) return { action: "observe" };
    if (keys.length === 2 && "tab" in raw && SAFE_STRING(raw.tab))
      return { action: "observe", tab: raw.tab };
    return;
  }
  if (
    raw.action === "click" &&
    keys.length === 2 &&
    "reference" in raw &&
    positiveRef(raw.reference)
  )
    return { action: "click", reference: raw.reference };
  if (
    raw.action === "type" &&
    keys.length === 3 &&
    "reference" in raw &&
    positiveRef(raw.reference) &&
    "text" in raw &&
    typeof raw.text === "string" &&
    raw.text.length > 0 &&
    Buffer.byteLength(raw.text, "utf8") <= 1024 &&
    !/\p{Cc}/u.test(raw.text)
  )
    return { action: "type", reference: raw.reference, text: raw.text };
  if (keys.length === 3 && "reference" in raw && positiveRef(raw.reference)) {
    if (
      raw.action === "set_range" &&
      "value" in raw &&
      typeof raw.value === "number" &&
      Number.isFinite(raw.value)
    )
      return {
        action: "set_range",
        reference: raw.reference,
        value: raw.value,
      };
    if (
      raw.action === "select_option" &&
      "index" in raw &&
      typeof raw.index === "number" &&
      Number.isInteger(raw.index) &&
      raw.index >= 0 &&
      raw.index < 12
    )
      return {
        action: "select_option",
        reference: raw.reference,
        index: raw.index,
      };
  }
  if (
    raw.action === "canvas_wheel" &&
    keys.length === 5 &&
    "reference" in raw &&
    positiveRef(raw.reference) &&
    "x" in raw &&
    typeof raw.x === "number" &&
    raw.x >= 0 &&
    raw.x < 1 &&
    "y" in raw &&
    typeof raw.y === "number" &&
    raw.y >= 0 &&
    raw.y < 1 &&
    "delta_y" in raw &&
    typeof raw.delta_y === "number" &&
    Number.isInteger(raw.delta_y) &&
    raw.delta_y !== 0 &&
    Math.abs(raw.delta_y) <= 600
  )
    return {
      action: "canvas_wheel",
      reference: raw.reference,
      x: raw.x,
      y: raw.y,
      delta_y: raw.delta_y,
    };
  if (
    raw.action === "scroll" &&
    keys.length === 2 &&
    "direction" in raw &&
    (raw.direction === "up" || raw.direction === "down")
  )
    return { action: "scroll", direction: raw.direction };
}
function originOf(url: string) {
  try {
    return new URL(url).origin;
  } catch {
    return undefined;
  }
}

export class BrowserControl {
  private bindings = new Map<string, Binding>();
  private lease: Lease | undefined;
  private opening: OpenState | undefined;
  private annotationScope?: string;
  private refreshing: Lease | undefined;
  private notify?: (state: BrowserControlStatus | null) => void;

  private readonly locale: () => string;

  constructor(locale = () => "zh-CN") {
    this.locale = locale;
  }

  setStatusListener(listener: (state: BrowserControlStatus | null) => void) {
    this.notify = listener;
  }

  private publish(lease: Lease, phase: BrowserControlStatus["phase"]) {
    if (this.lease !== lease) return;
    this.notify?.({
      connection: lease.binding.task.connection,
      scope: lease.binding.task.workspaceScope,
      tab: lease.target.tab,
      stopToken: lease.binding.stopToken,
      origin: lease.target.origin,
      phase: lease.paused ? "paused" : phase,
    });
  }

  beginTurn(task: DesktopTaskSource, targets: BrowserTarget[]) {
    const { connection, project, workspaceScope: scope } = task;
    if (!task.active || this.bindings.has(connection)) return false;
    const clipped = targets.filter(
      (target) => target.project === project && target.scope === scope,
    );
    const binding: Binding = {
      task,
      stopToken: randomUUID(),
      stopped: false,
      startedNavigations: 0,
      targets: clipped,
      lastRequest: 0,
      nextReference: 1,
    };
    this.bindings.set(connection, binding);
    return true;
  }

  private matchTurn(
    binding: Binding | undefined,
    inputId: unknown,
    turn: DesktopTaskTurn | undefined,
  ) {
    return binding?.task.accept(inputId, turn) ? binding : undefined;
  }

  canOperate(
    connection: string,
    inputId: unknown,
    turn: DesktopTaskTurn,
    tab: string,
  ) {
    const binding = this.matchTurn(
      this.bindings.get(connection),
      inputId,
      turn,
    );
    return (
      !!binding &&
      !binding.stopped &&
      this.lease?.paused !== true &&
      binding.targets.some((t) => t.tab === tab && this.current(t))
    );
  }
  documentChanged(tab: string, continueLease = false) {
    const lease = this.lease;
    if (lease?.target.tab === tab) {
      if (continueLease) {
        lease.navigating = true;
        lease.needsObservation = true;
        lease.changed++;
        lease.cancelVisualDelay?.();
        this.clear(lease, "clear");
        return;
      }
      this.lease = undefined;
      lease.cancelVisualDelay?.();
      this.clear(lease, "invalidate");
      if (!this.opening && !this.refreshing) this.notify?.(null);
    }
  }
  replaceDocument(target: BrowserTarget) {
    for (const binding of this.bindings.values()) {
      const at = binding.targets.findIndex(
        (t) =>
          t.tab === target.tab &&
          t.origin === target.origin &&
          t.contents === target.contents &&
          t.project === target.project &&
          t.scope === target.scope,
      );
      if (at >= 0) binding.targets[at] = target;
    }
    const lease = this.lease;
    if (
      lease?.navigating &&
      lease.target.tab === target.tab &&
      lease.target.contents === target.contents &&
      lease.target.origin === target.origin &&
      lease.target.project === target.project &&
      lease.target.scope === target.scope
    ) {
      lease.target = target;
      lease.navigating = false;
      this.show(lease, "running");
    }
  }

  beginAnnotation(scope: string) {
    if (this.opening || this.annotationScope) return false;
    this.annotationScope = scope;
    const lease = this.lease;
    if (lease?.binding.task.workspaceScope === scope && !lease.paused) {
      // Trusted interaction has exclusive pointer use. Also invalidate old
      // refs and resolve any not-yet-issued action through the existing pause.
      lease.changed++;
      lease.paused = true;
      lease.needsObservation = true;
      this.clear(lease, "pause");
      lease.cancelPending?.();
      this.publish(lease, "running");
    }
    return true;
  }

  endAnnotation(scope: string) {
    if (this.annotationScope === scope) this.annotationScope = undefined;
    // Paused stays paused; only the user explicitly returns control.
  }

  reserveOpen(
    connection: string,
    inputId: unknown,
    turn: DesktopTaskTurn,
    address: URL,
  ): TaskOpen | LoadingTaskTab | { problem: OpenProblem } {
    const binding = this.matchTurn(
      this.bindings.get(connection),
      inputId,
      turn,
    );
    if (!binding) return { problem: "browser_route_unmatched" };
    if (binding.stopped) return { problem: "browser_stopped" };
    if (
      this.lease?.paused ||
      this.annotationScope === binding.task.workspaceScope
    )
      return { problem: "client_unavailable" };
    const opening = this.opening;
    const url = address.href;
    if (
      opening?.binding === binding &&
      opening.dispatched &&
      opening.url === url &&
      opening.tab &&
      !opening.controller.signal.aborted
    ) {
      // A second request for this exact in-flight tab can read back its
      // existing loading instance. It cannot launch or release navigation.
      return {
        loadingTab: opening.tab,
        project: binding.task.project,
        scope: binding.task.workspaceScope,
        signal: opening.controller.signal,
        current: () =>
          this.bindings.get(connection) === binding &&
          binding.task.active &&
          !binding.stopped &&
          !opening.controller.signal.aborted,
      };
    }
    if (
      opening ||
      this.refreshing ||
      (this.lease && (this.lease.binding !== binding || this.lease.busy))
    )
      return { problem: "client_unavailable" } as const;
    const operation: OpenState = {
      binding,
      url,
      controller: new AbortController(),
      dispatched: false,
    };
    this.opening = operation;
    const current = () =>
      this.opening === operation &&
      this.bindings.get(connection) === binding &&
      binding.task.active &&
      !binding.stopped &&
      !operation.controller.signal.aborted;
    // The same exclusive slot guards admission before native Guest allocation
    // and the one actual navigation dispatch. Reuse never reaches either.
    const newNavigationProblem = (): NewNavigationProblem | undefined => {
      if (!current() || operation.dispatched) return "client_unavailable";
      if (binding.startedNavigations >= MAX_TASK_NEW_NAVIGATIONS)
        return "browser_open_limit";
    };
    return {
      originPin: this.originPin(binding, address.origin),
      task: binding.task,
      project: binding.task.project,
      scope: binding.task.workspaceScope,
      signal: operation.controller.signal,
      current,
      present: (tab: string) => {
        if (current()) {
          operation.tab = tab;
          this.notify?.({
            connection: binding.task.connection,
            scope: binding.task.workspaceScope,
            tab,
            stopToken: binding.stopToken,
            origin: address.origin,
            phase: "opening",
          });
        }
      },
      newNavigationProblem,
      dispatch: () => {
        if (newNavigationProblem()) return false;
        operation.dispatched = true;
        binding.startedNavigations++;
        return true;
      },
      ready: (target: BrowserTarget) => {
        if (
          current() &&
          target.project === binding.task.project &&
          target.scope === binding.task.workspaceScope &&
          !binding.targets.some((entry) => entry.tab === target.tab)
        )
          binding.targets.push(target);
      },
      release: () => {
        if (this.opening !== operation) return;
        this.opening = undefined;
        if (this.lease) this.publish(this.lease, "running");
        else this.notify?.(null);
      },
    };
  }

  private current(target: BrowserTarget) {
    try {
      return (
        target.current() && originOf(target.contents.getURL()) === target.origin
      );
    } catch {
      return false;
    }
  }

  private valid(lease: Lease) {
    return (
      this.lease === lease &&
      this.bindings.get(lease.binding.task.connection) === lease.binding &&
      lease.binding.task.active &&
      !lease.binding.stopped &&
      this.current(lease.target)
    );
  }

  setPaused(token: unknown, paused: boolean) {
    const lease = this.lease;
    if (
      !lease ||
      lease.binding.stopToken !== token ||
      !lease.binding.task.active ||
      lease.binding.stopped ||
      !lease.target.visible() ||
      (!paused && this.annotationScope === lease.binding.task.workspaceScope) ||
      !!lease.paused === paused
    )
      return;
    lease.changed++;
    lease.paused = paused;
    lease.needsObservation = true;
    this.clear(lease, paused ? "pause" : "invalidate");
    if (paused) lease.cancelPending?.();
    else this.show(lease, "observing");
    this.publish(lease, "running");
  }

  stop(token: unknown) {
    const binding = Array.from(this.bindings.values()).find(
      (candidate) => candidate.stopToken === token,
    );
    if (!binding) return;
    binding.stopped = true;
    this.releaseActions(binding);
    return binding.task.workspaceScope;
  }

  reset() {
    for (const connection of this.bindings.keys())
      this.cancelConnection(connection);
  }

  cancelStart(task: DesktopTaskSource) {
    if (this.bindings.get(task.connection)?.task === task)
      this.cancelConnection(task.connection);
  }

  cancelConnection(connection: string, turn?: number) {
    const binding = this.bindings.get(connection);
    if (!binding || (turn !== undefined && binding.task.turn?.turn !== turn))
      return;
    if (turn !== undefined) {
      binding.stopped = true;
      this.releaseActions(binding);
    } else this.endBinding(binding, false);
  }

  private endBinding(binding: Binding, finishing: boolean) {
    if (this.bindings.get(binding.task.connection) !== binding) return;
    this.bindings.delete(binding.task.connection);
    this.releaseActions(binding, finishing);
  }

  private releaseActions(binding: Binding, finishing = false) {
    const opening = this.opening;
    let changed = false;
    if (opening?.binding === binding) {
      this.opening = undefined;
      if (!finishing || !opening.dispatched) opening.controller.abort();
      changed = true;
    }
    if (this.refreshing?.binding === binding) {
      this.refreshing = undefined;
      changed = true;
    }
    const lease = this.lease;
    if (lease?.binding === binding) {
      this.lease = undefined;
      lease.cancelVisualDelay?.();
      this.clear(lease, "clear");
      changed = true;
    }
    if (changed && !this.lease && !this.opening) this.notify?.(null);
  }

  private originPin(binding: Binding, origin: string): OriginPin {
    return {
      origin,
      // The binding outlives an individual open/observe/navigation, but never
      // survives task completion, Stop, disconnection, or a replacement task.
      current: () =>
        this.bindings.get(binding.task.connection) === binding &&
        binding.task.active &&
        !binding.stopped,
    };
  }

  originFor(tab: string): OriginPin | undefined {
    const lease = this.lease;
    return lease?.target.tab === tab
      ? this.originPin(lease.binding, lease.target.origin)
      : undefined;
  }

  closeTab(tab: string) {
    for (const binding of this.bindings.values())
      binding.targets = binding.targets.filter((target) => target.tab !== tab);
    const opening = this.opening;
    const lease = this.lease;
    let changed = false;
    if (opening?.tab === tab) {
      this.opening = undefined;
      opening.controller.abort();
      changed = true;
    }
    if (lease?.target.tab === tab) {
      this.lease = undefined;
      lease.cancelVisualDelay?.();
      this.clear(lease, "clear");
      changed = true;
    }
    if (changed && !this.opening) {
      if (this.lease) this.publish(this.lease, "running");
      else this.notify?.(null);
    }
  }

  beforePageNavigation(tab: string, url: string) {
    const lease = this.lease;
    if (lease?.target.tab !== tab || originOf(url) === lease.target.origin)
      return true;
    this.closeTab(tab);
    return false;
  }

  sameDocumentChange(tab: string) {
    const lease = this.lease;
    if (lease?.target.tab !== tab) return;
    lease.changed++;
    lease.cancelVisualDelay?.();
    this.clear(lease, "invalidate");
    this.show(lease, "running");
  }

  hidden(tab: string) {
    const lease = this.lease;
    if (lease?.target.tab === tab) {
      lease.cancelVisualDelay?.();
      this.clear(lease, "marker");
    }
  }

  shown(tab: string) {
    const lease = this.lease;
    if (lease?.target.tab === tab && !lease.busy) this.show(lease, "running");
  }

  private show(lease: Lease, phase: "observing" | "acting" | "running") {
    if (
      lease.paused ||
      lease.navigating ||
      !this.valid(lease) ||
      !lease.target.visible()
    )
      return;
    void runBrowserProgram(lease.target.contents, {
      kind: "overlay",
      token: lease.token,
      origin: lease.target.origin,
      locale: this.locale(),
      point: lease.point,
      phase,
    }).catch(() => {});
  }

  private clear(
    lease: Lease,
    kind: "clear" | "marker" | "invalidate" | "pause",
  ) {
    if (!lease.target.contents.isDestroyed())
      void runBrowserProgram(lease.target.contents, {
        kind,
        token: lease.token,
      }).catch(() => {});
  }

  observe(connection: string, frame: PublicFrame, reply: Reply) {
    const registered = this.bindings.get(connection);
    if (frame.kind === "disconnected") {
      this.cancelConnection(connection);
      return;
    }
    if (frame.kind !== "event" || !frame.seq) return;
    const e = frame.event;
    if (e.type === "turn_started") {
      if (e.task_kind !== "compact")
        this.matchTurn(registered, e.task_input_id, desktopTaskTurnOf(e));
      return;
    }
    if (
      e.type === "turn_cancelled" ||
      e.type === "turn_finishing" ||
      e.type === "turn_result"
    ) {
      const actual = desktopTaskTurnOf(e);
      if (
        (actual || e.type === "turn_result") &&
        registered?.task.terminal(e.task_input_id, actual)
      )
        this.endBinding(
          registered,
          e.type === "turn_finishing" ||
            (e.type === "turn_result" && e.outcome === "completed"),
        );
      return;
    }
    if (e.type !== "desktop_browser_request") return;
    const id = e.request_id;
    if (typeof id !== "number" || !Number.isSafeInteger(id) || id < 1) return;
    const respond = (status: string, detail = {}) =>
      void reply(id, { status, ...detail }).catch(() => {});
    if (
      typeof e.call !== "number" ||
      !Number.isSafeInteger(e.call) ||
      e.call < 1
    )
      return respond("invalid_action");
    const binding = this.matchTurn(
      registered,
      e.task_input_id,
      desktopTaskTurnOf(e),
    );
    if (!binding) return respond("browser_route_unmatched");
    if (binding.stopped) return respond("browser_stopped");
    if (id <= binding.lastRequest) return;
    binding.lastRequest = id;
    const expires = e.expires_at_ms;
    const action = parsedAction(e.action);
    if (!action) return respond("invalid_action");
    if (
      typeof expires !== "number" ||
      !Number.isSafeInteger(expires) ||
      expires <= Date.now()
    )
      return respond("expired");

    const candidates = binding.targets.filter((target) => this.current(target));
    const tabPage = (offset = 0) => {
      const end = offset + TAB_PAGE_SIZE;
      const tabs = candidates.slice(offset, end).map((target, index) => ({
        tab: target.tab,
        label: target.label,
        candidate_number: offset + index + 1,
      }));
      return end < candidates.length
        ? { tabs, truncated: true, next_offset: end }
        : { tabs };
    };
    if (action.action === "list")
      return respond("listed", tabPage(action.offset));

    let lease = this.lease;
    if (
      this.annotationScope === binding.task.workspaceScope ||
      (lease?.binding === binding && lease.paused)
    )
      return respond("browser_paused", {
        next: "wait_for_user_to_return_control_then_observe",
      });
    if (lease?.binding === binding && lease.navigating)
      return respond("page_loading", {
        reason: "page_navigating",
        retry_after_ms: 300,
      });
    if (this.opening)
      return respond("busy", { reason: "page_opening", retry_after_ms: 300 });
    if (this.refreshing)
      return respond("busy", { reason: "refreshing", retry_after_ms: 300 });
    if (lease?.binding !== binding && lease)
      return respond("busy", {
        reason: "other_lease_active",
        retry_after_ms: 500,
      });
    if (lease?.busy)
      return respond("busy", {
        reason: "action_in_flight",
        retry_after_ms: 250,
      });
    if (!lease || (action.tab && action.tab !== lease.target.tab)) {
      if (
        !lease &&
        binding.lastTarget &&
        !action.tab &&
        !candidates.some((target) => target.tab === binding.lastTarget)
      )
        return respond("target_changed", tabPage());
      if (action.action !== "observe") return respond("observe_first");
      if (!candidates.length) return respond("no_eligible_tab");
      if (candidates.length > 1 && !action.tab)
        return respond("choose_tab", tabPage());
      const target = action.tab
        ? candidates.find((candidate) => candidate.tab === action.tab)
        : candidates[0];
      if (!target) return respond("unknown_tab");
      if (lease) this.clear(lease, "clear");
      binding.lastTarget = target.tab;
      this.lease = lease = {
        target,
        token: randomUUID(),
        binding,
        changed: 0,
        busy: false,
      };
    }
    if (!this.valid(lease)) return respond("page_changed");
    if (lease.needsObservation && action.action !== "observe")
      return respond("observe_first");

    const explicitNavigation = action.action === "navigate";
    const readNavigation = explicitNavigation || action.action === "refresh";
    const domAction: BrowserControlAction = explicitNavigation
      ? { action: "refresh" }
      : action;
    const referenceStart = binding.nextReference;
    if (action.action === "observe") binding.nextReference += 24;
    lease.busy = true;
    const revision = lease.changed;
    const phase = action.action === "observe" ? "observing" : "acting";
    this.publish(lease, phase);
    if (action.action !== "screenshot") this.show(lease, phase);
    // Reserve one command at a time. The independent validation turn yields
    // before input: Stop/navigation/teardown can cancel any not-yet-dispatched
    // action. An action already dispatched to the page is not rolled back.
    let issued = false;
    let finishPresentation: (() => void) | undefined;
    const pauseResult = () =>
      issued
        ? { status: "action_outcome_unknown", started: true }
        : {
            status: "browser_paused",
            next: "wait_for_user_to_return_control_then_observe",
          };
    const interrupted = new Promise<ReplyValue>((resolve) => {
      lease.cancelPending = () => {
        finishPresentation?.();
        resolve(pauseResult());
      };
    });
    const beat = (ms: number) =>
      new Promise<void>((resolve) => {
        const timeout = setTimeout(() => finishPresentation?.(), ms);
        finishPresentation = () => {
          clearTimeout(timeout);
          finishPresentation = undefined;
          resolve();
        };
      });
    lease.cancelVisualDelay = () => finishPresentation?.();
    const live = () =>
      this.valid(lease) &&
      !lease.paused &&
      !lease.navigating &&
      lease.changed === revision &&
      expires > Date.now();
    const revoked = () =>
      lease.paused
        ? pauseResult()
        : {
            status: binding.stopped
              ? "browser_stopped"
              : "revoked_before_dispatch",
          };
    const request = async (): Promise<ReplyValue> => {
      // Broaden only ordinary DOM access to the actual permitted document.
      // The guest rechecks the exact URL; a later SPA route cannot inherit it.
      const ordinaryDocument =
        readNavigation || action.action === "screenshot"
          ? undefined
          : lease.target.ordinaryPublicDocument?.();
      const args = {
        token: lease.token,
        ordinaryDocument,
        origin: lease.target.origin,
        zone: lease.target.zone,
        referenceStart,
        locale: this.locale(),
        // Coordinates are useful on all admitted DOM views; never project a
        // fragment for an unverified or private document.
        hashAllowed:
          action.action === "observe" && lease.target.captureCurrent() === null,
        action: domAction,
      };
      if (!live())
        return { status: binding.stopped ? "browser_stopped" : "page_changed" };
      if (action.action !== "observe") {
        const captureProblem = (): ReplyValue | undefined => {
          const tab = lease.target.tab;
          if (!live())
            return {
              status: binding.stopped
                ? "browser_stopped"
                : "capture_page_changed",
              tab,
            };
          if (
            lease.target.zone !== "public" &&
            !lease.target.captureSource(binding.task)
          )
            return { status: "capture_source_ineligible", tab };
          if (!lease.target.visible())
            return {
              status: "capture_not_presented",
              tab,
              next: "workspace_control.activate",
            };
          const reason = lease.target.captureCurrent();
          if (reason) return { status: "capture_ineligible", reason, tab };
        };
        if (action.action === "screenshot") {
          const problem = captureProblem();
          if (problem) return problem;
        }
        const checked = await runBrowserProgram(lease.target.contents, {
          ...args,
          kind: "check",
          visible: false,
        });
        if (!live())
          return {
            status: binding.stopped
              ? "browser_stopped"
              : "revoked_before_dispatch",
          };
        if (checked.status !== "ready") {
          if (action.action !== "screenshot") return { status: checked.status };
          return {
            status: checked.status,
            tab: lease.target.tab,
            ...(checked.status === "restricted_page" &&
            (checked.reason === "address_policy" ||
              checked.reason === "embedded_or_media_surface" ||
              checked.reason === "editable_or_sensitive_surface")
              ? { reason: checked.reason }
              : {}),
          };
        }
        if (action.action === "screenshot") {
          const tab = lease.target.tab;
          const safe = () => !captureProblem();
          let captured: ReplyValue;
          try {
            captured =
              captureProblem() ?? (await lease.target.captureViewport(safe));
          } finally {
            // Disconnect the guest observer and restore its overlay even if
            // host eligibility changed, as long as this is the same lease.
            const same = live()
              ? await runBrowserProgram(lease.target.contents, {
                  ...args,
                  kind: "perform",
                  visible: false,
                }).catch(() => ({ status: "capture_unavailable" }))
              : { status: "capture_unavailable" };
            const problem = captureProblem();
            if (problem) captured = problem;
            else if (same.status !== "ready")
              captured = { status: "capture_page_changed", tab };
          }
          return { tab, ...captured };
        }
        if (readNavigation) {
          this.refreshing = lease;
          const current = () =>
            this.refreshing === lease &&
            this.bindings.get(binding.task.connection) === binding &&
            !binding.stopped &&
            !lease.paused &&
            (!explicitNavigation || this.lease === lease) &&
            expires > Date.now();
          const outcome = await lease.target.loadReadingDocument(
            current,
            () => {
              issued = true;
              if (explicitNavigation) lease.needsObservation = true;
            },
            explicitNavigation ? action.url : undefined,
          );
          if (issued && !current())
            return {
              status: "action_outcome_unknown",
              tab: lease.target.tab,
              started: true,
            };
          return {
            ...outcome,
            tab: lease.target.tab,
            started: issued,
            ...(issued ? { observation_required: true } : {}),
          };
        }
        if (lease.target.visible()) {
          const presented = await runBrowserProgram(lease.target.contents, {
            ...args,
            kind: "present",
            visible: true,
          });
          if (!live()) return revoked();
          if (presented.status !== "ready")
            return boundedResult(action, presented);
          const point = presented.point;
          if (
            point &&
            typeof point === "object" &&
            "x" in point &&
            "y" in point &&
            typeof point.x === "number" &&
            typeof point.y === "number" &&
            Number.isFinite(point.x) &&
            Number.isFinite(point.y)
          ) {
            lease.point = { x: point.x, y: point.y };
            await beat(220);
            if (!live()) return revoked();
            if (lease.target.visible()) {
              const pressed = await runBrowserProgram(lease.target.contents, {
                ...args,
                kind: "press",
                visible: true,
              });
              if (!live()) return revoked();
              if (pressed.status !== "ready")
                return boundedResult(action, pressed);
              await beat(120);
            }
          }
        }
        if (!live()) return revoked();
        // A public fragment click can scroll in the guest before its reply.
        // Once submitted, a takeover cannot prove no action was issued.
        issued = true;
      }
      const dispatchAction = () =>
        runBrowserProgram(lease.target.contents, {
          ...args,
          kind: "perform",
          visible: false,
        });
      const outcome = await dispatchAction();
      if (
        lease.target.zone === "public" &&
        action.action === "click" &&
        outcome.status === "navigate_link"
      ) {
        if (!live()) return revoked();
        issued = true;
        const arrived = await lease.target.navigatePublic(outcome.url);
        return this.bindings.get(binding.task.connection) === binding &&
          !binding.stopped &&
          expires > Date.now()
          ? arrived
            ? { status: "action_issued", observation_required: true }
            : { status: "navigation_unavailable" }
          : { status: "action_outcome_unknown" };
      }
      // A click can synchronously change a same-document route. Reporting
      // "issued" is still true; the host has invalidated the old references.
      if (
        issued &&
        outcome.status === "action_issued" &&
        this.lease === lease &&
        !lease.paused &&
        (this.valid(lease) || lease.navigating) &&
        expires > Date.now()
      )
        return { status: "action_issued", observation_required: true };
      if (!live())
        return {
          status: issued ? "action_outcome_unknown" : "observation_revoked",
        };
      return boundedResult(domAction, outcome);
    };
    let timeout: ReturnType<typeof setTimeout> | undefined;
    // On expiry revoke the lease, not just the Promise waiter. Otherwise a
    // late outcome could become a second action or stale page observation.
    const deadline = new Promise<ReplyValue>((resolve) => {
      timeout = setTimeout(
        () => {
          if (this.lease === lease && !lease.paused)
            this.documentChanged(lease.target.tab);
          finishPresentation?.();
          resolve({
            status: issued ? "action_outcome_unknown" : "expired",
            ...(issued && readNavigation
              ? {
                  tab: lease.target.tab,
                  started: true,
                  observation_required: true,
                }
              : {}),
          });
        },
        Math.max(1, Math.min(2600, expires - Date.now())),
      );
    });
    void Promise.race([request(), deadline, interrupted])
      .catch((): ReplyValue => ({
        status: issued ? "action_outcome_unknown" : "unavailable",
      }))
      .then((outcome) => {
        clearTimeout(timeout);
        finishPresentation?.();
        if (outcome.status === "observed" && live())
          lease.needsObservation = false;
        lease.cancelPending = undefined;
        lease.cancelVisualDelay = undefined;
        lease.busy = false;
        if (this.refreshing === lease) {
          this.refreshing = undefined;
          if (this.lease !== lease && !this.opening) this.notify?.(null);
        }
        if (this.lease === lease) {
          this.publish(lease, "running");
          this.show(lease, "running");
        }
        const { capturePng, ...receipt } = outcome;
        return reply(
          id,
          receipt,
          typeof capturePng === "string" ? capturePng : undefined,
        );
      })
      .catch(() => {});
  }
}

function boundedResult(
  action: BrowserControlAction,
  raw: ReplyValue,
): ReplyValue {
  const safe = new Set([
    "stale_reference",
    "target_obscured",
    "unsupported_target",
    "invalid_range_value",
    "unknown_option",
    "page_changed",
    "page_loading",
    "restricted_page",
    "public_read_only",
  ]);
  if (safe.has(raw.status)) return { status: raw.status };
  if (action.action !== "observe")
    return raw.status === "action_issued"
      ? { status: "action_issued", observation_required: true }
      : { status: "action_outcome_unknown" };
  if (
    raw.status !== "observed" ||
    !Array.isArray(raw.controls) ||
    !Array.isArray(raw.visible)
  )
    return { status: "unavailable" };
  const finite = (value: unknown) =>
    typeof value === "number" && Number.isFinite(value);
  const controls = raw.controls
    .slice(0, 24)
    .flatMap<Record<string, unknown>>((entry: unknown) => {
      if (!entry || typeof entry !== "object") return [];
      const e = entry as Record<string, unknown>;
      if (
        !["button", "link", "textbox", "slider", "combobox", "canvas"].includes(
          String(e.role),
        ) ||
        typeof e.label !== "string" ||
        typeof e.reference !== "number" ||
        !Number.isSafeInteger(e.reference) ||
        e.reference <= 0
      )
        return [];
      const base = {
        role: e.role,
        label: e.label.slice(0, 100),
        reference: e.reference,
      };
      if (e.role === "slider") {
        const range = e.range as Record<string, unknown> | undefined;
        if (
          !range ||
          !finite(range.min) ||
          !finite(range.max) ||
          !finite(range.value) ||
          (range.step !== "any" && !finite(range.step))
        )
          return [];
        return [
          {
            ...base,
            range: {
              min: range.min,
              max: range.max,
              step: range.step,
              value: range.value,
            },
          },
        ];
      }
      if (e.role === "combobox") {
        if (!Array.isArray(e.options)) return [];
        const options = e.options.slice(0, 12).flatMap((entry: unknown) => {
          if (!entry || typeof entry !== "object") return [];
          const option = entry as Record<string, unknown>;
          return typeof option.index === "number" &&
            Number.isInteger(option.index) &&
            option.index >= 0 &&
            option.index < 12 &&
            typeof option.label === "string" &&
            typeof option.selected === "boolean"
            ? [
                {
                  index: option.index,
                  label: option.label.slice(0, 60),
                  selected: option.selected,
                },
              ]
            : [];
        });
        return [
          { ...base, options, options_limited: e.options_limited === true },
        ];
      }
      return [base];
    });
  const visible: string[] = [];
  const truncatedTextIndices: number[] = [];
  const marked = Array.isArray(raw.truncated_text_indices)
    ? raw.truncated_text_indices.slice(0, 8)
    : [];
  raw.visible.slice(0, 8).forEach((item: unknown, index: number) => {
    if (typeof item !== "string") return;
    if (item.length > 150 || marked.includes(index))
      truncatedTextIndices.push(visible.length);
    visible.push(item.slice(0, 150));
  });
  const source = raw.viewport;
  const quantized = (value: unknown): value is number =>
    typeof value === "number" &&
    Number.isSafeInteger(value) &&
    value >= 0 &&
    value <= 100_000_000;
  const viewport =
    source &&
    typeof source === "object" &&
    "scroll_y" in source &&
    quantized(source.scroll_y) &&
    "viewport_height" in source &&
    quantized(source.viewport_height) &&
    "scroll_height" in source &&
    quantized(source.scroll_height)
      ? {
          scroll_y: source.scroll_y,
          viewport_height: source.viewport_height,
          scroll_height: source.scroll_height,
          ...("hash" in source &&
          typeof source.hash === "string" &&
          /^#[a-z][a-z0-9_.:-]{0,79}$/i.test(source.hash) &&
          !/(?:secret|token|pass(?:word|code)|credential|oauth|api[-_]?key)/i.test(
            source.hash,
          )
            ? { hash: source.hash }
            : {}),
        }
      : undefined;
  const reasons = [
    "viewport_empty",
    "scan_budget_exhausted",
    "filtered_by_policy",
    "no_supported_content",
  ];
  return {
    status: "observed",
    controls,
    visible,
    ...(truncatedTextIndices.length
      ? { truncated_text_indices: truncatedTextIndices }
      : {}),
    limited: raw.limited === true,
    ...(viewport ? { viewport } : {}),
    ...(!controls.length && !visible.length
      ? {
          empty_reason:
            typeof raw.empty_reason === "string" &&
            reasons.includes(raw.empty_reason)
              ? raw.empty_reason
              : "no_supported_content",
        }
      : {}),
  };
}
