import { composerCopy } from "./composer-copy";
import type { Settings } from "../shared";

type Profile = Settings["profiles"][number];

const labels: Record<string, string> = {
  none: "关闭",
  service_default: "默认",
  minimal: "极低",
  low: "低",
  medium: "中",
  high: "高",
  xhigh: "很高",
  max: "最高",
  enabled: "开启",
};

export function reasoningLabel(value: string) {
  return Object.hasOwn(labels, value)
    ? composerCopy(labels[value])
    : value || composerCopy("未报告");
}

export function reasoningValue(policy: unknown): string {
  if (typeof policy === "string") return policy;
  if (typeof policy !== "object" || policy === null) return "";
  const p = policy as { mode?: unknown; effort?: unknown };
  if (p.mode === "off") return "none";
  if (p.mode === "service_default") return "service_default";
  if (p.mode === "enabled")
    return typeof p.effort === "string" && p.effort ? p.effort : "enabled";
  return "";
}

export function reasoningOptions(profile?: Profile): string[] {
  // An explicitly empty new projection is authoritative. The old level-only
  // projection is kept only for fixtures or an older compatible sidecar.
  return (
    profile?.reasoningChoices?.map((choice) => choice.value) ??
    profile?.reasoningLevels ??
    []
  );
}
