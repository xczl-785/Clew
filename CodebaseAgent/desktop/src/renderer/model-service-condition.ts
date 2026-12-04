import type { ModelSetup } from "../shared";

type ConnectionEvidence = Pick<
  ModelSetup["services"][number],
  "authKind" | "backend" | "connected" | "credentialStatus" | "probeAvailable"
>;

// The service setup page describes facts about the local connection, not
// whether a provider request would succeed. In particular, an accepted
// protected reference is not proof that this computer owns the key.
export function serviceCondition(service: ConnectionEvidence): {
  group: "available" | "attention" | "unverified";
  label?: string;
} {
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
      return { group: "unverified" }; // Do not turn uncertain refresh into a known failure.
    case "siwc_ready":
      return { group: "available" };
    case "not_required":
      if (service.authKind === "none" && service.connected !== false)
        return { group: "available" };
      break;
    case "unverified":
      if (service.authKind === "environment" && service.probeAvailable)
        return { group: "available", label: "已检测到环境变量，未验证远端" };
      break;
    case "protected_configured":
      return { group: "unverified", label: "已配置本机凭据引用，未验证" };
  }
  return { group: "unverified", label: "无法确认接入状态" };
}
