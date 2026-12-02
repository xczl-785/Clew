import { primaryKey, sendKeyLabel, type SendKey } from "../desktop-preferences";

export function settingsQuery(text: string) {
  return text.normalize("NFKC").trim().toLowerCase();
}

export function filterArchiveTitles<T extends { title: string }>(
  rows: readonly T[],
  query: string,
): readonly T[] {
  const needle = settingsQuery(query);
  return needle
    ? rows.filter(({ title }) => settingsQuery(title).includes(needle))
    : rows;
}

type Shortcut = {
  command: string;
  explanation: string;
  bindings: readonly (readonly string[])[];
};

export function settingsShortcuts(
  mac: boolean,
  sendKey: SendKey,
  translate: (key: string) => string = (key) => key,
): Shortcut[] {
  const mod = primaryKey(mac);
  return [
    {
      command: "查找会话",
      explanation: "搜索本机项目的标题与最初提问",
      bindings: [[mod, "K"]],
    },
    {
      command: "在当前会话查找",
      explanation: "在打开的会话中查找内容",
      bindings: [[mod, "F"]],
    },
    {
      command: "显示或隐藏侧栏",
      explanation: "切换项目与会话列表",
      bindings: [[mod, "B"]],
    },
    {
      command: "打开设置",
      explanation: "从工作台查看本机与工作区设置",
      bindings: [[mod, ","]],
    },
    {
      command: "关闭当前面板",
      explanation: "作用于当前焦点所在的面板",
      bindings: [["Esc"]],
    },
    {
      command: "提交消息",
      explanation: sendKeyLabel(sendKey, mac),
      bindings:
        sendKey === "modifier" ? [[mod, "Enter"]] : [["Enter"], [mod, "Enter"]],
    },
    {
      command: "输入框换行",
      explanation:
        sendKey === "multiline_modifier"
          ? "已有多行时，直接按 Enter 也会换行"
          : "在草稿中插入新的一行",
      bindings:
        sendKey === "enter"
          ? [["Shift", "Enter"]]
          : [["Enter"], ["Shift", "Enter"]],
    },
  ].map((row) => ({
    ...row,
    command: translate(row.command),
    explanation: translate(row.explanation),
  }));
}

// Normalize written or pasted chords, not DOM key events. Keep Command and
// Control distinct so a query cannot imply an inactive platform binding.
function canonicalKeys(text: string) {
  let tail = settingsQuery(text).replace(/[+\s]+/gu, "");
  const parts: string[] = [];
  const modifiers = [
    [/^(command|cmd|meta|⌘)/u, "cmd"],
    [/^(control|ctrl|⌃)/u, "ctrl"],
    [/^(shift|⇧)/u, "shift"],
  ] as const;
  for (let match = true; match;) {
    match = false;
    for (const [alias, key] of modifiers) {
      const prefix = alias.exec(tail);
      if (!prefix) continue;
      parts.push(key);
      tail = tail.slice(prefix[0].length);
      match = true;
      break;
    }
  }
  if (/^(return|enter|↵|⏎)$/u.test(tail)) tail = "enter";
  if (tail === "escape") tail = "esc";
  if (tail === "comma") tail = ",";
  parts.sort();
  return tail ? [...parts, tail] : parts;
}

export function filterSettingsShortcuts(rows: Shortcut[], raw: string) {
  const query = settingsQuery(raw);
  if (!query) return rows;
  const keys = canonicalKeys(query);
  return rows.filter(
    ({ command, bindings }) =>
      settingsQuery(command).includes(query) ||
      (keys.length > 0 &&
        bindings.some((binding) => {
          const known = canonicalKeys(binding.join("+"));
          return keys.length === 1 &&
            ["cmd", "ctrl", "shift"].includes(keys[0]!)
            ? known.includes(keys[0]!)
            : keys.join("+") === known.join("+");
        })),
  );
}
