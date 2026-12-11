import type {
  ShellUI,
  PendingDesktopInput,
  QueuedSteerClaim,
  ImageAttachmentRef,
} from "../shared";
import type { DraftSkill } from "../draft-skills";
import { decodeBrowserAnnotations } from "./browser-annotation-delivery";
export type ComposerDraft = {
  text: string;
  skills?: DraftSkill[];
  images?: ImageAttachmentRef[];
};

export type DesktopQueueItem = ComposerDraft & {
  id: string;
  kind: "text" | "compact" | "annotation";
};
type QueueSteerScope = Omit<QueuedSteerClaim, "id" | "uncertain">;

/** Upgrade old persisted queues at hydration, before any row can be operated on. */
export function assignQueueIds(state: ShellUI, create: () => string): ShellUI {
  const queuedIds = { ...state.queuedIds };
  for (const [key, rows] of Object.entries(state.queuedDrafts ?? {}))
    if (!queuedIds[key]) queuedIds[key] = rows.map(create);
  return { ...state, queuedIds };
}

export function queueItems(state: ShellUI, key: string): DesktopQueueItem[] {
  return (state.queuedDrafts?.[key] ?? []).map((text, i) => ({
    id: state.queuedIds![key][i],
    text,
    skills: state.queuedSkills?.[key]?.[i],
    images: state.queuedImages?.[key]?.[i],
    kind: state.queuedKinds?.[key]?.[i] ?? "text",
  }));
}

export function withQueue(
  state: ShellUI,
  key: string,
  rows: DesktopQueueItem[],
): ShellUI {
  const queuedDrafts = { ...state.queuedDrafts };
  const queuedSkills = { ...state.queuedSkills };
  const queuedKinds = { ...state.queuedKinds };
  const queuedIds = { ...state.queuedIds };
  const queuedImages = { ...state.queuedImages };
  if (rows.length) {
    queuedDrafts[key] = rows.map((row) => row.text);
    if (rows.some((row) => row.skills?.length))
      queuedSkills[key] = rows.map((row) => row.skills ?? []);
    else delete queuedSkills[key];
    queuedKinds[key] = rows.map((row) => row.kind);
    queuedIds[key] = rows.map((row) => row.id);
    if (rows.some((row) => row.images?.length))
      queuedImages[key] = rows.map((row) => row.images ?? []);
    else delete queuedImages[key];
  } else {
    delete queuedDrafts[key];
    delete queuedSkills[key];
    delete queuedKinds[key];
    delete queuedIds[key];
    delete queuedImages[key];
  }
  return {
    ...state,
    queuedDrafts,
    queuedSkills,
    queuedKinds,
    queuedIds,
    queuedImages,
  };
}

/** An explicit annotation send may start its own empty lane, not re-arm
 * unrelated queue items the user previously stopped. */
export function armAnnotationQueue(
  armed: boolean,
  wasArmed: boolean,
  wasEmpty: boolean,
  firstId: string | undefined,
  inputId: string,
) {
  return armed || (!wasArmed && wasEmpty && firstId === inputId);
}

export function claimQueueSteer(
  state: ShellUI,
  key: string,
  id: string,
  scope: QueueSteerScope,
): ShellUI {
  if (
    state.queuedSteers?.[key] ||
    !queueItems(state, key).some((row) => row.id === id && row.kind === "text")
  )
    return state;
  return {
    ...state,
    queuedSteers: { ...state.queuedSteers, [key]: { ...scope, id } },
  };
}

export function sameQueueSteer(a: QueuedSteerClaim, b: QueuedSteerClaim) {
  return (
    a.id === b.id &&
    a.connection === b.connection &&
    a.thread === b.thread &&
    a.session === b.session &&
    a.turn === b.turn
  );
}

export function settleQueueSteer(
  state: ShellUI,
  key: string,
  expected: QueuedSteerClaim,
  outcome: "recorded" | "not_recorded" | "uncertain",
): ShellUI {
  const claim = state.queuedSteers?.[key];
  if (!claim || !sameQueueSteer(claim, expected)) return state;
  const queuedSteers = { ...state.queuedSteers };
  if (outcome === "uncertain")
    queuedSteers[key] = { ...claim, uncertain: true };
  else delete queuedSteers[key];
  const next = { ...state, queuedSteers };
  return outcome === "recorded"
    ? withQueue(
        next,
        key,
        queueItems(next, key).filter((row) => row.id !== claim.id),
      )
    : next;
}

