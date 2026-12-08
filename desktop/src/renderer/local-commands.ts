// Same lexical surface as the TUI. A slash in prose/path is not a command.
export const localCommands = [
  { name: "/agents", aliases: [], label: "子代理" },
  {
    name: "/sessions",
    aliases: ["/session", "/list", "/resume", "/continue"],
    label: "会话列表",
  },
  { name: "/new", aliases: ["/clear"], label: "新对话" },
  { name: "/models", aliases: ["/model"], label: "模型与接入" },
  { name: "/configure", aliases: [], label: "模型配置" },
  { name: "/settings", aliases: [], label: "设置" },
  { name: "/language", aliases: [], label: "语言设置" },
  { name: "/skills", aliases: [], label: "技能" },
  { name: "/mcp", aliases: [], label: "MCP 服务" },
  { name: "/usage", aliases: [], label: "用量" },
  { name: "/permissions", aliases: [], label: "权限" },
  { name: "/compact", aliases: [], label: "压缩当前会话" },
];
export function localCommand(
  input: string,
):
  | { kind: "text" }
  | { kind: "command"; name: string }
  | { kind: "unknown"; token: string } {
  if (input.startsWith(" ") || input.includes("\n")) return { kind: "text" };
  input = input.trim();
  if (!input.startsWith("/")) return { kind: "text" };
  const token = input.slice(1).split(/\s/, 1)[0];
  if (!token || token.includes("/")) return { kind: "text" };
  const exact = localCommands.find(
    (x) => x.name === input.trim() || x.aliases.includes(input.trim()),
  );
  return exact
    ? { kind: "command", name: exact.name }
    : { kind: "unknown", token: "/" + token };
}
export function commandCandidates(input: string) {
  if (
    !input.startsWith("/") ||
    input.includes("\n") ||
    /\s/.test(input) ||
    input.slice(1).includes("/")
  )
    return [];
  const q = input.toLowerCase();
  return localCommands.filter(
    (c) => c.name.startsWith(q) || c.aliases.some((a) => a.startsWith(q)),
  );
}
