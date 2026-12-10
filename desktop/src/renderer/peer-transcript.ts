import type { PeerTarget } from "../shared";
import type { Item } from "./session";

export type PeerReply = {
  state: "completed" | "failed" | "cancelled" | "recent";
  text: string;
};
export type PeerLink = { target: PeerTarget; reply?: PeerReply };
type Json = Record<string, unknown>;
const jsonObject = (value: unknown): Json | undefined =>
  value && typeof value === "object" && !Array.isArray(value)
    ? (value as Json)
    : undefined;
function renderExcerpt(value: string) {
  const text = value.replace(/\s+/g, " ").trim();
  const points = [...text];
  return points.length <= 180 ? text : points.slice(0, 179).join("") + "…";
}

/** A link uses only the existing host-projected tool destination. Its
 * preview is an already-delivered receipt or an already-read tool result,
 * never a new read and never a guess from target thread activity. */
export function peerTranscriptLinks(items: Item[]) {
  const answers = new Map<string, string>();
  const results = new Map<string, { thread: string; value: PeerReply }>();
  const recent = new Map<string, PeerReply>();
  for (const row of items) {
    if (row.kind === "assistant" && row.turnKey)
      answers.set(row.turnKey, row.id);
    if (row.kind === "peer_thread" && row.is_result && row.source_thread_id) {
      const receipt = /(?:^|:)peer:peer-result-(peer-[a-z0-9_-]+)$/.exec(
        row.id,
      );
      const outcome = /^Peer task (completed|failed|cancelled)\.\n/.exec(
        row.text,
      );
      if (receipt && outcome) {
        results.set(receipt[1], {
          thread: row.source_thread_id,
          value: {
            state: outcome[1] as PeerReply["state"],
            text: renderExcerpt(row.text.slice(outcome[0].length)),
          },
        });
      }
    }
    if (
      row.kind !== "tool" ||
      row.text !== "read_thread" ||
      row.error ||
      !row.detail
    )
      continue;
    try {
      const body = jsonObject(JSON.parse(row.detail));
      const thread = body?.thread_id;
      if (typeof thread !== "string") continue;
      const dispatch = jsonObject(body?.dispatch);
      const result = jsonObject(dispatch?.result);
      const id = dispatch?.dispatch_id;
      const state = result?.status;
      if (
        typeof id === "string" &&
        (state === "completed" || state === "failed" || state === "cancelled")
      ) {
        results.set(id, {
          thread,
          value: {
            state,
            text:
              typeof result?.summary === "string"
                ? renderExcerpt(result.summary)
                : "",
          },
        });
      }
      const replies = body?.recent_replies;
      const excerpt = Array.isArray(replies)
        ? jsonObject(replies[0])?.text
        : undefined;
      if (typeof excerpt === "string" && excerpt.trim())
        recent.set(thread, { state: "recent", text: renderExcerpt(excerpt) });
    } catch {
      // A partial history excerpt is not an authoritative read result.
    }
  }
  const links = new Map<string, PeerLink[]>();
  const moved = new Set<string>();
  for (const row of items) {
    if (!row.peerTarget || row.error) continue;
    const answer = row.turnKey && answers.get(row.turnKey);
    if (!answer) continue;
    const target = row.peerTarget;
    const current = links.get(answer) ?? [];
    if (
      !current.some(
        (link) =>
          (link.target.dispatchId || link.target.threadId) ===
          (target.dispatchId || target.threadId),
      )
    ) {
      const result = target.dispatchId && results.get(target.dispatchId);
      current.push({
        target,
        reply:
          result && result.thread === target.threadId
            ? result.value
            : recent.get(target.threadId),
      });
    }
    links.set(answer, current);
    moved.add(row.id);
  }
  return { links, moved };
}
