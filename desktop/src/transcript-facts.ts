/** A scoped host observation, not execution authority or model input. */
export type CommandActivity = {
  thread: string;
  session: string;
  source_turn: number;
  source_step: number;
  source_call_id: number;
  process_id: string;
  state: "running" | "stopping" | "exited" | "unknown";
  exit_code: number | null;
  stop_reason: string | null;
  resources_reclaimed: boolean;
  continuation: "resume" | "notify";
};
/** Display-only transcript facts exchanged with the desktop UI. No execution authority. */
export type ToolActivity = {
  state:
    | "queued"
    | "reviewing"
    | "awaiting_approval"
    | "running"
    | "success"
    | "failure"
    | "rejected"
    | "skipped"
    | "aborted"
    | "unknown";
  command?: CommandActivity;
  arguments?: string;
  approval?: {
    mode: string;
    version: number;
    decision?: string;
    source: string;
    start_admitted: boolean;
    risk?: string;
    authorization?: string;
    rationale?: string;
    failure?: string;
  } | null;
  truncated?: boolean;
};

/** The retained patch projection, independent of tabs, review and labels. */
export type PatchDetails = {
  paths: string[];
  confirmed: boolean;
  diff: string | null;
  exact: boolean;
  turnDiff: string | null;
  turnExact: boolean;
  truncated: boolean;
};
