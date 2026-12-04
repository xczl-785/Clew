import type {
  Body,
  DesktopDisplayNotice,
  DesktopDisplayOutcome,
  DesktopDisplayTarget,
  PublicFrame,
  WorkspaceReceipt,
} from "../shared";
import { agentReadingAddress } from "./browser-preview-url.ts";

const scopeOf = (body: Body) => {
  const { thread, session, turn } = body;
  return typeof thread === "string" &&
    !!thread &&
    thread.length <= 256 &&
    typeof session === "string" &&
    !!session &&
    session.length <= 256 &&
    typeof turn === "number" &&
    Number.isSafeInteger(turn) &&
    turn > 0
    ? { thread, session, turn }
    : null;
};

function targetOf(raw: unknown): DesktopDisplayTarget | null {
  if (!raw || typeof raw !== "object" || !("kind" in raw)) return null;
  const presentation = "presentation" in raw ? raw.presentation : "background";
  if (presentation !== "background" && presentation !== "show") return null;
  if (
    raw.kind === "workspace" &&
    "action" in raw &&
    raw.action &&
    typeof raw.action === "object" &&
    "action" in raw.action
  ) {
    const a = raw.action;
    if (a.action === "query" && Object.keys(a).length === 1)
      return { kind: "workspace", action: { action: "query" } };
    if (
      (a.action === "activate" || a.action === "close") &&
      "tab_id" in a &&
      typeof a.tab_id === "string" &&
      a.tab_id.length > 0 &&
      a.tab_id.length <= 4096 &&
      !/\p{Cc}/u.test(a.tab_id)
    ) {
      if (Object.keys(a).length === 2)
        return {
          kind: "workspace",
          action: { action: a.action, tab_id: a.tab_id },
        };
      if (
        a.action === "activate" &&
        Object.keys(a).length === 3 &&
        "line" in a &&
        typeof a.line === "number" &&
        Number.isSafeInteger(a.line) &&
        a.line >= 1 &&
        a.line <= 4294967295
      )
        return {
          kind: "workspace",
          action: { action: "activate", tab_id: a.tab_id, line: a.line },
        };
    }
    return null;
  }

  if (raw.kind === "external_file") {
    if (
      !("snapshot_id" in raw) ||
      typeof raw.snapshot_id !== "string" ||
      !/^[a-f0-9]{64}$/.test(raw.snapshot_id) ||
      !("snapshot" in raw)
    )
      return null;
    const snapshot = checkedExternalSnapshot(raw.snapshot);
    const line = "line" in raw ? raw.line : undefined;
    if (
      !snapshot ||
      (line != null &&
        (snapshot.preview.kind !== "text" ||
          typeof line !== "number" ||
          !Number.isSafeInteger(line) ||
          line < 1 ||
          line > 4294967295))
    )
      return null;
    return {
      kind: "external_file",
      snapshot_id: raw.snapshot_id,
      snapshot,
      ...(typeof line === "number" ? { line } : {}),
      presentation,
    };
  }
  if (raw.kind === "changes") return { kind: "changes", presentation };
  if (
    raw.kind === "file" &&
    "path" in raw &&
    typeof raw.path === "string" &&
    raw.path.length <= 4096 &&
    raw.path.split("/").every((p) => !!p && !/^[.]{1,2}$|[:\\\p{Cc}]/u.test(p))
  ) {
    const line = "line" in raw ? raw.line : undefined;
    if (
      line != null &&
      (typeof line !== "number" ||
        !Number.isSafeInteger(line) ||
        line < 1 ||
        line > 4294967295)
    )
      return null;
    return {
      kind: "file",
      path: raw.path,
      ...(typeof line === "number" ? { line } : {}),
      presentation,
    };
  }
  if (
    raw.kind === "web" &&
    "url" in raw &&
    typeof raw.url === "string" &&
    raw.url.length <= 4096
  ) {
    const parsed = agentReadingAddress(raw.url);
    if (parsed) return { kind: "web", url: parsed.url.href, presentation };
  }
  if (
    raw.kind === "turn_diff" &&
    "diff" in raw &&
    typeof raw.diff === "string" &&
    raw.diff.length <= 32768 &&
    "receipt_call" in raw &&
    typeof raw.receipt_call === "number" &&
    Number.isSafeInteger(raw.receipt_call) &&
    raw.receipt_call > 0
  )
    return {
      kind: "turn_diff",
      presentation,
      diff: raw.diff,
      receipt_call: raw.receipt_call,
      truncated: "truncated" in raw && raw.truncated === true,
    };
  return null;
}

