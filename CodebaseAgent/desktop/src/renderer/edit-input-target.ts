import type { EditInputAnchor } from "../shared.ts";
import { checkedEditInputAnchor } from "../edit-input-facts.ts";

type Row = {
  id: string;
  kind: string;
  pendingSteer?: boolean;
  editInput?: EditInputAnchor;
};

// The matching row is presented elsewhere (including local Steer placements).
// Only durable message order, not rendered order or text, identifies "last".
export function latestEditableInput(
  history: readonly Row[],
  live: readonly Row[],
) {
  const committed = (row: Row) => row.kind === "user" && !row.pendingSteer;
  const last = live.findLast(committed) ?? history.findLast(committed);
  const anchor = checkedEditInputAnchor(last?.editInput);
  return last && anchor ? { rowId: last.id, anchor } : undefined;
}
