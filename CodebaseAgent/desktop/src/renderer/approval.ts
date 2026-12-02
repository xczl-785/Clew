import type { Approval } from "./session";

// The host-computed scope belongs to this pending request. Never substitute
// the model's raw additional_permissions argument for this projection.
export function approvalHostScope(value: unknown) {
  const source =
    value && typeof value === "object" && !Array.isArray(value)
      ? (value as Record<string, unknown>)
      : {};
  const readwrite: string[] = Array.isArray(source.readwrite)
    ? source.readwrite.filter(
        (path): path is string => typeof path === "string" && path.length > 0,
      )
    : [];
  return {
    readwrite,
    network: source.network === true,
    unrestricted: source.unrestricted === true,
  };
}

const invisiblePath =
  /[\x00-\x1f\x7f-\x9f\u061c\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff]/u;

// Preserve the exact value in ordinary paths, including Windows separators.
// Mark a rare line with controls as escaped, and escape its literal
// backslashes as well so the transformation of that line is unambiguous.
export function scopePathDisplay(
  path: string,
  escapedLabel = "〔控制字符已转义〕 ",
) {
  if (!invisiblePath.test(path)) return path;
  return (
    escapedLabel +
    path
      .replace(/\\/g, "\\\\")
      .replace(new RegExp(invisiblePath.source, "gu"), (char) => {
        return "\\u" + char.charCodeAt(0).toString(16).padStart(4, "0");
      })
  );
}
export function approvalContext(
  a: Approval,
  t: (zh: string, en: string, hant: string) => string = (zh) => zh,
): {
  target: string;
  rights: string[];
} {
  const arg =
    a.arguments &&
    typeof a.arguments === "object" &&
    !Array.isArray(a.arguments)
      ? (a.arguments as Record<string, unknown>)
      : {};
  const scope = approvalHostScope(a.scope);
  // Strip invisible controls from the summary only; raw, escaped JSON stays available for inspection.
  const visible = (s: string) =>
    s.replace(/[\x00-\x1f\x7f\u202a-\u202e\u2066-\u2069]/g, "�");
  const short = (s: string) =>
    visible(s).slice(0, 200) + (s.length > 200 ? "…" : "");
  const rights: string[] = [];
  if (scope.unrestricted === true)
    rights.push(
      t("请求不受限执行", "Unrestricted execution requested", "請求不受限執行"),
    );
  if (scope.network === true)
    rights.push(t("请求网络访问", "Network access requested", "請求網路存取"));
  if (scope.readwrite.length)
    rights.push(
      t(
        `本次请求可读写 ${scope.readwrite.length} 个路径`,
        `Read/write access requested for ${scope.readwrite.length} ${scope.readwrite.length === 1 ? "path" : "paths"}`,
        `本次請求可讀寫 ${scope.readwrite.length} 個路徑`,
      ),
    );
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
          t("改动 ", "Change ", "改動 ") +
          short(names[0]) +
          (names.length > 1
            ? t(
                `，另 ${names.length - 1} 个目标`,
                `, plus ${names.length - 1} other ${names.length === 2 ? "target" : "targets"}`,
                `，另 ${names.length - 1} 個目標`,
              )
            : "") +
          (patch.length < arg.patch.length
            ? t("（摘要已截断）", " (summary truncated)", "（摘要已截斷）")
            : ""),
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
  return {
    target: cmd ? t("命令：", "Command: ", "命令：") + short(cmd) : "",
    rights,
  };
}
