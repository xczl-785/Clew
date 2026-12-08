import type { DesktopSkillReference } from "./shared";

export type DraftRange = { start: number; end: number };
export type DraftSkill = DesktopSkillReference & DraftRange;

export const MAX_DRAFT_SKILLS = 64;

function matches(text: string, skill: DraftSkill) {
  return (
    text.slice(skill.start, skill.end) === "$" + skill.name &&
    !/^[\p{L}\p{N}_-]/u.test(text.slice(skill.end))
  );
}

export function checkedDraftSkills(text: string, raw: unknown): DraftSkill[] {
  if (!Array.isArray(raw) || raw.length > MAX_DRAFT_SKILLS)
    throw Error("invalid_draft_skills");
  const skills: DraftSkill[] = [];
  let end = 0;
  for (const skill of raw) {
    if (
      !skill ||
      typeof skill.id !== "string" ||
      !/^[a-f0-9]{64}$/.test(skill.id) ||
      typeof skill.name !== "string" ||
      !/^[a-zA-Z][a-zA-Z0-9_-]{0,179}$/.test(skill.name) ||
      !Number.isInteger(skill.start) ||
      !Number.isInteger(skill.end) ||
      skill.start < end ||
      skill.end > text.length ||
      !matches(text, skill)
    )
      throw Error("invalid_draft_skill");
    skills.push({
      id: skill.id,
      name: skill.name,
      start: skill.start,
      end: skill.end,
    });
    end = skill.end;
  }
  return skills;
}

/** Recover the edit from an explicit range or the caret after a native input. */
export function draftEdit(
  before: string,
  after: string,
  range?: DraftRange,
  caret?: number,
): DraftRange {
  if (
    range &&
    after.startsWith(before.slice(0, range.start)) &&
    after.endsWith(before.slice(range.end)) &&
    after.length >= range.start + before.length - range.end
  )
    return range;
  const suffix = caret === undefined ? "" : after.slice(caret);
  const endHint =
    caret !== undefined && before.endsWith(suffix)
      ? before.length - suffix.length
      : undefined;
  let start = 0;
  const shared =
    endHint === undefined
      ? Math.min(before.length, after.length)
      : Math.min(endHint, caret!);
  while (start < shared && before[start] === after[start]) start++;
  if (endHint !== undefined) return { start, end: endHint };
  let end = before.length;
  let next = after.length;
  while (end > start && next > start && before[end - 1] === after[next - 1]) {
    end--;
    next--;
  }
  return { start, end };
}

export function editDraftSkills(
  skills: readonly DraftSkill[],
  after: string,
  edit: DraftRange,
  delta: number,
): DraftSkill[] {
  return skills.flatMap((skill) => {
    const next =
      skill.end <= edit.start
        ? skill
        : skill.start >= edit.end
          ? { ...skill, start: skill.start + delta, end: skill.end + delta }
          : undefined;
    return next && matches(after, next) ? [next] : [];
  });
}

export const draftSkillReferences = (
  skills: readonly DraftSkill[] | undefined,
) =>
  skills?.length ? skills.map(({ id, name }) => ({ id, name })) : undefined;

/** Only remove explicitly selected, still-valid references, just like TUI /skills clear. */
export function clearDraftSkills(text: string, skills: readonly DraftSkill[]) {
  for (const skill of [...skills].sort((a, b) => b.start - a.start)) {
    if (matches(text, skill))
      text = text.slice(0, skill.start) + text.slice(skill.end);
  }
  return text;
}
