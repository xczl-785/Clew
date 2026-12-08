import type {
  EditInputAnchor,
  EditInputCommit,
  EditInputDraft,
  EditInputReceipt,
  MessageAction,
} from "../shared.ts";
import {
  checkedEditInputAnchor,
  editOperationId,
  positiveSequence,
  sameEditInput,
} from "../edit-input-facts.ts";
import { isImageRef, MAX_IMAGES_PER_INPUT } from "./image-attachment-facts.ts";

const object = (value: unknown): value is Record<string, unknown> =>
  value !== null && typeof value === "object" && !Array.isArray(value);

export function editAnchor(raw: unknown): EditInputAnchor {
  const anchor = checkedEditInputAnchor(raw);
  if (!anchor) throw Error("invalid_edit_anchor");
  return anchor;
}

export function editId(raw: unknown): string {
  if (!editOperationId(raw)) throw Error("invalid_edit_operation");
  return raw;
}

const validIndexes = (value: unknown): value is number[] =>
  Array.isArray(value) &&
  value.length <= MAX_IMAGES_PER_INPUT &&
  value.every(
    (index, i) =>
      Number.isSafeInteger(index) &&
      index >= 0 &&
      index < MAX_IMAGES_PER_INPUT &&
      (i === 0 || value[i - 1] < index),
  );

export function editDraft(
  raw: unknown,
  expected: EditInputAnchor,
): EditInputDraft {
  if (
    !object(raw) ||
    typeof raw.text !== "string" ||
    Buffer.byteLength(raw.text) > 128 * 1024 ||
    !Array.isArray(raw.attachments) ||
    raw.attachments.length > MAX_IMAGES_PER_INPUT ||
    !raw.attachments.every(isImageRef) ||
    !validIndexes(raw.unavailableIndexes) ||
    raw.unavailableIndexes.some(
      (index) => index >= (raw.attachments as unknown[]).length,
    )
  )
    throw Error("invalid_edit_draft");
  const anchor = editAnchor(raw.anchor);
  if (!sameEditInput(anchor, expected)) throw Error("edit_target_changed");
  return {
    anchor,
    text: raw.text,
    attachments: raw.attachments,
    unavailableIndexes: raw.unavailableIndexes,
  };
}

export function editRequest(raw: unknown): EditInputCommit {
  if (
    !object(raw) ||
    typeof raw.text !== "string" ||
    raw.text.includes("\0") ||
    Buffer.byteLength(raw.text) > 128 * 1024 ||
    !validIndexes(raw.retainedIndexes) ||
    !Array.isArray(raw.imageKeys) ||
    !raw.imageKeys.every(editOperationId) ||
    raw.retainedIndexes.length + raw.imageKeys.length > MAX_IMAGES_PER_INPUT ||
    new Set(raw.imageKeys).size !== raw.imageKeys.length ||
    (!raw.text.trim() &&
      raw.retainedIndexes.length === 0 &&
      raw.imageKeys.length === 0)
  )
    throw Error("edit_invalid_input");
  return {
    anchor: editAnchor(raw.anchor),
    operationId: editId(raw.operationId),
    inputId: editId(raw.inputId),
    text: raw.text,
    retainedIndexes: raw.retainedIndexes,
    imageKeys: raw.imageKeys,
  };
}

export function editReceipt(
  raw: unknown,
  operationId: string,
  inputId: string,
): EditInputReceipt {
  if (!object(raw)) return { status: "unknown" };
  if (
    raw.status === "committed" &&
    raw.operationId === operationId &&
    raw.inputId === inputId &&
    positiveSequence(raw.sequence)
  )
    return { status: "committed", sequence: raw.sequence };
  return {
    status: raw.status === "not_committed" ? "not_committed" : "unknown",
  };
}

export function editAccepted(
  raw: unknown,
  operationId: string,
  inputId: string,
): { receipt?: EditInputReceipt } {
  if (!object(raw) || raw.accepted !== true) throw Error("edit_result_unknown");
  if (raw.receipt === undefined) return {};
  const receipt = editReceipt(raw.receipt, operationId, inputId);
  if (receipt.status !== "committed") throw Error("edit_result_unknown");
  return { receipt };
}

export function messageActions(raw: unknown): MessageAction[] {
  if (!object(raw) || !Array.isArray(raw.actions))
    throw Error("invalid_message_actions");
  return raw.actions.slice(-64).flatMap((row) => {
    if (
      !object(row) ||
      typeof row.sessionId !== "string" ||
      !positiveSequence(row.turnId)
    )
      return [];
    const { sessionId, turnId } = row;
    const editInput = checkedEditInputAnchor(row.editInput);
    const action: MessageAction = { sessionId, turnId };
    if (
      editInput &&
      editInput.sessionId === sessionId &&
      editInput.turnId === turnId
    )
      action.editInput = editInput;
    if (positiveSequence(row.stepId) && positiveSequence(row.forkCutoff)) {
      action.stepId = row.stepId;
      action.forkCutoff = row.forkCutoff;
    }
    return action.editInput || action.forkCutoff !== undefined ? [action] : [];
  });
}
