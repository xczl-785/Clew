export type SkillToken = { start: number; end: number; query: string };

function isProse(draft: string, marker: number) {
  const lines = draft.slice(0, marker).split("\n");
  let fence: string | undefined;
  for (const line of lines.slice(0, -1)) {
    const run = line.trimStart().match(/^(`{3,}|~{3,})/)?.[0];
    if (!run) continue;
    if (!fence) fence = run;
    else if (run[0] === fence[0] && run.length >= fence.length)
      fence = undefined;
  }
  const line = lines.at(-1) ?? "";
  if (fence || /^(?:[ \t]*[>]| {4}|\t|[ \t]*(?:`{3,}|~{3,}))/.test(line))
    return false;

  let code = 0;
  let quote: string | undefined;
  let previous = "";
  // Delimiter runs count as a unit, so one backtick inside a paired run is inert.
  for (const ch of line.match(/\\[\s\S]|`+|[\s\S]/g) ?? []) {
    if (ch.startsWith("\\") && ch.length > 1) {
      previous = ch.at(-1) ?? "";
      continue;
    }
    if (ch[0] === "`") {
      if (code === 0) code = ch.length;
      else if (code === ch.length) code = 0;
    } else if (code === 0) {
      if (quote === ch) quote = undefined;
      else if (!quote) {
        quote =
          ch === "“"
            ? "”"
            : ch === "‘"
              ? "’"
              : ch === "「"
                ? "」"
                : (ch === '"' || ch === "'") && !/[a-z\d]/i.test(previous)
                  ? ch
                  : undefined;
      }
    }
    previous = ch.at(-1) ?? "";
  }
  return code === 0 && quote === undefined;
}

export function skillTokenAt(
  draft: string,
  caret: number,
  bindings: readonly { start: number; end: number }[] = [],
): SkillToken | undefined {
  const before = draft.slice(0, caret);
  const prefix = before.match(/\$([\p{L}\p{N}_-]*)$/u);
  if (!prefix) return undefined;
  const start = caret - prefix[0].length;
  // A file completion owns its whitespace-delimited token, including any $ in
  // a filename. Keep the two popup key handlers mutually exclusive.
  const lead = draft.slice(0, start);
  if (/[a-z\d_$\\]$/i.test(lead) || /(?:^|\s)@\S*$/.test(lead))
    return undefined;
  const suffix = draft.slice(caret).match(/^[\p{L}\p{N}_-]*/u)?.[0] ?? "";
  const end = caret + suffix.length;
  const name = prefix[1] + suffix;
  // Like the TUI, leave currency, environment variables and shell forms literal.
  if (
    (name && (!/^\p{L}/u.test(name) || /^[A-Z\d_-]+$/.test(name))) ||
    /[{(]/.test(draft[end] ?? "") ||
    bindings.some((binding) => binding.start < end && start < binding.end) ||
    !isProse(draft, start)
  )
    return undefined;
  return { start, end, query: prefix[1] };
}
