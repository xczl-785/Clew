export function pasteSummary(value: string) {
  const normalized = value.replace(/\r\n?/g, "\n");
  return {
    characters: Array.from(normalized).length,
    lines: normalized.split("\n").length,
  };
}
export function shouldFoldPaste(value: string) {
  const s = pasteSummary(value);
  return s.characters > 150 || s.lines >= 3;
}