function checkedExternalSnapshot(value: unknown) {
  if (
    !value ||
    typeof value !== "object" ||
    !("name" in value) ||
    typeof value.name !== "string" ||
    !value.name ||
    value.name.length > 4096 ||
    /[\/\\\p{Cc}]/u.test(value.name) ||
    !("preview" in value)
  )
    return null;
  const { name, preview } = value;
  if (
    !preview ||
    typeof preview !== "object" ||
    !("kind" in preview) ||
    !("size" in preview) ||
    typeof preview.size !== "number" ||
    !Number.isSafeInteger(preview.size) ||
    preview.size < 0
  )
    return null;
  const { size } = preview;
  if (
    preview.kind === "text" &&
    "text" in preview &&
    typeof preview.text === "string" &&
    size <= 256 * 1024 &&
    Buffer.byteLength(preview.text) === size &&
    !preview.text.includes("\0")
  )
    return {
      name,
      preview: { kind: "text" as const, text: preview.text, size },
    };
  if (
    preview.kind === "image" &&
    "data" in preview &&
    typeof preview.data === "string" &&
    size <= 5 * 1024 * 1024 &&
    preview.data.length <= 32 + Math.ceil((512 * 1024) / 3) * 4 &&
    /^data:image\/(png|jpeg);base64,[A-Za-z0-9+/]+={0,2}$/.test(preview.data)
  )
    return {
      name,
      preview: { kind: "image" as const, data: preview.data, size },
    };
  return null;
}

type Offer = {
  id: number;
  target: DesktopDisplayTarget;
  expiresAt: number;
  offered: boolean;
  claimed: boolean;
  inputId?: string;
  workspaceScope?: string;
  webOpened?: boolean;
};

export class DesktopDisplayOwner {
  private scope: ReturnType<typeof scopeOf> = null;
  private inputId?: string;
  private active = new Map<number, Offer>();
  // The app-server only offers eight at a time. Retain a finite set of seen
  // IDs, including overlapping calls whose metadata checks finish out of order.
  private seen = new Set<number>();
  private retired = 0;

  private readonly host: {
    connection: string;
    projectId: string;
    valid: () => boolean;
    windowVisible: () => boolean;
    verify: (target: DesktopDisplayTarget) => Promise<boolean>;
    offer: (notice: DesktopDisplayNotice) => void;
    reply: (id: number, outcome: DesktopDisplayOutcome) => Promise<unknown>;
    route?: (
      input: unknown,
      turn: NonNullable<ReturnType<typeof scopeOf>>,
    ) => string | undefined;
    enrich?: (
      receipt: WorkspaceReceipt,
      scope: string,
      input: unknown,
      turn: NonNullable<ReturnType<typeof scopeOf>>,
    ) => WorkspaceReceipt;
  };

  constructor(host: DesktopDisplayOwner["host"]) {
    this.host = host;
  }

  cancel(turn: number) {
    if (this.scope?.turn === turn) this.stop();
  }

  private valid() {
    try {
      return this.host.valid();
    } catch {
      return false;
    }
  }

  stop() {
    this.scope = null;
    this.inputId = undefined;
    for (const active of this.active.values())
      void this.reply(active.id, "client_unavailable");
    this.active.clear();
  }

