import { randomUUID } from "node:crypto";
import { previewAddress } from "./browser-preview-url.ts";
import type { BrowserControlStatus, PublicFrame } from "../shared";
import {
  type BrowserControlAction,
  runBrowserProgram,
} from "./browser-control-dom.ts";

export type BrowserTarget = {
  tab: string;
  project: string;
  scope: string;
  origin: string;
  zone: "local" | "public";
  label: string;
  manualLocalOrigin: boolean;
  contents: Electron.WebContents;
  current: () => boolean;
  visible: () => boolean;
  navigatePublic: (raw: unknown) => Promise<boolean>;
};
export type BrowserTurn = { thread: string; session: string; turn: number };
type Binding = {
  connection: string;
  expectedThread?: string;
  turn?: BrowserTurn;
  project: string;
  scope: string;
  localOrigins: Set<string>;
  opened: number;
  targets: BrowserTarget[];
  lastRequest: number;
  nextReference: number;
  expires: number;
  timer: ReturnType<typeof setTimeout>;
};
type Lease = {
  target: BrowserTarget;
  token: string;
  binding: Binding;
  changed: number;
  busy: boolean;
};
export type TaskOpen = {
  project: string;
  scope: string;
  signal: AbortSignal;
  current: () => boolean;
  present: (tab: string) => void;
  dispatch: () => boolean;
  ready: (target: BrowserTarget) => void;
  release: () => void;
};
type OpenProblem =
  "browser_stopped" | "target_unavailable" | "client_unavailable";

type OpenState = {
  binding: Binding;
  controller: AbortController;
  tab?: string;
  dispatched: boolean;
};
type ReplyValue = { status: string; [key: string]: unknown };
type Reply = (id: number, outcome: ReplyValue) => Promise<unknown>;

const WINDOW_MS = 5 * 60 * 1000;
const SAFE_STRING = (x: unknown): x is string =>
  typeof x === "string" && x.length > 0 && x.length <= 256;
function turnOf(body: Record<string, unknown>): BrowserTurn | undefined {
  const { thread, session, turn } = body;
  if (
    SAFE_STRING(thread) &&
    SAFE_STRING(session) &&
    typeof turn === "number" &&
    Number.isSafeInteger(turn) &&
    turn > 0
  )
    return { thread, session, turn };
}
type RequestedAction =
  { action: "list" } | (BrowserControlAction & { tab?: string });
