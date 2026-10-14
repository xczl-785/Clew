//! Application-owned explanations from bounded facts and explicit access context.
use crate::app_config::{ResolvedModel, ServiceBackend};
use codebase_agent::{ModelErrorKind, ModelFailureFacts, ModelTransportKind};

// Only the verified service scope is retained; raw endpoints never enter diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AccessContext {
    #[default]
    Generic,
    Openai,
    Siwc,
    Deepseek,
    MimoApi,
    MimoTokenPlan,
}

impl AccessContext {
    pub(crate) fn new(backend: ServiceBackend, endpoint: &str) -> Self {
        if backend == ServiceBackend::ChatgptSiwc {
            return Self::Siwc;
        }
        let Some(provider) = backend.provider() else {
            return Self::Generic;
        };
        let Ok(actual) = reqwest::Url::parse(endpoint) else {
            return Self::Generic;
        };
        let expected = reqwest::Url::parse(provider.endpoint()).expect("fixed SDK URL");
        if actual.scheme() != "https"
            || actual.host_str() != expected.host_str()
            || actual.port_or_known_default() != expected.port_or_known_default()
            || !actual.username().is_empty()
            || actual.password().is_some()
            || actual.query().is_some()
            || actual.fragment().is_some()
            || actual.path().trim_end_matches('/') != expected.path().trim_end_matches('/')
        {
            return Self::Generic;
        }
        match backend {
            ServiceBackend::OpenaiSdk => Self::Openai,
            ServiceBackend::DeepseekSdk => Self::Deepseek,
            ServiceBackend::MimoApiSdk => Self::MimoApi,
            ServiceBackend::MimoTokenPlanSdk => Self::MimoTokenPlan,
            ServiceBackend::Custom => Self::Generic,
            ServiceBackend::ChatgptSiwc => Self::Siwc,
        }
    }
    pub(crate) fn from_model(model: &ResolvedModel) -> Self {
        Self::new(model.backend(), model.endpoint())
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Operation {
    Generation,
    DraftProbe,
    Catalog,
}

pub(crate) fn format_failure(
    kind: ModelErrorKind,
    facts: Option<ModelFailureFacts>,
    context: AccessContext,
    operation: Operation,
) -> String {
    let operation_name = match operation {
        Operation::Generation => "模型请求",
        Operation::DraftProbe => "连接测试",
        Operation::Catalog => "模型目录获取",
    };
    let explanation = match facts {
        Some(ModelFailureFacts::SiwcAuthorizationHttpStatus(status)) => format!("ChatGPT授权服务请求返回HTTP {status}；请检查网络代理和访问限制，必要时在 /configure 重新登录"),
        Some(ModelFailureFacts::SiwcUsageLimitExceeded) => "ChatGPT共享额度已达上限；Manage usage：https://chatgpt.com/settings/usage".to_owned(),
        Some(ModelFailureFacts::SiwcUsageUnavailable) => "ChatGPT共享额度服务暂时不可用；稍后重试或查看 Manage usage：https://chatgpt.com/settings/usage".to_owned(),
        Some(ModelFailureFacts::HttpStatus(status)) => {
            let reason = match (context, status) {
                (AccessContext::Siwc, 401) => "ChatGPT账号授权已失效；请在 /configure 重新登录",
                (AccessContext::Siwc, 403) => "ChatGPT账号或共享额度权限不足；在 /configure 管理账号和 Manage usage",
                (AccessContext::Siwc, 429) => "ChatGPT请求频率或共享额度受限；查看 Manage usage：https://chatgpt.com/settings/usage",
                (
                    AccessContext::Deepseek | AccessContext::MimoApi | AccessContext::MimoTokenPlan,
                    402,
                ) => "账户余额不足；请检查对应服务账户余额",
                (AccessContext::MimoApi | AccessContext::MimoTokenPlan, 401) => {
                    "认证失败；请在 /configure 核对 API / Token Plan 密钥与端点是否配对"
                }
                (AccessContext::MimoTokenPlan, 429) => {
                    "请求受限，可能是频率限制或套餐限额；请检查套餐状态与请求频率"
                }
                (AccessContext::MimoApi | AccessContext::MimoTokenPlan, 421) => {
                    "请求未通过内容审核；请检查本次请求内容"
                }
                (_, 401) => "认证失败；请在 /configure 核对密钥与接入地址",
                (_, 403) => {
                    "服务拒绝访问；请检查账户权限、访问策略与接入地址，不能据此确定密钥错误"
                }
                (_, 404) if matches!(operation, Operation::Catalog) => {
                    "目录地址未找到；请检查接入根地址与目录接口，这不证明生成接口不可用"
                }
                (_, 404) => {
                    "请求地址或资源未找到；请在 /configure 检查根地址、接口协议与模型 ID，不能据此确定模型不存在"
                }
                (_, 429) => "请求受限；请检查请求频率和服务限额",
                (_, 400 | 422) => "服务拒绝请求；请检查接口协议、模型 ID 与请求参数",
                (_, 500..=599) => "服务暂时不可用；请稍后重试并检查服务状态",
                _ => "服务返回失败状态；请检查接入配置与服务状态",
            };
            format!("HTTP {status}；{reason}")
        }
        Some(ModelFailureFacts::Transport(transport)) => match transport {
            ModelTransportKind::Timeout => "网络等待超时；请检查网络和服务响应速度".to_owned(),
            ModelTransportKind::Connection => "连接未建立；请检查网络、代理与接入地址".to_owned(),
            ModelTransportKind::Request => "请求传输失败；请检查接入地址与网络配置".to_owned(),
            ModelTransportKind::Other => "网络传输失败；请检查网络与服务状态".to_owned(),
        },
        None if context == AccessContext::Siwc && kind == ModelErrorKind::Authentication => "ChatGPT账号需要登录或开放共享额度；请在 /configure 管理账号".to_owned(),
        None => match kind {
            ModelErrorKind::Authentication => "认证失败；请在 /configure 核对密钥与接入地址",
            ModelErrorKind::RateLimited => "请求受限；请检查请求频率与服务限额",
            ModelErrorKind::RequestRejected => "请求被拒绝；请检查协议、模型 ID 与请求参数",
            ModelErrorKind::Unavailable => "服务或网络不可用；请检查网络与服务状态",
            ModelErrorKind::InvalidResponse => "响应不符合当前协议；请检查接口协议与服务兼容性",
            ModelErrorKind::DeadlineExceeded => "本次等待已达到期限；服务端是否停止未确认",
        }
        .to_owned(),
    };
    format!("{operation_name}失败：{explanation}")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn http(context: AccessContext, status: u16) -> String {
        format_failure(
            ModelErrorKind::RequestRejected,
            Some(ModelFailureFacts::HttpStatus(status)),
            context,
            Operation::Generation,
        )
    }
    #[test]
    fn official_service_interpretation_preserves_ambiguity() {
        assert!(http(AccessContext::Deepseek, 402).contains("余额"));
        assert!(http(AccessContext::MimoApi, 401).contains("配对"));
        assert!(http(AccessContext::MimoApi, 403).contains("不能据此确定密钥错误"));
        assert!(http(AccessContext::MimoTokenPlan, 429).contains("频率限制或套餐限额"));
        assert!(http(AccessContext::Generic, 404).contains("不能据此确定模型不存在"));
        assert!(!http(AccessContext::Generic, 402).contains("余额"));
    }
    #[test]
    fn only_confirmed_sdk_endpoint_gets_official_scope() {
        let backend = ServiceBackend::DeepseekSdk;
        assert_eq!(
            AccessContext::new(backend, "https://api.deepseek.com/v1"),
            AccessContext::Deepseek
        );
        for url in [
            "http://api.deepseek.com/v1/",
            "https://proxy.invalid/v1",
            "https://api.deepseek.com/v1?key=secret",
            "https://user:secret@api.deepseek.com/v1",
            "https://api.deepseek.com/other",
        ] {
            assert_eq!(AccessContext::new(backend, url), AccessContext::Generic);
        }
        assert_eq!(
            AccessContext::new(ServiceBackend::Custom, "https://api.deepseek.com/v1"),
            AccessContext::Generic
        );
    }
    #[test]
    fn catalog_missing_route_is_not_generation_failure() {
        let rendered = format_failure(
            ModelErrorKind::RequestRejected,
            Some(ModelFailureFacts::HttpStatus(404)),
            AccessContext::Generic,
            Operation::Catalog,
        );
        assert!(rendered.contains("不证明生成接口不可用"));
        assert!(!rendered.contains("F5"));
    }
}