  observe(frame: PublicFrame) {
    if (frame.kind === "disconnected") {
      this.stop();
      return;
    }
    if (frame.kind !== "event" || !frame.seq) return;
    const event = frame.event;
    if (event.type === "turn_started") {
      const started = event.task_kind === "compact" ? null : scopeOf(event);
      if (this.scope || !started) return;
      this.scope = started;
      this.inputId =
        typeof event.task_input_id === "string"
          ? event.task_input_id
          : undefined;
      return;
    }
    if (
      event.type === "turn_result" ||
      event.type === "turn_finishing" ||
      event.type === "turn_cancelled"
    ) {
      const observed = scopeOf(event);
      if (
        this.scope &&
        this.inputId === event.task_input_id &&
        (!observed ||
          (this.scope.thread === observed.thread &&
            this.scope.session === observed.session &&
            this.scope.turn === observed.turn))
      )
        this.stop();
      return;
    }
    if (event.type !== "desktop_display_request") return;
    const id = event.request_id;
    if (
      typeof id !== "number" ||
      !Number.isSafeInteger(id) ||
      id <= this.retired ||
      this.seen.has(id)
    )
      return;
    this.seen.add(id);
    if (this.seen.size > 64) {
      const oldest = Math.min(...this.seen);
      this.seen.delete(oldest);
      this.retired = Math.max(this.retired, oldest);
    }
    const scope = scopeOf(event),
      call = event.call;
    if (
      !scope ||
      !this.scope ||
      scope.thread !== this.scope.thread ||
      scope.session !== this.scope.session ||
      scope.turn !== this.scope.turn ||
      typeof call !== "number" ||
      !Number.isSafeInteger(call) ||
      call <= 0 ||
      !this.valid()
    ) {
      void this.reply(id, "client_unavailable");
      return;
    }
    const target = targetOf(event.target);
    if (!target) {
      const raw = event.target;
      void this.reply(
        id,
        raw && typeof raw === "object" && "kind" in raw && raw.kind === "web"
          ? "browser_target_blocked"
          : "target_unavailable",
      );
      return;
    }
    const workspaceScope = this.host.route?.(event.task_input_id, scope);
    if (
      (target.kind === "workspace" && !workspaceScope) ||
      (target.kind === "external_file" &&
        (!workspaceScope || this.inputId !== event.task_input_id))
    ) {
      void this.reply(id, "client_unavailable");
      return;
    }
    const now = Date.now();
    for (const [id, entry] of this.active)
      if (entry.expiresAt <= now) this.active.delete(id);
    const wireExpiry = event.expires_at_ms;
    if (
      typeof wireExpiry !== "number" ||
      !Number.isSafeInteger(wireExpiry) ||
      wireExpiry <= now ||
      this.active.size >= 8
    ) {
      void this.reply(id, "client_unavailable");
      return;
    }
    const active = {
      id,
      target,
      workspaceScope,
      expiresAt: Math.min(wireExpiry, now + 2400),
      offered: false,
      claimed: false,
      ...(typeof event.task_input_id === "string"
        ? { inputId: event.task_input_id }
        : {}),
    };
    this.active.set(id, active);
    void Promise.resolve()
      .then(() => this.host.verify(target))
      .catch(() => false)
      .then((ok) => {
        if (this.active.get(id) !== active) return;
        if (!this.valid() || active.expiresAt <= Date.now() || !ok) {
          this.active.delete(id);
          void this.reply(id, ok ? "client_unavailable" : "target_unavailable");
          return;
        }
        active.offered = true;
        this.host.offer({
          ...scope,
          call,
          id,
          connection: this.host.connection,
          projectId: this.host.projectId,
          target,
          expiresAt: active.expiresAt,
          windowVisible: this.host.windowVisible(),
          workspaceScope,
        });
      })
      .catch(() => {
        if (this.active.get(id) === active) {
          this.active.delete(id);
          void this.reply(id, "client_unavailable");
        }
      });
  }

  claim(id: unknown) {
    const current = typeof id === "number" ? this.active.get(id) : undefined;
    if (
      !current ||
      id !== current.id ||
      !current.offered ||
      current.claimed ||
      !this.scope ||
      current.expiresAt <= Date.now() ||
      !this.valid() ||
      (current.target.kind === "external_file" &&
        this.host.route?.(current.inputId, this.scope) !==
          current.workspaceScope)
    )
      return false;
    current.claimed = true;
    return true;
  }

