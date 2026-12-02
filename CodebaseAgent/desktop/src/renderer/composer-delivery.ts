import type { ShellUI, PendingDesktopInput } from "../shared";
import type { DraftSkill } from "../draft-skills";
export type ComposerDraft = { text: string; skills?: DraftSkill[] };

/** Keep byte-for-byte text (including whitespace) and token identity when joining drafts. */
export function joinDrafts(parts: ComposerDraft[]): ComposerDraft {
  let text = "";
  const skills: DraftSkill[] = [];
  for (const part of parts.filter((p) => p.text.length)) {
    if (text.length) text += "\n";
    const offset = text.length;
    for (const s of part.skills ?? [])
      skills.push({ ...s, start: s.start + offset, end: s.end + offset });
    text += part.text;
  }
  return { text, skills: skills.length ? skills : undefined };
}
export function reserveInput(
  state: ShellUI,
  key: string,
  input: PendingDesktopInput,
  consumeDraft = true,
): ShellUI {
  const list = state.pendingInputs?.[key] ?? [];
  if (list.length >= 32)
    throw Error("此会话有过多尚未确认的输入，请等待回执。");
  if (list.some((x) => x.id === input.id)) throw Error("duplicate_input_id");
  const drafts = { ...state.drafts },
    draftSkills = { ...state.draftSkills };
  if (consumeDraft && drafts[key] === input.text) {
    delete drafts[key];
    delete draftSkills[key];
  }
  return {
    ...state,
    drafts,
    draftSkills,
    pendingInputs: { ...state.pendingInputs, [key]: [...list, input] },
  };
}
export function recordInput(
  state: ShellUI,
  sessionId: string,
  id: string,
): ShellUI {
  const pendingInputs = { ...state.pendingInputs };
  let changed = false;
  for (const [key, list] of Object.entries(pendingInputs)) {
    const next = list.filter((x) => x.sessionId !== sessionId || x.id !== id);
    if (next.length === list.length) continue;
    changed = true;
    if (next.length) pendingInputs[key] = next;
    else delete pendingInputs[key];
  }
  return changed ? { ...state, pendingInputs } : state;
}
/** A terminal fact (not an interrupt request) returns only unreconciled input. */
export function recoverDelivery(
  state: ShellUI,
  sessionId: string | null,
  queueKey?: string,
  onlyId?: string,
): ShellUI {
  const pendingInputs = { ...state.pendingInputs },
    drafts = { ...state.drafts },
    draftSkills = { ...state.draftSkills },
    queuedDrafts = { ...state.queuedDrafts },
    queuedSkills = { ...state.queuedSkills },
    queuedKinds = { ...state.queuedKinds };
  const keys = new Set(Object.keys(pendingInputs));
  if (queueKey) keys.add(queueKey);
  for (const key of keys) {
    const list = pendingInputs[key] ?? [];
    const match = list.filter(
      (x) => x.sessionId === sessionId && (!onlyId || x.id === onlyId),
    );
    const queued =
      key === queueKey
        ? (queuedDrafts[key] ?? []).flatMap((text, i) =>
            queuedKinds[key]?.[i] === "compact"
              ? []
              : [{ text, skills: queuedSkills[key]?.[i], index: i }],
          )
        : [];
    if (!match.length && !queued.length) continue;
    const existing = { text: drafts[key] ?? "", skills: draftSkills[key] };
    const parts: ComposerDraft[] = [];
    let pendingCount = 0,
      queueCount = 0;
    for (const item of [...match, ...queued]) {
      const candidate = joinDrafts([...parts, item, existing]);
      if (
        candidate.text.length > 260000 ||
        (candidate.skills?.length ?? 0) > 64
      )
        break;
      parts.push(item);
      if (pendingCount < match.length) pendingCount++;
      else queueCount++;
    }
    if (!parts.length) continue; // All copies remain explicitly recoverable. Never truncate.
    const taken = new Set(match.slice(0, pendingCount));
    const remaining = list.filter((x) => !taken.has(x));
    if (remaining.length) pendingInputs[key] = remaining;
    else delete pendingInputs[key];
    const combined = joinDrafts([...parts, existing]);
    drafts[key] = combined.text;
    if (combined.skills) draftSkills[key] = combined.skills;
    else delete draftSkills[key];
    if (key === queueKey) {
      const removed = new Set(queued.slice(0, queueCount).map((q) => q.index));
      const texts = state.queuedDrafts?.[key] ?? [];
      const indices = texts.map((_, i) => i).filter((i) => !removed.has(i));
      if (indices.length) {
        queuedDrafts[key] = indices.map((i) => texts[i]);
        queuedKinds[key] = indices.map(
          (i) => state.queuedKinds?.[key]?.[i] ?? "text",
        );
        queuedSkills[key] = indices.map(
          (i) => state.queuedSkills?.[key]?.[i] ?? [],
        );
      } else {
        delete queuedDrafts[key];
        delete queuedKinds[key];
        delete queuedSkills[key];
      }
    }
  }
  return {
    ...state,
    pendingInputs,
    drafts,
    draftSkills,
    queuedDrafts,
    queuedSkills,
    queuedKinds,
  };
}
export function recoverAfterRestart(state: ShellUI): ShellUI {
  const sessions = new Set(
    Object.values(state.pendingInputs ?? {})
      .flat()
      .map((x) => x.sessionId),
  );
  for (const sid of sessions) state = recoverDelivery(state, sid);
  return state;
}

/** Exactly the TUI's cancelled-only ordinary Steer salvage. The replacement is a start,
 * so another cancellation cannot loop. Queued tasks never participate in this merge. */
export function cancelledSteer(
  state: ShellUI,
  sessionId: string,
  newId: string,
) {
  for (const [key, list] of Object.entries(state.pendingInputs ?? {})) {
    const candidates = list.filter(
      (x) => x.sessionId === sessionId && x.isSteer,
    );
    if (!candidates.length) continue;
    const draft = joinDrafts(candidates);
    if (draft.text.length > 128 * 1024 || (draft.skills?.length ?? 0) > 64)
      return; // safely recover rather than send an oversized combined command
    const input: PendingDesktopInput = {
      ...draft,
      id: candidates.length === 1 ? candidates[0].id : newId,
      sessionId,
      isSteer: false,
    };
    let next = state;
    for (const old of candidates) next = recordInput(next, sessionId, old.id);
    // Don't clear a coincidentally equal draft typed after the original send.
    next = {
      ...next,
      pendingInputs: {
        ...next.pendingInputs,
        [key]: [...(next.pendingInputs?.[key] ?? []), input],
      },
    };
    return { state: next, key, input };
  }
}
