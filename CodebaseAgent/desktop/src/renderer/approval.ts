import type { Approval } from "./session";
export function approvalContext(a: Approval): {
  target: string;
  rights: string[];
} {
  const arg =
    a.arguments &&
    typeof a.arguments === "object" &&
    !Array.isArray(a.arguments)
      ? (a.arguments as Record<string, unknown>)
      : {};
  const scope =
    a.scope && typeof a.scope === "object"
      ? (a.scope as Record<string, unknown>)
      : {};
  // Strip invisible controls from the summary only; raw, escaped JSON stays available for inspection.
  const visible = (s: string) =>
    s.replace(/[\x00-\x1f\x7f\u202a-\u202e\u2066-\u2069]/g, "�");
  const short = (s: string) =>
    visible(s).slice(0, 200) + (s.length > 200 ? "…" : "");
  const rights: string[] = [];
  if (scope.unrestricted === true) rights.push("请求不受限执行");
  if (scope.network === true) rights.push("请求网络访问");
  if (Array.isArray(scope.readwrite) && scope.readwrite.length)
    rights.push("本次请求可读写 " + scope.readwrite.length + " 个路径");
  if (a.tool === "apply_patch" && typeof arg.patch === "string") {
    const patch = arg.patch.slice(0, 256 * 1024);
    const names = [
      ...new Set(
        Array.from(
          patch.matchAll(
            /^\*\*\* (?:Add File|Delete File|Update File|Move to): ([^\r\n]+)\r?$/gm,
          ),
          (m) => m[1],
        ),
      ),
    ];
    if (names.length)
      return {
        target:
          "改动 " +
          short(names[0]) +
          (names.length > 1 ? "，另 " + (names.length - 1) + " 个目标" : "") +
          (patch.length < arg.patch.length ? "（摘要已截断）" : ""),
        rights,
      };
  }
  if (typeof arg.path === "string" && arg.path)
    return { target: short(arg.path), rights };
  const raw = arg.command ?? arg.cmd;
  const cmd =
    typeof raw === "string"
      ? raw
      : Array.isArray(raw) && raw.every((x) => typeof x === "string")
        ? raw.join(" ")
        : "";
  return { target: cmd ? "命令：" + short(cmd) : "", rights };
}