  takeWeb(id: unknown) {
    const entry = typeof id === "number" ? this.active.get(id) : undefined;
    const turn = this.scope;
    if (
      !entry ||
      entry.target.kind !== "web" ||
      !entry.claimed ||
      entry.webOpened ||
      !turn ||
      entry.expiresAt <= Date.now() ||
      !this.valid()
    )
      return null;
    // Consuming the exact claimed offer makes repeated IPC and transcript
    // replay inert. This closure remains tied to this actual active turn.
    entry.webOpened = true;
    return {
      turn,
      inputId: entry.inputId,
      url: entry.target.url,
      current: () =>
        this.scope === turn && entry.expiresAt > Date.now() && this.valid(),
      reply: (outcome: DesktopDisplayOutcome) => {
        this.active.delete(entry.id);
        return this.reply(entry.id, outcome);
      },
    };
  }

  async acknowledge(id: unknown, outcome: unknown) {
    const current = typeof id === "number" ? this.active.get(id) : undefined;
    if (
      !current ||
      id !== current.id ||
      !current.claimed ||
      !this.scope ||
      current.expiresAt <= Date.now() ||
      !this.valid() ||
      (!validReceipt(outcome) &&
        outcome !== "displayed" &&
        outcome !== "opened_in_workspace" &&
        outcome !== "client_unavailable") ||
      (current.target.kind === "web" &&
        outcome !== "client_unavailable" &&
        !(current.webOpened && validReceipt(outcome)))
    )
      return false;
    this.active.delete(current.id);
    if (validReceipt(outcome)) {
      const receipt =
        current.workspaceScope && this.host.enrich
          ? this.host.enrich(
              outcome.workspace,
              current.workspaceScope,
              current.inputId,
              this.scope,
            )
          : outcome.workspace;
      // The workbench can be minimized or hidden after the renderer sampled
      // its frame. Native visibility, not keyboard focus, is authoritative.
      if (!this.host.windowVisible()) {
        const activation = receipt.status === "activated";
        const show = current.target.presentation === "show";
        return this.reply(current.id, {
          workspace: {
            ...receipt,
            panel_visible: false,
            status: activation ? "not_presented" : receipt.status,
            ...((activation || (show && receipt.status === "opened")) &&
            !receipt.presentation_reason
              ? { presentation_reason: "window_not_visible" }
              : {}),
          },
        });
      }
      return this.reply(current.id, { workspace: receipt });
    }
    return this.reply(current.id, outcome as DesktopDisplayOutcome);
  }

  private async reply(id: number, outcome: DesktopDisplayOutcome) {
    try {
      await this.host.reply(id, outcome);
      return true;
    } catch {
      return false;
    }
  }
}

function validReceipt(
  value: unknown,
): value is { workspace: WorkspaceReceipt } {
  if (!value || typeof value !== "object" || !("workspace" in value))
    return false;
  const r = value.workspace as WorkspaceReceipt;
  return (
    !!r &&
    typeof r === "object" &&
    [
      "opened",
      "queried",
      "activated",
      "closed",
      "unknown_tab",
      "unsupported_tab",
      "close_failed",
      "not_presented",
      "line_unavailable",
      "snapshot_limit",
    ].includes(r.status) &&
    (r.snapshot_preserved === undefined || r.snapshot_preserved === true) &&
    typeof r.panel_visible === "boolean" &&
    (r.selected_tab_id === null || typeof r.selected_tab_id === "string") &&
    Array.isArray(r.tabs) &&
    r.tabs.length <= 64 &&
    JSON.stringify(r).length <= 60000 &&
    r.tabs.every(
      (t) =>
        !!t &&
        typeof t === "object" &&
        typeof t.tab_id === "string" &&
        typeof t.kind === "string" &&
        typeof t.label === "string" &&
        typeof t.can_close === "boolean" &&
        ["unloaded", "loading", "ready", "failed", "unsupported"].includes(
          t.content_state,
        ),
    )
  );
}
