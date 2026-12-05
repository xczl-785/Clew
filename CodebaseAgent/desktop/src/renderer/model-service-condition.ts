import type { ModelSetup } from "../shared";

type ConnectionEvidence = Pick<
  ModelSetup["services"][number],
  "authKind" | "backend" | "connected" | "credentialStatus" | "probeAvailable"
>;

// The service setup page describes facts about the local connection, not
// whether a provider request would succeed. No probe is required to list a
// configured service normally; actual credential/request failures keep their
// own feedback at the operation that observes them.
export function serviceCondition(service: ConnectionEvidence): {
  group: "available" | "attention";
  label?: string;
} {
  if (service.authKind === "google_adc") return { group: "available" };
  if (service.authKind === "none" && service.backend !== "custom")
    return { group: "attention", label: "已断开，可重新连接" };
  switch (service.credentialStatus) {
    case "env_missing":
      return { group: "attention", label: "当前进程缺少环境变量凭据" };
    case "siwc_signed_out":
    case "siwc_identity_only":
    case "siwc_needs_login":
      return { group: "attention" }; // Render the account's specific reason.
    case "siwc_refresh_uncertain":
    case "siwc_unavailable":
    case "siwc_unsupported":
      return { group: "attention" }; // Render the specific account action, not a generic verdict.
    case "siwc_ready":
      return { group: "available" };
    case "not_required":
      if (service.authKind === "none" && service.connected !== false)
        return { group: "available" };
      break;
    case "unverified":
      if (service.authKind === "environment" && service.probeAvailable)
        return { group: "available" };
      break;
    case "protected_configured":
      return { group: "available" };
  }
  if (service.authKind === "protected")
    return { group: "attention", label: "此平台暂不支持读取已保存的 API Key" };
  return { group: "attention", label: "请检查服务连接配置" };
}
