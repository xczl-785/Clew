import type { ForkChoices, ForkResult } from "../shared.ts";
const object = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === "object" && !Array.isArray(value);
const sequence = (value: unknown): value is number =>
  typeof value === "number" && Number.isSafeInteger(value) && value > 0;

/** Renderer supplies an operation identity, never an arbitrary target path. */
export function forkOperation(value: unknown): string {
  if (
    typeof value !== "string" ||
    !/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(
      value,
    )
  )
    throw Error("invalid_fork_operation");
  return `fork-${value}`;
}
export function forkCutoff(value: unknown): number | undefined {
  if (value === undefined) return;
  if (!sequence(value)) throw Error("invalid_fork_cutoff");
  return value;
}
export function forkChoicesResult(value: unknown): ForkChoices {
  if (
    !object(value) ||
    !Array.isArray(value.points) ||
    typeof value.active !== "boolean" ||
    !value.points.every(
      (p) =>
        object(p) &&
        sequence(p.sequence) &&
        sequence(p.ordinal) &&
        typeof p.label === "string",
    )
  )
    throw Error("invalid_fork_response");
  return {
    points: value.points as ForkChoices["points"],
    active: value.active,
    truncated: value.truncated === true,
  };
}
export function forkResult(
  value: unknown,
  targetId: string,
  cutoff?: number,
): ForkResult {
  if (
    !object(value) ||
    value.threadId !== targetId ||
    !sequence(value.cutoff) ||
    (cutoff !== undefined && value.cutoff !== cutoff)
  )
    throw Error("invalid_fork_response");
  return { threadId: targetId, cutoff: value.cutoff };
}
