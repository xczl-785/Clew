import type { EditInputAnchor } from "./shared.ts";

const object = (value: unknown): value is Record<string, unknown> =>
  value !== null && typeof value === "object" && !Array.isArray(value);

export const positiveSequence = (value: unknown): value is number =>
  typeof value === "number" && Number.isSafeInteger(value) && value > 0;

export const editOperationId = (value: unknown): value is string =>
  typeof value === "string" &&
  /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(
    value,
  );

const id = (value: unknown, max: number): value is string =>
  typeof value === "string" &&
  value.length > 0 &&
  value.length <= max &&
  !value.includes("\0");

export function checkedEditInputAnchor(
  value: unknown,
): EditInputAnchor | undefined {
  if (
    !object(value) ||
    !positiveSequence(value.sequence) ||
    !id(value.inputId, 160) ||
    !id(value.sessionId, 256) ||
    !positiveSequence(value.turnId)
  )
    return;
  const { sequence, inputId, sessionId, turnId } = value;
  return { sequence, inputId, sessionId, turnId };
}

export function sameEditInput(a: EditInputAnchor, b: EditInputAnchor) {
  return (
    a.sequence === b.sequence &&
    a.inputId === b.inputId &&
    a.sessionId === b.sessionId &&
    a.turnId === b.turnId
  );
}
