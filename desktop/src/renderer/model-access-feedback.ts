// Only application-owned bounded codes are presented; upstream strings are never rendered.
export function modelAccessFeedback(
  code: string | null | undefined,
  operation: "catalog" | "probe",
  translate: (message: string) => string,
): string | undefined {
  if (code === "model_access_http_404")
    return translate(
      operation === "catalog"
        ? "HTTP 404：未找到模型目录，请核对 API 基址；这不代表模型调用不可用。"
        : "HTTP 404：未找到请求资源，请核对 API 端点、协议和模型 ID。",
    );
  const messages: Record<string, string> = {
    google_catalog_unavailable:
      "Google 模型目录暂不可用。已保存的模型仍保留，可稍后重试或手动添加模型 ID。",
    google_authentication:
      "Google 未接受当前凭据。请检查此接入的密钥或标准 ADC。",
    google_permission: "Google 拒绝资源访问。请核对此项目的 IAM 与访问范围。",
    google_api_disabled:
      "当前 Google 项目尚未启用所需 API。请核对此接入的项目。",
    google_project_or_billing:
      "Google 项目或计费资格不满足请求。请核对该项目。",
    google_model_or_location:
      "Google 未找到所选模型或位置。请核对模型 ID 与位置。",
    google_rate_limited: "Google 暂时限制了请求或可用资源，请稍后重试。",
    google_invalid_request:
      "Google 未接受请求格式。可能涉及协议或签名续接，不应盲目更换凭据。",
    google_blocked: "Google 未提供可接受的回复。请检查输入。",
    google_incomplete: "Google 回复未完整结束，本次未完成。",
    model_access_failed:
      "本次连接检查未完成，请核对 API 端点、协议、模型 ID 和凭据后重试。",
    model_access_http_401: "HTTP 401：认证失败，请核对密钥与 API 端点。",
    model_access_http_402:
      "HTTP 402：服务拒绝了请求，请检查账户计费或套餐状态。",
    model_access_http_403:
      "HTTP 403：访问被拒绝，请核对账户权限、资源访问范围与 API 端点。",
    model_access_http_429: "HTTP 429：请求受限，请检查服务限额后重试。",
    model_access_http_307: "HTTP 307：端点返回重定向，请核对 API 地址。",
    model_access_server: "服务端错误，请稍后重试。",
    model_access_timeout: "请求超时，请检查网络和服务状态后重试。",
    model_access_network: "连接未完成，请检查网络和 API 端点后重试。",
    model_access_proxy_config: "代理配置无效，请检查系统代理或环境代理设置。",
    model_access_proxy_automatic: "当前不支持自动代理配置，请使用受支持的系统、手动代理或直连设置。",
    model_access_proxy_failed: "代理发现或连接失败，请检查代理是否可用后重试。",
    model_access_authentication: "认证失败，请核对凭据与 API 端点。",
    model_access_rate_limited: "请求受限，请检查服务限额后重试。",
    model_access_request_rejected:
      "请求被拒绝，请核对 API 端点、协议和模型设置。",
    model_access_invalid_response:
      "返回格式不符合所选接口，请核对 API 端点与协议。",
    model_access_unavailable: "服务暂时不可用，请检查服务状态后重试。",
    model_access_probe_mismatch:
      "已收到模型回复，但未通过本次测试；请核对模型与协议。",
    model_access_cancelled: "检查已取消。",
  };
  return code && messages[code] ? translate(messages[code]) : undefined;
}
