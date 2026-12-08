import { composerCopy } from "./composer-copy";
import { ComposerCandidatePopup } from "./ComposerCandidatePopup";
import {
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { DesktopAPI } from "../shared";
import { skillSourceLabel } from "./Extensions";
import { skillTokenAt, type SkillToken } from "./skill-completion";
import { Icon } from "./parts";

type Catalog = Awaited<ReturnType<DesktopAPI["skills"]>>;
type Skill = Catalog["items"][number];
const locationKey = (skill: Skill) =>
  JSON.stringify([skill.name, skill.source, skill.origin]);

function matchScore(value: string, query: string): number {
  const label = value.toLowerCase();
  if (label === query || !query) return 0;
  if (label.startsWith(query)) return 1;
  let position = 0;
  let gaps = 0;
  for (const character of query) {
    const at = label.indexOf(character, position);
    if (at < 0) return Infinity;
    gaps += at - position;
    position = at + character.length;
  }
  return 2 + gaps;
}

export function InlineSkills({
  projectId,
  inputRef,
  draft,
  bindings,
  onPick,
}: {
  projectId: string;
  inputRef: { current: HTMLTextAreaElement | null };
  draft: string;
  bindings: readonly { start: number; end: number }[];
  onPick: (
    token: SkillToken,
    skill: { id: string; name: string },
  ) => boolean | void;
}) {
  const listId = useId();
  const list = useRef<HTMLUListElement>(null);
  const [caret, setCaret] = useState<number>();
  const [dismissed, dismiss] = useState("");
  const [cursor, setCursor] = useState({ key: "", index: 0 });
  const [catalog, setCatalog] = useState<{
    projectId: string;
    value: Catalog | null;
  }>();

  const token =
    caret === undefined ? undefined : skillTokenAt(draft, caret, bindings);
  const key = token
    ? JSON.stringify([
        projectId,
        token.start,
        token.end,
        draft.slice(token.start, token.end),
        token.query,
      ])
    : "";
  const searching = !!token && key !== dismissed;
  const data = catalog?.projectId === projectId ? catalog.value : undefined;
  const query = token?.query.toLowerCase() ?? "";
  const { rows, duplicates, locations } = useMemo(() => {
    const ranked: { skill: Skill; score: number }[] = [];
    const duplicates = new Map<string, number>();
    const locations = new Map<string, number>();
    for (const skill of data?.items ?? []) {
      if (
        !skill.enabled ||
        !skill.id ||
        !/^[A-Za-z][A-Za-z0-9_-]{0,179}$/.test(skill.name)
      )
        continue;
      duplicates.set(skill.name, (duplicates.get(skill.name) ?? 0) + 1);
      const location = locationKey(skill);
      locations.set(location, (locations.get(location) ?? 0) + 1);
      const score = Math.min(
        matchScore(skill.name, query),
        matchScore(skill.displayName || skill.name, query),
      );
      if (Number.isFinite(score)) ranked.push({ skill, score });
    }
    ranked.sort((a, b) => a.score - b.score);
    return { rows: ranked.map(({ skill }) => skill), duplicates, locations };
  }, [data, query]);
  // An all-caps token could be a shell variable. Search it, but do not take
  // over the composer unless the catalog actually supplies a matching Skill.
  const open =
    searching &&
    ((query.length > 0 && rows.length > 0) ||
      !/^\$[A-Z][A-Z0-9_-]*$/.test(draft.slice(token.start, token.end)));
  const index = Math.min(
    cursor.key === key ? cursor.index : 0,
    rows.length - 1,
  );
  const optionId = open && index >= 0 ? listId + "-" + index : "";

  useLayoutEffect(() => {
    const el = inputRef.current;
    if (!el) return;
    let composing = false;
    const sync = () => {
      setCaret(
        !composing &&
          document.activeElement === el &&
          el.selectionStart === el.selectionEnd
          ? el.selectionStart
          : undefined,
      );
    };
    const startComposition = () => {
      composing = true;
      sync();
    };
    const endComposition = () => {
      composing = false;
      sync();
    };
    const events = ["input", "click", "select", "keyup", "focus", "blur"];
    for (const event of events) el.addEventListener(event, sync);
    el.addEventListener("compositionstart", startComposition);
    el.addEventListener("compositionend", endComposition);
    document.addEventListener("selectionchange", sync);
    sync();
    return () => {
      for (const event of events) el.removeEventListener(event, sync);
      el.removeEventListener("compositionstart", startComposition);
      el.removeEventListener("compositionend", endComposition);
      document.removeEventListener("selectionchange", sync);
    };
  }, [inputRef]);

  useEffect(() => {
    if (!token) dismiss("");
  }, [!!token]);

  useEffect(() => {
    setCatalog(undefined);
    if (!searching) return;
    let current = true;
    window.clew.skills(projectId).then(
      (value) => {
        if (current) setCatalog({ projectId, value });
      },
      () => {
        if (current) setCatalog({ projectId, value: null });
      },
    );
    return () => {
      current = false;
    };
  }, [searching, projectId]);

  useEffect(() => {
    const el = inputRef.current;
    if (!el || !optionId) return;
    el.setAttribute("aria-autocomplete", "list");
    el.setAttribute("aria-controls", listId);
    el.setAttribute("aria-activedescendant", optionId);
    const box = list.current;
    const option = document.getElementById(optionId);
    if (box && option) {
      const outer = box.getBoundingClientRect();
      const inner = option.getBoundingClientRect();
      if (inner.top < outer.top) box.scrollTop -= outer.top - inner.top;
      else if (inner.bottom > outer.bottom)
        box.scrollTop += inner.bottom - outer.bottom;
    }
    return () => {
      if (el.getAttribute("aria-controls") !== listId) return;
      el.removeAttribute("aria-autocomplete");
      el.removeAttribute("aria-controls");
      el.removeAttribute("aria-activedescendant");
    };
  }, [inputRef, listId, optionId]);

  const pick = (skill: Skill) => {
    const el = inputRef.current;
    if (
      !el ||
      !token ||
      el.value !== draft ||
      el.selectionStart !== caret ||
      el.selectionEnd !== caret
    )
      return;
    const insert =
      "$" + skill.name + (/^\s/u.test(draft.slice(token.end)) ? "" : " ");
    const next = draft.slice(0, token.start) + insert + draft.slice(token.end);
    if (onPick(token, { id: skill.id, name: skill.name }) === false) return;
    dismiss(key);
    requestAnimationFrame(() => {
      if (!el.isConnected || el.value !== next) return;
      el.focus();
      const position = token.start + insert.length;
      el.setSelectionRange(position, position);
    });
  };

  useLayoutEffect(() => {
    const el = inputRef.current;
    if (!el || !open) return;
    const pressed = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.isComposing ||
        event.keyCode === 229 ||
        el.value !== draft ||
        el.selectionStart !== caret ||
        el.selectionEnd !== caret
      )
        return;
      const plain =
        !event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey;
      const ctrl =
        event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey;
      const previous =
        (plain && event.key === "ArrowUp") || (ctrl && event.key === "p");
      const next =
        (plain && event.key === "ArrowDown") || (ctrl && event.key === "n");
      const choose = plain && (event.key === "Enter" || event.key === "Tab");
      if (!previous && !next && !choose && event.key !== "Escape") return;
      event.preventDefault();
      event.stopImmediatePropagation();
      if (event.key === "Escape") dismiss(key);
      else if (index >= 0) {
        if (choose) pick(rows[index]);
        else
          setCursor({
            key,
            index: (index + (next ? 1 : -1) + rows.length) % rows.length,
          });
      }
    };
    el.addEventListener("keydown", pressed, true);
    return () => el.removeEventListener("keydown", pressed, true);
  });

  if (!open) return null;
  const incomplete = data && (!data.complete || data.diagnosticCount > 0);
  const note =
    data === undefined
      ? composerCopy("正在读取技能…")
      : data === null
        ? composerCopy("无法读取技能。")
        : incomplete
          ? composerCopy("部分技能无法读取。")
          : rows.length === 0
            ? composerCopy("没有匹配的可用技能。")
            : "";
  return (
    <ComposerCandidatePopup inputRef={inputRef} test="inline-skills">
      <div className="ext-toolbar">
        <small>{composerCopy("技能")}</small>
      </div>
      {note && (
        <div role="status" className="ext-notice">
          {note}
        </div>
      )}
      {rows.length > 0 && (
        <ul
          ref={list}
          id={listId}
          role="listbox"
          aria-label={composerCopy("技能候选")}
        >
          {rows.map((skill, position) => {
            const name = skill.displayName || skill.name;
            const source = skillSourceLabel(skill.source);
            const duplicate = (duplicates.get(skill.name) ?? 0) > 1;
            const sameLocation = (locations.get(locationKey(skill)) ?? 0) > 1;
            const description = skill.shortDescription || skill.description;
            return (
              <li
                key={skill.id}
                id={listId + "-" + position}
                className="ext-candidate-option"
                role="option"
                aria-selected={position === index}
                onMouseDown={(event) => event.preventDefault()}
                onClick={() => pick(skill)}
              >
                <Icon n="layers" size={14} />
                <span className="ext-candidate-copy">
                  <strong>{name}</strong>
                  <small>
                    {"$" + skill.name + " · " + source}
                    {duplicate && skill.origin ? " · " + skill.origin : ""}
                    {sameLocation ? " · " + skill.id.slice(0, 8) : ""}
                    {description ? " · " + description : ""}
                  </small>
                </span>
              </li>
            );
          })}
        </ul>
      )}
    </ComposerCandidatePopup>
  );
}