function parsedAction(raw: unknown): RequestedAction | undefined {
  if (!raw || typeof raw !== "object" || !("action" in raw)) return;
  const keys = Object.keys(raw);
  const positiveRef = (x: unknown): x is number =>
    typeof x === "number" && Number.isSafeInteger(x) && x > 0;
  if (raw.action === "list" && keys.length === 1) return { action: "list" };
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
  private notify?: (state: BrowserControlStatus | null) => void;
  private revoke?: (connection: string, turn?: number) => void;

  setStatusListener(listener: (state: BrowserControlStatus | null) => void) {
    this.notify = listener;
  }

  setRevokeListener(listener: (connection: string, turn?: number) => void) {
    this.revoke = listener;
  }

  private publish(lease: Lease, phase: BrowserControlStatus["phase"]) {
    if (this.lease !== lease) return;
    this.notify?.({
      tab: lease.target.tab,
      origin: lease.target.origin,
      phase,
    });
  }

  beginTurn(
    project: string,
    scope: string,
    connection: string,
    targets: BrowserTarget[],
    expectedThread?: string,
    userInput = "",
  ) {
    if (this.bindings.has(connection)) return false;
    const clipped = targets.filter(
      (target) => target.project === project && target.scope === scope,
    );
    const localOrigins = new Set(
      clipped
        .filter((target) => target.zone === "local" && target.manualLocalOrigin)
        .map((target) => target.origin),
    );
    for (const match of userInput.matchAll(/https?:\/\/[^\s<>"`，。；]+/gi)) {
      const address = previewAddress(match[0].replace(/[),.;]+$/, ""));
      if ("url" in address && address.zone === "local")
        localOrigins.add(address.url.origin);
      if (localOrigins.size >= 12) break;
    }
    const binding: Binding = {
      connection,
      expectedThread,
      project,
      scope,
      localOrigins,
      opened: 0,
      targets: clipped,
      lastRequest: 0,
      nextReference: 1,
      expires: Date.now() + WINDOW_MS,
      timer: setTimeout(() => this.cancelConnection(connection), WINDOW_MS),
    };
    this.bindings.set(connection, binding);
    return true;
  }

  reserveOpen(
    connection: string,
    turn: BrowserTurn,
    address: URL,
    zone: "local" | "public",
  ): TaskOpen | { problem: OpenProblem } {
    const binding = this.bindings.get(connection);
    const running = binding?.turn;
    if (
      !binding ||
      !running ||
      running.thread !== turn.thread ||
      running.session !== turn.session ||
      running.turn !== turn.turn ||
      binding.expires <= Date.now()
    )
      return { problem: "browser_stopped" } as const;
    if (zone === "local" && !binding.localOrigins.has(address.origin))
      return { problem: "target_unavailable" } as const;
    if (
      this.opening ||
      (this.lease && (this.lease.binding !== binding || this.lease.busy))
    )
      return { problem: "client_unavailable" } as const;
    if (binding.opened >= 4) return { problem: "client_unavailable" } as const;
    binding.opened++;
    const operation: OpenState = {
      binding,
      controller: new AbortController(),
      dispatched: false,
    };
    this.opening = operation;
    const current = () =>
      this.opening === operation &&
      this.bindings.get(connection) === binding &&
      binding.expires > Date.now() &&
      !operation.controller.signal.aborted;
    return {
      project: binding.project,
      scope: binding.scope,
      signal: operation.controller.signal,
      current,
      present: (tab: string) => {
        if (current()) {
          operation.tab = tab;
          this.notify?.({ tab, origin: address.origin, phase: "opening" });
        }
      },
      dispatch: () => {
        if (!current()) return false;
        operation.dispatched = true;
        return true;
      },
      ready: (target: BrowserTarget) => {
        if (
          current() &&
          target.project === binding.project &&
          target.scope === binding.scope &&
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
      this.bindings.get(lease.binding.connection) === lease.binding &&
      lease.binding.expires > Date.now() &&
      this.current(lease.target)
    );
  }

  stop() {
    const binding = this.lease?.binding ?? this.opening?.binding;
    if (binding) this.cancelConnection(binding.connection);
  }

  reset() {
    for (const connection of this.bindings.keys())
      this.cancelConnection(connection);
  }

  cancelConnection(connection: string, turn?: number, finishing = false) {
    const binding = this.bindings.get(connection);
    if (!binding || (turn !== undefined && binding.turn?.turn !== turn)) return;
    this.bindings.delete(connection);
    clearTimeout(binding.timer);
    const opening = this.opening;
    if (opening?.binding === binding) {
      this.opening = undefined;
      // Normal task completion should not cancel a page already sent to the
      // browser. Explicit Stop/cancellation still stops this same navigation.
      if (!finishing || !opening.dispatched) opening.controller.abort();
      if (!this.lease) this.notify?.(null);
    }
    const lease = this.lease;
    if (lease?.binding === binding) {
      this.lease = undefined;
      this.notify?.(null);
      this.clear(lease, "clear");
    }
    this.revoke?.(connection, binding.turn?.turn);
  }

  originFor(tab: string) {
    const lease = this.lease;
    return lease?.target.tab === tab ? lease.target.origin : undefined;
  }

  closeTab(tab: string) {
    const active = this.opening;
    if (active?.tab === tab) this.cancelConnection(active.binding.connection);
    else if (this.lease?.target.tab === tab) this.stop();
  }

  beforePageNavigation(tab: string, url: string) {
    const lease = this.lease;
    if (lease?.target.tab !== tab || originOf(url) === lease.target.origin)
      return true;
    this.stop();
    return false;
  }

  sameDocumentChange(tab: string) {
    const lease = this.lease;
    if (lease?.target.tab !== tab) return;
    lease.changed++;
    this.clear(lease, "invalidate");
  }

  hidden(tab: string) {
    const lease = this.lease;
    if (lease?.target.tab === tab) this.clear(lease, "marker");
  }

  private clear(lease: Lease, kind: "clear" | "marker" | "invalidate") {
    if (!lease.target.contents.isDestroyed())
      void runBrowserProgram(lease.target.contents, {
        kind,
        token: lease.token,
      }).catch(() => {});
  }

  observe(connection: string, frame: PublicFrame, reply: Reply) {
    const binding = this.bindings.get(connection);
    if (frame.kind === "disconnected") {
      this.cancelConnection(connection);
      return;
    }
    if (frame.kind !== "event" || !frame.seq) return;
    const e = frame.event;
    if (e.type === "turn_started" && binding) {
      const actual = turnOf(e);
      if (
        !actual ||
        binding.turn ||
        e.task_kind === "compact" ||
        (binding.expectedThread && actual.thread !== binding.expectedThread)
      ) {
        this.cancelConnection(connection);
        return;
      }
      binding.turn = actual;
      return;
    }
    if (
      e.type === "turn_cancelled" ||
      e.type === "turn_finishing" ||
      e.type === "turn_result"
    ) {
      this.cancelConnection(connection, undefined, e.type !== "turn_cancelled");
      return;
    }
    if (e.type !== "desktop_browser_request") return;
    const id = e.request_id;
    if (typeof id !== "number" || !Number.isSafeInteger(id) || id < 1) return;
    const reject = (status: string, detail = {}) =>
      void reply(id, { status, ...detail }).catch(() => {});
    const turn = turnOf(e);
    if (
      !binding?.turn ||
      !turn ||
      binding.expires <= Date.now() ||
      binding.turn.turn !== turn.turn ||
      binding.turn.session !== turn.session ||
      binding.turn.thread !== turn.thread ||
      typeof e.call !== "number" ||
      !Number.isSafeInteger(e.call) ||
      e.call < 1
    ) {
      reject("not_authorized");
      return;
    }
    if (id <= binding.lastRequest) return;
    binding.lastRequest = id;
    const expires = e.expires_at_ms;
    const action = parsedAction(e.action);
    if (!action) return reject("invalid_action");
    if (
      typeof expires !== "number" ||
      !Number.isSafeInteger(expires) ||
      expires <= Date.now()
    )
      return reject("expired");

    const candidates = binding.targets.filter((target) => this.current(target));
    const tabList = () =>
      candidates.slice(0, 12).map((target, index) => ({
        tab: target.tab,
        label: target.label,
        candidate_number: index + 1,
      }));
    if (action.action === "list") return reject("listed", { tabs: tabList() });

    let lease = this.lease;
    if (this.opening || (lease && (lease.binding !== binding || lease.busy)))
      return reject("busy");
    if (!lease || (action.tab && action.tab !== lease.target.tab)) {
      if (action.action !== "observe") return reject("observe_first");
      if (!candidates.length) return reject("no_eligible_tab");
      if (candidates.length > 1 && !action.tab)
        return reject("choose_tab", { tabs: tabList() });
      const target = action.tab
        ? candidates.find((candidate) => candidate.tab === action.tab)
        : candidates[0];
      if (!target) return reject("unknown_tab");
      if (lease) this.clear(lease, "clear");
      this.lease = lease = {
        target,
        token: randomUUID(),
        binding,
        changed: 0,
        busy: false,
      };
    }
    if (!this.valid(lease)) return reject("page_changed");

    const referenceStart = binding.nextReference;
    if (action.action === "observe") binding.nextReference += 24;
    lease.busy = true;
    const revision = lease.changed;
    this.publish(lease, action.action === "observe" ? "observing" : "acting");
    // Reserve one command at a time. The independent validation turn yields
    // before input: Stop/navigation/teardown can cancel any not-yet-dispatched
    // action. An action already dispatched to the page is not rolled back.
    let issued = false;
    const live = () =>
      this.valid(lease) && lease.changed === revision && expires > Date.now();
    const request = async (): Promise<ReplyValue> => {
      const args = {
        token: lease.token,
        origin: lease.target.origin,
        zone: lease.target.zone,
        referenceStart,
        action,
      };
      if (!live()) return { status: "not_authorized" };
      if (action.action !== "observe") {
        const checked = await runBrowserProgram(lease.target.contents, {
          ...args,
          kind: "check",
          visible: false,
        });
        if (!live()) return { status: "revoked_before_dispatch" };
        if (checked.status !== "ready") return { status: checked.status };
        issued = lease.target.zone === "local" || action.action !== "click";
      }
      const outcome = await runBrowserProgram(lease.target.contents, {
        ...args,
        kind: "perform",
        visible: lease.target.visible(),
      });
      if (
        lease.target.zone === "public" &&
        action.action === "click" &&
        outcome.status === "navigate_link"
      ) {
        if (!live()) return { status: "revoked_before_dispatch" };
        // Let the visible native marker register before changing documents.
        // A Stop during this yield still prevents the external navigation.
        if (lease.target.visible())
          await new Promise((resolve) => setTimeout(resolve, 160));
        if (!live()) return { status: "revoked_before_dispatch" };
        issued = true;
        const arrived = await lease.target.navigatePublic(outcome.url);
        return live()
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
        this.valid(lease) &&
        expires > Date.now()
      )
        return { status: "action_issued", observation_required: true };
      if (!live())
        return {
          status: issued ? "action_outcome_unknown" : "observation_revoked",
        };
      return boundedResult(action, outcome);
    };
    let timeout: ReturnType<typeof setTimeout> | undefined;
    // On expiry revoke the lease, not just the Promise waiter. Otherwise a
    // late outcome could become a second action or stale page observation.
    const deadline = new Promise<ReplyValue>((resolve) => {
      timeout = setTimeout(
        () => {
          if (this.lease === lease) this.stop();
          resolve({ status: issued ? "action_outcome_unknown" : "expired" });
        },
        Math.max(1, Math.min(2600, expires - Date.now())),
      );
    });
    void Promise.race([request(), deadline])
      .catch(() => ({
        status: issued ? "action_outcome_unknown" : "unavailable",
      }))
      .then((outcome) => {
        clearTimeout(timeout);
        lease.busy = false;
        if (this.lease === lease) this.publish(lease, "running");
        return reply(id, outcome);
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
  const controls = raw.controls.slice(0, 24).flatMap((entry: unknown) => {
    if (!entry || typeof entry !== "object") return [];
    const e = entry as Record<string, unknown>;
    return ["button", "link", "textbox"].includes(String(e.role)) &&
      typeof e.label === "string" &&
      typeof e.reference === "number" &&
      Number.isSafeInteger(e.reference) &&
      e.reference > 0
      ? [{ role: e.role, label: e.label.slice(0, 100), reference: e.reference }]
      : [];
  });
  const visible = raw.visible
    .slice(0, 8)
    .flatMap((item: unknown) =>
      typeof item === "string" ? [item.slice(0, 150)] : [],
    );
  return {
    status: "observed",
    controls,
    visible,
    limited: raw.limited === true,
  };
}