export function queueSteerAfterRestart(state: ShellUI): ShellUI {
  for (const [key, claim] of Object.entries(state.queuedSteers ?? {}))
    state = settleQueueSteer(state, key, claim, "uncertain");
  return state;
}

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
  if (list.length >= 32) throw Error("pending_input_capacity");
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
  recoverAnnotations = true,
): ShellUI {
  for (const [key, list] of Object.entries(state.pendingInputs ?? {})) {
    const units = list.filter(
      (item) =>
        item.sessionId === sessionId &&
        (!onlyId || item.id === onlyId) &&
        (!item.annotation || recoverAnnotations) &&
        (item.images?.length ||
          item.annotation ||
          decodeBrowserAnnotations(item.text)),
    );
    if (!units.length) continue;
    const queue = queueItems(state, key);
    // Keep image-bearing and explicitly encoded annotation inputs indivisible.
    // The decoded text is presentation data, never the legacy annotation grant.
    // A full queue leaves the pending copies recoverable rather than truncating.
    if (queue.length + units.length > 32) continue;
    state = withQueue(state, key, [
      ...units.map((item) => ({
        ...item,
        kind: item.annotation ? ("annotation" as const) : ("text" as const),
      })),
      ...queue,
    ]);
    for (const item of units) state = recordInput(state, sessionId!, item.id);
  }
  const pendingInputs = { ...state.pendingInputs },
    drafts = { ...state.drafts },
    draftSkills = { ...state.draftSkills },
    queuedDrafts = { ...state.queuedDrafts },
    queuedSkills = { ...state.queuedSkills },
    queuedKinds = { ...state.queuedKinds },
    queuedIds = { ...state.queuedIds },
    queuedImages = { ...state.queuedImages };
  const keys = new Set(Object.keys(pendingInputs));
  if (queueKey) keys.add(queueKey);
  for (const key of keys) {
    const list = pendingInputs[key] ?? [];
    const match = list.filter(
      (x) =>
        x.sessionId === sessionId &&
        (!onlyId || x.id === onlyId) &&
        !x.images?.length &&
        !x.annotation &&
        !decodeBrowserAnnotations(x.text),
    );
    const queued =
      key === queueKey &&
      !state.queuedSteers?.[key] &&
      !state.queuedImages?.[key]?.some((refs) => refs.length) &&
      !state.queuedDrafts?.[key]?.some((text) => decodeBrowserAnnotations(text))
        ? (queuedDrafts[key] ?? []).flatMap((text, i) =>
            queuedKinds[key]?.[i] === "compact" ||
            queuedKinds[key]?.[i] === "annotation"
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
    if (key === queueKey && !state.queuedSteers?.[key]) {
      const removed = new Set(queued.slice(0, queueCount).map((q) => q.index));
      const texts = state.queuedDrafts?.[key] ?? [];
      const indices = texts.map((_, i) => i).filter((i) => !removed.has(i));
      if (indices.length) {
        queuedDrafts[key] = indices.map((i) => texts[i]);
        if (queuedIds[key])
          queuedIds[key] = indices.map((i) => queuedIds[key][i]);
        queuedKinds[key] = indices.map(
          (i) => state.queuedKinds?.[key]?.[i] ?? "text",
        );
        if (queuedImages[key])
          queuedImages[key] = indices.map(
            (i) => state.queuedImages?.[key]?.[i] ?? [],
          );
        queuedSkills[key] = indices.map(
          (i) => state.queuedSkills?.[key]?.[i] ?? [],
        );
      } else {
        delete queuedDrafts[key];
        delete queuedKinds[key];
        delete queuedSkills[key];
        delete queuedIds[key];
        delete queuedImages[key];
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
    queuedIds,
    queuedImages,
  };
}
export function recoverAfterRestart(state: ShellUI): ShellUI {
  const sessions = new Set(
    Object.values(state.pendingInputs ?? {})
      .flat()
      .map((x) => x.sessionId),
  );
  for (const sid of sessions)
    state = recoverDelivery(state, sid, undefined, undefined, false);
  return state;
}

/** Exactly the TUI's cancelled-only ordinary Steer salvage. The replacement is a start,
 * so another cancellation cannot loop. Queued tasks never participate in this merge. */
export function cancelledSteer(
  state: ShellUI,
  sessionId: string,
  newId: string,
  canResendImages: (input: PendingDesktopInput) => boolean = () => false,
) {
  for (const [key, list] of Object.entries(state.pendingInputs ?? {})) {
    const candidates = list.filter(
      (x) => x.sessionId === sessionId && x.isSteer,
    );
    if (!candidates.length) continue;
    // Multiple independent inputs cannot be joined around a versioned suffix.
    // Let ordinary recovery retain them as separate queue units instead.
    if (
      candidates.length > 1 &&
      candidates.some((item) => decodeBrowserAnnotations(item.text))
    )
      return;
    const images = candidates.flatMap((item) => item.images ?? []);
    if (
      images.length > 4 ||
      candidates.some((item) => item.images?.length && !canResendImages(item))
    )
      return;
    const draft = joinDrafts(candidates);
    if (draft.text.length > 128 * 1024 || (draft.skills?.length ?? 0) > 64)
      return; // safely recover rather than send an oversized combined command
    const input: PendingDesktopInput = {
      ...draft,
      ...(images.length ? { images } : {}),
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
    return { state: next, key, input, sources: candidates };
  }
}
