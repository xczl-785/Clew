import { checkedLastView } from "../continuity.ts";
import type { PublicFrame } from "../shared.ts";

export type NotificationRoute = { projectId: string; threadId: string };
type Copy = {
  title: "Clew Desktop";
  body: "本轮已完成" | "有操作等待审批";
  silent: true;
};
type Notice = { show(): void; close(): void };
type Callbacks = { click(): void; close(): void; failed(): void };
type Turn = {
  id: number;
  started: boolean;
  sealed: boolean;
  completed: boolean;
  automatic?: boolean;
};
type Binding<Window> = {
  projectId: string;
  owner: Window;
  valid(): boolean;
  thread?: string;
  session?: string;
  arm?: symbol;
  sequence: number;
  lastTurn: number;
  lastRequest: number;
  rejectedRequests: Set<number>;
  turn?: Turn;
};
type Ticket<Window> = {
  binding: Binding<Window>;
  route: NotificationRoute;
  request?: number;
  actionStarted: boolean;
  native?: Notice;
};
type Dependencies<Window> = {
  background(owner: Window): boolean;
  create(copy: Copy, events: Callbacks): Notice | undefined;
  open(
    owner: Window,
    route: NotificationRoute,
    valid: () => boolean,
  ): void | Promise<void>;
};
const idNumber = (value: unknown): value is number =>
  typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
const sessionIdentity = (value: unknown): value is string =>
  typeof value === "string" && /^[A-Za-z0-9_.:-]{1,256}$/.test(value);
const MAX_TICKETS = 16;
const MAX_REJECTED_REQUESTS = 32;

/** Consumes actual main-owned peer frames only, never renderer UI state or history. */
export class BackgroundNotifications<Peer, Window> {
  private enabled = false;
  private readonly bindings = new Map<Peer, Binding<Window>>();
  private readonly tickets = new Set<Ticket<Window>>();

  constructor(private readonly deps: Dependencies<Window>) {}

  setEnabled(enabled: boolean) {
    this.enabled = enabled;
    if (!enabled) for (const ticket of this.tickets) this.dismiss(ticket);
  }

  bind(
    peer: Peer,
    projectId: string,
    owner: Window,
    thread: string | undefined,
    valid: () => boolean,
  ) {
    if (!checkedLastView({ projectId, threadId: thread })) return;
    this.unbind(peer);
    this.bindings.set(peer, {
      projectId,
      owner,
      valid,
      thread,
      sequence: 0,
      lastTurn: -1,
      lastRequest: -1,
      rejectedRequests: new Set(),
    });
  }

  unbind(peer: Peer) {
    const binding = this.bindings.get(peer);
    if (!binding) return;
    this.bindings.delete(peer);
    this.dismissBinding(binding);
  }

  removeProject(projectId: string) {
    for (const [peer, binding] of this.bindings) {
      if (binding.projectId === projectId) this.unbind(peer);
    }
  }

  /** A first-turn Ask may outrun its trace on the Rust priority lane. It can
   * establish scope only while this already validated peer has a real Start. */
  expectStart(peer: Peer): () => void {
    const binding = this.bindings.get(peer);
    if (!binding) return () => {};
    const arm = (binding.arm = Symbol());
    return () => {
      if (binding.arm !== arm) return;
      binding.arm = undefined;
      if (binding.turn && !binding.turn.started) this.endTurn(binding);
    };
  }

  approvalDeciding(peer: Peer, request: number) {
    const binding = this.bindings.get(peer);
    if (binding)
      this.dismissBinding(binding, (ticket) => ticket.request === request);
  }

