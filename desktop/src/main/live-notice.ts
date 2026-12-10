import { commandFact } from "../command-activity-facts.ts";
// The Rust v1 live-notice boundary. Snapshots, response bodies, and arbitrary
// tool/preview payloads are not new authority. Unknown event kinds remain open.
import { editOperationId } from "../edit-input-facts.ts";
import type { Ask, Body, PublicFrame } from "../shared.ts";
import { isImageRef, MAX_IMAGES_PER_INPUT } from "./image-attachment-facts.ts";

type WireObject = Record<string, unknown>;
const object = (value: unknown): value is WireObject =>
  value !== null && typeof value === "object" && !Array.isArray(value);
const uint = (value: unknown): value is number =>
  typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
const positive = (value: unknown): value is number => uint(value) && value > 0;
const id = (value: unknown): value is string =>
  typeof value === "string" && value.length > 0;
const optionalText = (value: unknown) =>
  value === undefined || typeof value === "string";
const nullableText = (value: unknown) => value === null || optionalText(value);

type TurnScope = { thread: string; session: string; turn: number };
const scoped = (event: WireObject): event is WireObject & TurnScope =>
  id(event.thread) && id(event.session) && positive(event.turn);
const unscoped = (event: WireObject) =>
  event.thread === undefined &&
  event.session === undefined &&
  event.turn === undefined;

type Outcome =
  | { outcome: "completed"; content?: string; elapsed_ms?: number }
  | { outcome: "failed"; failure_kind?: string }
  | { outcome: "cancelled" };
function outcome(event: WireObject): event is WireObject & Outcome {
  switch (event.outcome) {
    case "completed":
      return (
        optionalText(event.content) &&
        (event.elapsed_ms === undefined || uint(event.elapsed_ms))
      );
    case "failed":
      return optionalText(event.failure_kind);
    case "cancelled":
      return true;
    default:
      return false;
  }
}

function validBody(event: WireObject, seq: number): boolean {
  const task = event.task_input_id;
  const scopedFact = () =>
    seq > 0 && scoped(event) && (task === undefined || id(task));
  switch (event.type) {
    case "peer_thread_status_query":
      return (
        seq > 0 &&
        id(event.request_id) &&
        (event.target_thread_id === undefined ||
          event.target_thread_id === null ||
          id(event.target_thread_id))
      );
    case "peer_workspace_approval_closed":
      return seq > 0 && id(event.request_id);
    case "peer_workspace_approval":
      return (
        seq > 0 &&
        id(event.request_id) &&
        id(event.source_thread_id) &&
        id(event.repo)
      );
    case "peer_thread_dispatched":
      return (
        seq > 0 &&
        id(event.dispatch_id) &&
        id(event.target_thread_id) &&
        id(event.target_repo) &&
        id(event.call_id)
      );
    case "peer_thread_message":
      return (
        seq > 0 &&
        id(event.id) &&
        id(event.source_thread_id) &&
        id(event.source_workspace) &&
        typeof event.text === "string" &&
        typeof event.is_result === "boolean"
      );
    case "peer_thread_passive":
      return seq > 0 && id(event.target_thread_id) && id(event.target_repo);
    case "peer_thread_wake":
      return (
        seq > 0 &&
        id(event.dispatch_id) &&
        id(event.target_thread_id) &&
        id(event.target_repo)
      );
    case "peer_thread_offer":
      return seq > 0 && (event.dispatch_id === null || id(event.dispatch_id));
    case "command_activity":
      return seq > 0 && scoped(event) && commandFact(event) !== null;
    case "turn_started":
    case "turn_finishing":
    case "turn_completed":
    case "turn_cancelled":
    case "turn_failed":
      return scopedFact();
    case "edit_committed":
      return (
        scopedFact() &&
        editOperationId(event.operationId) &&
        editOperationId(event.inputId) &&
        positive(event.sequence)
      );
    case "edit_failed":
      return (
        seq > 0 &&
        id(event.thread) &&
        id(event.session) &&
        editOperationId(event.operationId) &&
        editOperationId(event.inputId) &&
        (event.status === "unknown" || event.status === "not_committed") &&
        typeof event.code === "string"
      );
    case "input_recorded":
      return (
        scopedFact() &&
        id(event.input_id) &&
        typeof event.content === "string" &&
        (event.attachments === undefined ||
          (Array.isArray(event.attachments) &&
            event.attachments.length <= MAX_IMAGES_PER_INPUT &&
            event.attachments.every(isImageRef)))
      );
    case "assistant_committed":
    case "assistant_process_committed":
      return (
        scopedFact() &&
        positive(event.step) &&
        typeof event.content === "string" &&
        (event.type !== "assistant_process_committed" || id(event.message_id))
      );
    case "turn_result":
      // Rust can finish a request before it creates a Turn, and even normal
      // results use this identity-less form. An incomplete scope is not that form.
      return (
        seq > 0 &&
        (task === undefined || id(task)) &&
        (unscoped(event) || scoped(event)) &&
        outcome(event) &&
        (event.outcome !== "completed" ||
          event.task_kind !== "compact" ||
          typeof event.compacted === "boolean")
      );
    case "desktop_display_request":
    case "desktop_browser_request":
      return (
        scopedFact() &&
        positive(event.request_id) &&
        positive(event.call) &&
        positive(event.expires_at_ms) &&
        Object.hasOwn(
          event,
          event.type === "desktop_display_request" ? "target" : "action",
        )
      );
    default:
      return true;
  }
}

function approval(request: unknown): request is Ask & WireObject {
  return (
    object(request) &&
    uint(request.request_id) &&
    id(request.thread_id) &&
    id(request.session_id) &&
    positive(request.turn) &&
    positive(request.step) &&
    positive(request.call) &&
    id(request.tool) &&
    Object.hasOwn(request, "arguments") &&
    nullableText(request.reason) &&
    nullableText(request.command_policy_reason)
  );
}

export function liveNotice(frame: WireObject): PublicFrame | null {
  switch (frame.kind) {
    case "event": {
      const { seq, event } = frame;
      if (
        !uint(seq) ||
        !object(event) ||
        typeof event.type !== "string" ||
        !validBody(event, seq)
      )
        return null;
      // The renderer keeps its wider event/snapshot projection. A known
      // authoritative event has already passed its kind-specific check above.
      return { ...frame, kind: "event", seq, event: event as Body };
    }
    case "approval":
      return approval(frame.request)
        ? { ...frame, kind: "approval", request: frame.request }
        : null;
    case "approval_failed":
      return uint(frame.request_id) && typeof frame.reason === "string"
        ? {
            ...frame,
            kind: "approval_failed",
            request_id: frame.request_id,
            reason: frame.reason,
          }
        : null;
    case "approval_invalidated":
      return uint(frame.request_id)
        ? {
            ...frame,
            kind: "approval_invalidated",
            request_id: frame.request_id,
          }
        : null;
    default:
      return null;
  }
}
