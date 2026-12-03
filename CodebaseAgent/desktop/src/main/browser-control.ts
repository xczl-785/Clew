import { randomUUID } from "node:crypto";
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
  contents: Electron.WebContents;
  current: () => boolean;
  visible: () => boolean;
};
type Binding = { connection: string; expectedThread?: string };
type Turn = { thread: string; session: string; turn: number };
type Lease = {
  target: BrowserTarget;
  token: string;
  expires: number;
  changed: number;
  lastRequest: number;
  owner?: Binding;
  turn?: Turn;
  busy: boolean;
  timer: ReturnType<typeof setTimeout>;
};
type ReplyValue = { status: string; [key: string]: unknown };
type Reply = (id: number, outcome: ReplyValue) => Promise<unknown>;

const WINDOW_MS = 5 * 60 * 1000;
const SAFE_STRING = (x: unknown): x is string =>
  typeof x === "string" && x.length > 0 && x.length <= 256;
function turnOf(body: Record<string, unknown>): Turn | undefined {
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
function parsedAction(raw: unknown): BrowserControlAction | undefined {
  if (!raw || typeof raw !== "object" || !("action" in raw)) return;
  const keys = Object.keys(raw);
  const positiveRef = (x: unknown): x is number =>
    typeof x === "number" && Number.isSafeInteger(x) && x > 0;
  if (raw.action === "observe" && keys.length === 1)
    return { action: "observe" };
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
  private lease: Lease | undefined;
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

  arm(target: BrowserTarget) {
    if (!target.current() || !target.visible())
      throw Error("browser_control_unavailable");
    this.stop();
    const lease: Lease = {
      target,
      token: randomUUID(),
      changed: 0,
      lastRequest: 0,
      busy: false,
      expires: Date.now() + WINDOW_MS,
      timer: setTimeout(() => this.stop(), WINDOW_MS),
    };
    this.lease = lease;
    this.publish(lease, "armed");
  }

  claim(
    project: string,
    scope: string | undefined,
    connection: string,
    expectedThread?: string,
  ) {
    const lease = this.lease;
    if (
      !lease ||
      lease.owner ||
      !scope ||
      lease.target.project !== project ||
      lease.target.scope !== scope ||
      !this.valid(lease)
    )
      return false;
    lease.owner = { connection, expectedThread };
    this.publish(lease, "running");
    return true;
  }

  private valid(lease: Lease) {
    try {
      return (
        this.lease === lease &&
        lease.expires > Date.now() &&
        lease.target.current() &&
        originOf(lease.target.contents.getURL()) === lease.target.origin
      );
    } catch {
      return false;
    }
  }

  stop() {
    const lease = this.lease;
    if (!lease) return;
    this.lease = undefined;
    clearTimeout(lease.timer);
    if (lease.owner) this.revoke?.(lease.owner.connection, lease.turn?.turn);
    this.notify?.(null);
    this.clear(lease, "clear");
  }

  cancelConnection(connection: string, turn?: number) {
    const lease = this.lease;
    if (
      lease?.owner?.connection === connection &&
      (turn === undefined || !lease.turn || lease.turn.turn === turn)
    )
      this.stop();
  }

  isArmedTab(tab: string) {
    return this.lease?.target.tab === tab;
  }

  originFor(tab: string) {
    const lease = this.lease;
    return lease?.target.tab === tab ? lease.target.origin : undefined;
  }

  closeTab(tab: string) {
    if (this.isArmedTab(tab)) this.stop();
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
    const lease = this.lease;
    if (frame.kind === "disconnected") {
      this.cancelConnection(connection);
      return;
    }
    if (frame.kind !== "event" || !frame.seq) return;
    const e = frame.event;
    if (e.type === "turn_started" && lease?.owner?.connection === connection) {
      const actual = turnOf(e);
      if (
        !actual ||
        lease.turn ||
        e.task_kind === "compact" ||
        (lease.owner.expectedThread &&
          actual.thread !== lease.owner.expectedThread)
      ) {
        this.stop();
        return;
      }
      lease.turn = actual;
      return;
    }
    if (
      e.type === "turn_cancelled" ||
      e.type === "turn_finishing" ||
      e.type === "turn_result"
    ) {
      this.cancelConnection(connection);
      return;
    }
    if (e.type !== "desktop_browser_request") return;
    const id = e.request_id;
    if (typeof id !== "number" || !Number.isSafeInteger(id) || id < 1) return;
    const reject = (status: string) =>
      void reply(id, { status }).catch(() => {});
    const turn = turnOf(e);
    if (
      !lease ||
      lease.owner?.connection !== connection ||
      !lease.turn ||
      !turn ||
      !this.valid(lease) ||
      lease.turn.turn !== turn.turn ||
      lease.turn.session !== turn.session ||
      lease.turn.thread !== turn.thread ||
      typeof e.call !== "number" ||
      !Number.isSafeInteger(e.call) ||
      e.call < 1
    ) {
      reject("not_authorized");
      return;
    }
    if (id <= lease.lastRequest) return;
    lease.lastRequest = id;
    const expires = e.expires_at_ms;
    const action = parsedAction(e.action);
    if (!action) return reject("invalid_action");
    if (
      typeof expires !== "number" ||
      !Number.isSafeInteger(expires) ||
      expires <= Date.now()
    )
      return reject("expired");
    if (lease.busy) return reject("busy");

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
      const args = { token: lease.token, origin: lease.target.origin, action };
      if (!live()) return { status: "not_authorized" };
      if (action.action !== "observe") {
        const checked = await runBrowserProgram(lease.target.contents, {
          ...args,
          kind: "check",
          visible: false,
        });
        if (!live()) return { status: "revoked_before_dispatch" };
        if (checked.status !== "ready") return { status: checked.status };
        issued = true;
      }
      const outcome = await runBrowserProgram(lease.target.contents, {
        ...args,
        kind: "perform",
        visible: lease.target.visible(),
      });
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
