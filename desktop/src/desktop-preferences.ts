export const sendKeys = ["enter", "multiline_modifier", "modifier"] as const;
export type SendKey = (typeof sendKeys)[number];
export type FollowUp = "steer" | "queue";
export const uiFont = { min: 12, max: 22, default: 14 } as const;
export const codeFont = { min: 10, max: 22, default: 12 } as const;

export function primaryKey(mac: boolean): string {
  return mac ? "⌘" : "Ctrl";
}

export function sendKeyLabel(choice: SendKey, mac: boolean): string {
  if (choice === "enter") return "Enter 发送 · Shift + Enter 换行";
  const modified = `${primaryKey(mac)} + Enter 发送`;
  return choice === "modifier"
    ? `${modified} · Enter 换行`
    : `单行 Enter 发送 · 多行 ${modified}`;
}

export function submitsComposer(
  e: Pick<
    KeyboardEvent,
    | "key"
    | "shiftKey"
    | "altKey"
    | "metaKey"
    | "ctrlKey"
    | "isComposing"
    | "keyCode"
    | "repeat"
  >,
  choice: SendKey,
  mac: boolean,
  draft: string,
): boolean {
  if (
    e.key !== "Enter" ||
    e.shiftKey ||
    e.altKey ||
    e.isComposing ||
    e.keyCode === 229 ||
    e.repeat ||
    (mac ? e.ctrlKey : e.metaKey)
  )
    return false;
  if (mac ? e.metaKey : e.ctrlKey) return true;
  return (
    choice === "enter" ||
    (choice === "multiline_modifier" && !/[\r\n]/.test(draft))
  );
}
