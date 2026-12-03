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