  observe(peer: Peer, frame: PublicFrame) {
    const binding = this.bindings.get(peer);
    if (!binding) return;
    if (frame.kind === "disconnected") {
      this.unbind(peer);
      return;
    }
    if (
      frame.kind === "approval_failed" ||
      frame.kind === "approval_invalidated"
    ) {
      const request = frame.request_id;
      if (!idNumber(request)) return;
      this.approvalDeciding(peer, request);
      // This control frame may precede an earlier valid approval on the wire.
      // Do not advance the bound peer's last accepted request using it.
      binding.rejectedRequests.add(request);
      if (binding.rejectedRequests.size > MAX_REJECTED_REQUESTS) {
        const oldest = binding.rejectedRequests.values().next().value;
        if (oldest !== undefined) binding.rejectedRequests.delete(oldest);
      }
      return;
    }
    if (frame.kind === "approval") {
      const { request_id, thread_id, session_id, turn, step, call } =
        frame.request;
      if (
        !idNumber(request_id) ||
        request_id <= binding.lastRequest ||
        binding.rejectedRequests.has(request_id) ||
        !idNumber(step) ||
        !idNumber(call) ||
        !this.scope(binding, thread_id, session_id, turn)
      )
        return;
      const active = binding.turn;
      if (
        active
          ? active.id !== turn || active.sealed
          : !binding.arm || turn <= binding.lastTurn
      )
        return;
      if (!active) this.beginTurn(binding, thread_id, session_id, turn, false);
      binding.lastRequest = request_id;
      this.present(binding, request_id);
      return;
    }

    if (!idNumber(frame.seq) || frame.seq <= binding.sequence) return;
    binding.sequence = frame.seq;
    const event = frame.event;
    if (event.type === "turn_started") {
      const { thread, session, turn } = event;
      if (!idNumber(turn) || !this.scope(binding, thread, session, turn))
        return;
      if (binding.turn) {
        if (
          binding.turn.id !== turn ||
          binding.turn.started ||
          binding.turn.sealed
        )
          return;
        binding.turn.started = true;
      } else {
        if (turn <= binding.lastTurn) return;
        this.beginTurn(binding, thread, session, turn, true);
      }
      if (binding.turn)
        binding.turn.automatic = event.trigger === "command_completion";
      binding.arm = undefined;
      return;
    }
    const active = binding.turn;
    if (!active) return;
    if (event.type === "turn_result") {
      // This wire event carries no mandatory identities. The ordered, exclusive
      // live peer and the preceding matching durable terminal trace are required.
      if (
        (event.thread !== undefined && event.thread !== binding.thread) ||
        (event.session !== undefined && event.session !== binding.session) ||
        (event.turn !== undefined && event.turn !== active.id)
      )
        return;
      const success =
        !active.automatic &&
        active.started &&
        active.completed &&
        event.outcome === "completed";
      this.endTurn(binding);
      if (success) this.present(binding);
      return;
    }
    if (
      event.thread !== binding.thread ||
      event.session !== binding.session ||
      event.turn !== active.id
    )
      return;
    if (event.type === "turn_finishing" || event.type === "turn_completed") {
      active.sealed = true;
      if (event.type === "turn_completed" && active.started)
        active.completed = true;
      this.dismissBinding(binding, (ticket) => ticket.request !== undefined);
    } else if (
      event.type === "turn_cancelled" ||
      event.type === "turn_failed"
    ) {
      this.endTurn(binding);
    }
  }

  private scope<T>(
    binding: Binding<T>,
    thread: unknown,
    session: unknown,
    turn: unknown,
  ): boolean {
    return (
      typeof thread === "string" &&
      !!checkedLastView({ projectId: binding.projectId, threadId: thread }) &&
      sessionIdentity(session) &&
      idNumber(turn) &&
      (binding.thread === undefined || binding.thread === thread) &&
      (binding.session === undefined || binding.session === session)
    );
  }

  private beginTurn(
    binding: Binding<Window>,
    thread: string | undefined,
    session: string | undefined,
    turn: number | undefined,
    started: boolean,
  ) {
    if (thread === undefined || session === undefined || turn === undefined)
      return;
    // A superseded completion still says “this turn”; remove it when a new
    // turn starts rather than accumulating identical notifications.
    this.dismissBinding(binding);
    binding.thread = thread;
    binding.session = session;
    binding.lastTurn = turn;
    binding.turn = { id: turn, started, sealed: false, completed: false };
  }

  private endTurn(binding: Binding<Window>) {
    binding.turn = undefined;
    this.dismissBinding(binding, (ticket) => ticket.request !== undefined);
  }

  private present(binding: Binding<Window>, request?: number) {
    try {
      if (
        !this.enabled ||
        !binding.thread ||
        !binding.valid() ||
        !this.deps.background(binding.owner)
      )
        return;
      while (this.tickets.size >= MAX_TICKETS) {
        const oldest = this.tickets.values().next().value;
        if (oldest) this.dismiss(oldest);
        else break;
      }
      const route = { projectId: binding.projectId, threadId: binding.thread };
      const ticket: Ticket<Window> = {
        binding,
        route,
        request,
        actionStarted: false,
      };
      this.tickets.add(ticket);
      try {
        const native = this.deps.create(
          {
            title: "Clew Desktop",
            body: request === undefined ? "本轮已完成" : "有操作等待审批",
            silent: true,
          },
          {
            click: () => this.activate(ticket),
            close: () => {
              if (!ticket.actionStarted) this.dismiss(ticket);
            },
            failed: () => this.dismiss(ticket),
          },
        );
        if (!native) {
          this.dismiss(ticket);
          return;
        }
        ticket.native = native;
        if (this.tickets.has(ticket)) native.show();
        else native.close();
      } catch {
        this.dismiss(ticket);
      }
    } catch {
      // A platform or lifecycle failure here cannot fail a Peer or its frames.
    }
  }

  private activate(ticket: Ticket<Window>) {
    const valid = () => {
      try {
        return (
          this.enabled && this.tickets.has(ticket) && ticket.binding.valid()
        );
      } catch {
        return false;
      }
    };
    if (ticket.actionStarted || !valid()) return;
    ticket.actionStarted = true;
    try {
      void Promise.resolve(
        this.deps.open(ticket.binding.owner, ticket.route, valid),
      )
        .catch(() => {})
        .finally(() => this.dismiss(ticket));
    } catch {
      this.dismiss(ticket);
    }
  }

  private dismissBinding(
    binding: Binding<Window>,
    when = (_ticket: Ticket<Window>) => true,
  ) {
    for (const ticket of this.tickets)
      if (ticket.binding === binding && when(ticket)) this.dismiss(ticket);
  }

  private dismiss(ticket: Ticket<Window>) {
    if (!this.tickets.delete(ticket)) return;
    try {
      ticket.native?.close();
    } catch {
      // Our route token is already revoked even if the OS refuses dismissal.
    }
  }
}
