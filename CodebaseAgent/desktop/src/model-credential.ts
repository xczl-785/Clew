export type ModelCredentialStatus =
  | "env_missing"
  | "unverified"
  | "adc_configured"
  | "not_required"
  | "protected_configured"
  | "unknown"
  | "siwc_ready"
  | "siwc_signed_out"
  | "siwc_identity_only"
  | "siwc_needs_login"
  | "siwc_refresh_uncertain"
  | "siwc_unavailable"
  | "siwc_unsupported";

export function launchableCredential(status: unknown): boolean {
  return (
    status === "not_required" ||
    status === "unverified" ||
    // A configured standard ADC source is eligible for selection; token
    // resolution belongs to the eventual request, not the model picker.
    status === "adc_configured" ||
    status === "protected_configured" ||
    status === "siwc_ready"
  );
}

export function accountCredentialProblem(
  status?: ModelCredentialStatus,
  translate: (key: string) => string = (key) => key,
) {
  switch (status) {
    case "siwc_signed_out":
      return translate("ChatGPT 账号已断开");
    case "siwc_identity_only":
      return translate("ChatGPT 账号只完成了身份授权");
    case "siwc_needs_login":
      return translate("ChatGPT 账号需要重新授权");
    case "siwc_refresh_uncertain":
      return translate("ChatGPT 账号刷新结果未确认，请重新授权");
    case "siwc_unavailable":
      return translate("无法读取 ChatGPT 账号状态");
    case "siwc_unsupported":
      return translate("此平台暂不支持 ChatGPT 账号授权");
    default:
      return undefined;
  }
}
