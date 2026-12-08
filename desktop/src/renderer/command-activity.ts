import { commandFact } from "../command-activity-facts.ts";
export { commandFact } from "../command-activity-facts.ts";
import type { CommandActivity, ToolActivity } from "../transcript-facts";
type Row = {
  id: string;
  kind: string;
  text: string;
  turnKey?: string;
  activity?: ToolActivity;
  error?: boolean;
};
export const commandKey = (f: CommandActivity) =>
  JSON.stringify([f.thread, f.session, f.process_id]);
export function applyCommand<T extends Row>(row: T, fact: CommandActivity): T {
  const c = row.activity?.command;
  const matches = c
    ? commandKey(c) === commandKey(fact)
    : row.id ===
        `tool:${fact.source_turn}:${fact.source_step}:${fact.source_call_id}` &&
      row.turnKey === JSON.stringify([fact.session, fact.source_turn]);
  if (!matches || (c?.resources_reclaimed && !fact.resources_reclaimed))
    return row;
  const state: ToolActivity["state"] =
    fact.state === "exited"
      ? fact.stop_reason === "cancelled"
        ? "aborted"
        : fact.exit_code === 0 &&
            (!fact.stop_reason || fact.stop_reason === "completed")
          ? "success"
          : "failure"
      : fact.state === "unknown"
        ? "unknown"
        : "running";
  return {
    ...row,
    activity: { ...row.activity, state, command: fact },
    error: state === "failure",
  };
}
export function projectCommands<T extends Row>(
  rows: T[],
  facts: Record<string, CommandActivity>,
): T[] {
  return rows.map((row) =>
    Object.values(facts).reduce((r, f) => applyCommand(r, f), row),
  );
}
export function commandHistory<T extends Row>(
  rows: T[],
  liveFacts: Record<string, CommandActivity> = {},
): T[] {
  const facts: Record<string, CommandActivity> = {};
  for (const row of rows) {
    const f = commandFact(row.activity?.command);
    if (f) facts[commandKey(f)] = f;
  }
  return projectCommands(
    rows.filter((row) => row.kind !== "command_activity"),
    { ...facts, ...liveFacts },
  );
}
export function disconnectedCommands<T extends Row>(rows: T[]): T[] {
  return rows.map((row) => {
    const c = row.activity?.command;
    return c && !c.resources_reclaimed
      ? applyCommand(row, { ...c, state: "unknown", continuation: "notify" })
      : row;
  });
}
