// One main-process manual Start identity. Browser and workspace retain their
// own actions, but neither can derive a task from a rendered tab or model text.
import type { Body } from "../shared";

export type DesktopTaskTurn = { thread: string; session: string; turn: number };

export function desktopTaskTurnOf(body: Body): DesktopTaskTurn | undefined {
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
    : undefined;
}

export class DesktopTaskSource {
  private accepted?: DesktopTaskTurn;
  private ended = false;

  readonly connection: string;
  readonly project: string;
  readonly workspaceScope: string;
  readonly inputId: string;
  private readonly expectedThread?: string;

  constructor(
    connection: string,
    project: string,
    workspaceScope: string,
    inputId: string,
    expectedThread?: string,
  ) {
    this.connection = connection;
    this.project = project;
    this.workspaceScope = workspaceScope;
    this.inputId = inputId;
    this.expectedThread = expectedThread;
  }

  get turn() {
    return this.accepted;
  }

  get active() {
    return !this.ended;
  }

  private sameIdentity(input: unknown, turn: DesktopTaskTurn | undefined) {
    return (
      input === this.inputId &&
      (!turn ||
        ((!this.expectedThread || turn.thread === this.expectedThread) &&
          (!this.accepted ||
            (turn.thread === this.accepted.thread &&
              turn.session === this.accepted.session &&
              turn.turn === this.accepted.turn))))
    );
  }

  // Only authenticated events from this writer may supply the accepted turn.
  accept(input: unknown, turn: DesktopTaskTurn | undefined) {
    if (this.ended || !turn || !this.sameIdentity(input, turn)) return false;
    this.accepted ??= turn;
    return true;
  }

  terminal(input: unknown, turn: DesktopTaskTurn | undefined) {
    // Browser cleanup must still recognize the same terminal event after
    // display stops admitting new work for this source.
    return this.sameIdentity(input, turn);
  }

  end() {
    this.ended = true;
  }
}
