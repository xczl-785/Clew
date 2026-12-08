import type { CommandActivity } from "./transcript-facts";
export function commandFact(value: unknown): CommandActivity | null {
  if (!value || typeof value !== "object") return null;
  const v = value as CommandActivity;
  const identity = (s: unknown) =>
    typeof s === "string" && s.length > 0 && s.length <= 256;
  const positive = (n: unknown) => Number.isSafeInteger(n) && Number(n) > 0;
  if (
    !identity(v.thread) ||
    !identity(v.session) ||
    !identity(v.process_id) ||
    !positive(v.source_turn) ||
    !positive(v.source_step) ||
    !positive(v.source_call_id) ||
    !["running", "stopping", "exited", "unknown"].includes(v.state) ||
    !["resume", "notify"].includes(v.continuation) ||
    (v.stop_reason !== null &&
      (typeof v.stop_reason !== "string" ||
        !/^[a-z_]{1,80}$/.test(v.stop_reason))) ||
    typeof v.resources_reclaimed !== "boolean" ||
    (v.state === "exited") !== v.resources_reclaimed ||
    (v.exit_code !== null && !Number.isSafeInteger(v.exit_code)) ||
    (!v.resources_reclaimed && v.exit_code !== null)
  )
    return null;
  return v;
}
