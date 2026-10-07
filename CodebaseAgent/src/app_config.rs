//! Application-owned startup configuration; never loaded from the target repository.

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

pub(crate) struct AppConfig {
    parallel_tools: usize,
    execution_capacity: usize,
    models: ModelSettings,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ConfigFile {
    tools: ToolSettings,
    models: ModelSettings,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ModelSettings {
    default_profile: Option<String>,
    services: BTreeMap<String, ServiceSettings>,
    profiles: BTreeMap<String, ProfileSettings>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ServiceSettings {
    base_url: String,
    #[serde(default)]
    auth: Authentication,
    #[serde(default = "empty_body")]
    extra_body: Value,
}

fn empty_body() -> Value {
    json!({})
}

#[derive(Clone, Default, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Authentication {
    #[default]
    None,
    BearerEnv {
        variable: String,
    },
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileSettings {
    service: String,
    model: String,
    #[serde(default = "chat_protocol")]
    protocol: String,
    context_window_tokens: u64,
    max_output_tokens: u64,
    output_reserve_tokens: u64,
    compact_threshold_tokens: u64,
    #[serde(default = "connect_timeout")]
    connect_timeout_seconds: u64,
    #[serde(default = "read_timeout")]
    read_timeout_seconds: u64,
    #[serde(default = "wait_notice")]
    wait_notice_seconds: u64,
    #[serde(default = "read_timeout")]
    request_deadline_seconds: u64,
}
fn chat_protocol() -> String {
    "chat_completions".to_owned()
}
fn connect_timeout() -> u64 {
    15
}
fn read_timeout() -> u64 {
    300
}
fn wait_notice() -> u64 {
    30
}

#[derive(Clone)]
pub(crate) struct ResolvedModel {
    pub profile_name: String,
    pub model: String,
    protocol: codebase_agent::ModelProtocol,
    service: ServiceSettings,
    pub context_window_tokens: u64,
    pub max_output_tokens: u64,
    pub output_reserve_tokens: u64,
    pub compact_threshold_tokens: u64,
    connect_timeout_seconds: u64,
    read_timeout_seconds: u64,
    wait_notice_seconds: u64,
    request_deadline_seconds: u64,
}

impl ResolvedModel {
    pub(crate) fn identity(&self) -> String {
        let protocol = match self.protocol {
            codebase_agent::ModelProtocol::ChatCompletions => "chat_completions",
            codebase_agent::ModelProtocol::Responses => "responses",
        };
        format!("{} · {} · {protocol}", self.profile_name, self.model)
    }
    pub(crate) fn validate_auth(&self) -> Result<(), String> {
        if let Authentication::BearerEnv { variable } = &self.service.auth
            && std::env::var(variable)
                .ok()
                .is_none_or(|key| key.trim().is_empty())
        {
            if self.profile_name == "deepseek (legacy)" {
                return Err("DEEPSEEK_API_KEY is required for the DeepSeek provider".to_owned());
            }
            return Err(format!(
                "model profile {} requires environment variable {variable}",
                self.profile_name
            ));
        }
        Ok(())
    }
    pub(crate) fn model_config(&self) -> Result<codebase_agent::ConfiguredModelConfig, String> {
        self.validate_auth()?;
        let auth = match &self.service.auth {
            Authentication::None => codebase_agent::ModelAuth::None,
            Authentication::BearerEnv { variable } => codebase_agent::ModelAuth::Bearer(
                std::env::var(variable)
                    .map_err(|_| format!("missing environment variable {variable}"))?,
            ),
        };
        codebase_agent::ConfiguredModelConfig::new(
            self.model.clone(),
            self.service.base_url.clone(),
            auth,
            Duration::from_secs(self.connect_timeout_seconds),
            Duration::from_secs(self.read_timeout_seconds),
            self.max_output_tokens,
            self.service.extra_body.clone(),
        )
        .map(|config| config.with_protocol(self.protocol))
        .map_err(|error| format!("invalid model configuration: {error:?}"))
    }
    pub(crate) fn timing(&self) -> codebase_agent::ModelRequestTiming {
        codebase_agent::ModelRequestTiming::new(
            Duration::from_secs(self.wait_notice_seconds),
            Duration::from_secs(self.request_deadline_seconds),
        )
        .expect("validated model timing")
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ToolSettings {
    parallel_limit: usize,
    execution_capacity: Option<usize>,
}

impl Default for ToolSettings {
    fn default() -> Self {
        Self {
            parallel_limit: 2,
            execution_capacity: None,
        }
    }
}

impl AppConfig {
    pub(crate) fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let contents = match std::fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => "{}".to_owned(),
            Err(error) => {
                return Err(format!(
                    "cannot read application config {}: {error}",
                    path.display()
                ));
            }
        };
        Self::parse(&contents)
            .map_err(|error| format!("invalid application config {}: {error}", path.display()))
    }

    pub(crate) fn parse(contents: &str) -> Result<Self, String> {
        let file: ConfigFile = serde_json::from_str(contents).map_err(|error| error.to_string())?;
        let parallel_tools = file.tools.parallel_limit;
        let execution_capacity = file
            .tools
            .execution_capacity
            .unwrap_or(parallel_tools.max(2));
        if parallel_tools == 0 || execution_capacity == 0 {
            return Err(
                "tools.parallel_limit and tools.execution_capacity must be positive integers"
                    .to_owned(),
            );
        }
        if execution_capacity < parallel_tools {
            return Err(
                "tools.execution_capacity must be at least tools.parallel_limit".to_owned(),
            );
        }
        for (name, service) in &file.models.services {
            let url = reqwest::Url::parse(&service.base_url)
                .map_err(|_| format!("service {name}: base_url must be an absolute HTTP URL"))?;
            if name.trim().is_empty()
                || !matches!(url.scheme(), "http" | "https")
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return Err(format!(
                    "service {name}: invalid base_url (HTTP URL without credentials/query/fragment required)"
                ));
            }
            if let Authentication::BearerEnv { variable } = &service.auth
                && (variable.is_empty()
                    || !variable.bytes().enumerate().all(|(index, byte)| {
                        byte == b'_'
                            || byte.is_ascii_alphabetic()
                            || (index > 0 && byte.is_ascii_digit())
                    }))
            {
                return Err(format!("service {name}: invalid auth environment variable"));
            }
            let body = service
                .extra_body
                .as_object()
                .ok_or_else(|| format!("service {name}: extra_body must be an object"))?;
            for (key, value) in body {
                let valid = match key.as_str() {
                    "reasoning_effort" => value.as_str() == Some("none"),
                    "thinking" => *value == json!({"type":"disabled"}),
                    _ => false,
                };
                if !valid {
                    return Err(format!(
                        "service {name}: unsupported extra_body option {key}; only disabled thinking/reasoning are supported"
                    ));
                }
            }
        }
        for (name, profile) in &file.models.profiles {
            if name == "deepseek (legacy)" {
                return Err(
                    "profile name deepseek (legacy) is reserved for the built-in provider"
                        .to_owned(),
                );
            }
            if name.trim().is_empty()
                || profile.model.trim().is_empty()
                || !file.models.services.contains_key(&profile.service)
            {
                return Err(format!(
                    "profile {name}: nonempty name/model and an existing service are required"
                ));
            }
            if !matches!(profile.protocol.as_str(), "chat_completions" | "responses") {
                return Err(format!(
                    "profile {name}: unsupported protocol {}; use chat_completions or responses",
                    profile.protocol
                ));
            }
            if profile.max_output_tokens == 0
                || profile.max_output_tokens > u32::MAX as u64
                || profile.output_reserve_tokens < profile.max_output_tokens
                || codebase_agent::TokenContextPolicy::new(
                    profile.context_window_tokens,
                    profile.output_reserve_tokens,
                    profile.compact_threshold_tokens,
                )
                .is_err()
            {
                return Err(format!(
                    "profile {name}: invalid token capacity (output reserve must cover max output; compact threshold must fit input capacity)"
                ));
            }
            if profile.connect_timeout_seconds == 0
                || profile.read_timeout_seconds == 0
                || profile.connect_timeout_seconds > profile.request_deadline_seconds
                || codebase_agent::ModelRequestTiming::new(
                    Duration::from_secs(profile.wait_notice_seconds),
                    Duration::from_secs(profile.request_deadline_seconds),
                )
                .is_err()
            {
                return Err(format!("profile {name}: invalid request timing"));
            }
        }
        if file
            .models
            .default_profile
            .as_ref()
            .is_some_and(|name| !file.models.profiles.contains_key(name))
        {
            return Err("models.default_profile must reference an existing profile".to_owned());
        }
        Ok(Self {
            parallel_tools,
            execution_capacity,
            models: file.models,
        })
    }

    pub(crate) fn resolve_model(
        &self,
        selection: Option<&str>,
        legacy_model: Option<&str>,
    ) -> Result<ResolvedModel, String> {
        let selection = selection.or(self.models.default_profile.as_deref());
        if let Some(name) = selection {
            if legacy_model.is_some() {
                return Err("--model cannot override a configured profile; select or edit a profile instead".to_owned());
            }
            let profile = self
                .models
                .profiles
                .get(name)
                .ok_or_else(|| format!("unknown model profile: {name}"))?;
            return Ok(ResolvedModel {
                profile_name: name.to_owned(),
                model: profile.model.clone(),
                protocol: match profile.protocol.as_str() {
                    "chat_completions" => codebase_agent::ModelProtocol::ChatCompletions,
                    "responses" => codebase_agent::ModelProtocol::Responses,
                    _ => unreachable!("profile protocol validated while loading"),
                },
                service: self.models.services[&profile.service].clone(),
                context_window_tokens: profile.context_window_tokens,
                max_output_tokens: profile.max_output_tokens,
                output_reserve_tokens: profile.output_reserve_tokens,
                compact_threshold_tokens: profile.compact_threshold_tokens,
                connect_timeout_seconds: profile.connect_timeout_seconds,
                read_timeout_seconds: profile.read_timeout_seconds,
                wait_notice_seconds: profile.wait_notice_seconds,
                request_deadline_seconds: profile.request_deadline_seconds,
            });
        }
        Ok(Self::legacy_model(legacy_model))
    }

    pub(crate) fn profile_names(&self) -> Vec<String> {
        self.models.profiles.keys().cloned().collect()
    }

    pub(crate) fn legacy_model(legacy_model: Option<&str>) -> ResolvedModel {
        ResolvedModel {
            profile_name: "deepseek (legacy)".to_owned(),
            model: legacy_model.unwrap_or("deepseek-v4-flash").to_owned(),
            protocol: codebase_agent::ModelProtocol::ChatCompletions,
            service: ServiceSettings {
                base_url: "https://api.deepseek.com/v1".to_owned(),
                auth: Authentication::BearerEnv {
                    variable: "DEEPSEEK_API_KEY".to_owned(),
                },
                extra_body: json!({"thinking":{"type":"disabled"}}),
            },
            context_window_tokens: 1_000_000,
            max_output_tokens: 65536,
            output_reserve_tokens: 65536,
            compact_threshold_tokens: 800000,
            connect_timeout_seconds: 15,
            read_timeout_seconds: 300,
            wait_notice_seconds: 30,
            request_deadline_seconds: 300,
        }
    }

    pub(crate) fn parallel_tools(&self) -> usize {
        self.parallel_tools
    }
    pub(crate) fn execution_capacity(&self) -> usize {
        self.execution_capacity
    }
    pub(crate) fn execution_runtime(&self) -> codebase_agent::ToolExecutionRuntime {
        codebase_agent::ToolExecutionRuntime::new(self.execution_capacity())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_selection_is_explicit_and_capacity_is_validated() {
        let config = AppConfig::parse(r#"{"models":{"default_profile":"local","services":{"strata":{"base_url":"http://127.0.0.1:8081/v1","auth":{"type":"none"},"extra_body":{"reasoning_effort":"none"}}},"profiles":{"local":{"service":"strata","model":"qwen","protocol":"chat_completions","context_window_tokens":262144,"max_output_tokens":8192,"output_reserve_tokens":8192,"compact_threshold_tokens":200000}}}}"#).unwrap();
        let profile = config.resolve_model(None, None).unwrap();
        assert_eq!(profile.model, "qwen");
        assert_eq!(profile.context_window_tokens, 262144);
        assert!(config.resolve_model(Some("missing"), None).is_err());
        assert!(config.resolve_model(None, Some("override")).is_err());
        let bad = r#"{"models":{"services":{"s":{"base_url":"http://localhost/v1"}},"profiles":{"p":{"service":"s","model":"q","context_window_tokens":100,"max_output_tokens":80,"output_reserve_tokens":20,"compact_threshold_tokens":70}}}}"#;
        assert!(AppConfig::parse(bad).is_err());
    }

    #[test]
    fn legacy_defaults_and_profile_configuration_fail_early() {
        let legacy = AppConfig::parse("{}")
            .unwrap()
            .resolve_model(None, Some("custom-deepseek"))
            .unwrap();
        assert_eq!(legacy.model, "custom-deepseek");
        assert_eq!(legacy.context_window_tokens, 1_000_000);
        let example = include_str!("../config.example.json");
        for (from, to) in [
            ("\"chat_completions\"", "\"unknown_protocol\""),
            (
                "\"request_deadline_seconds\": 600",
                "\"request_deadline_seconds\": 0",
            ),
            (
                "\"context_window_tokens\": 262144",
                "\"context_window_tokens\": 8000",
            ),
            (
                "\"max_output_tokens\": 8192",
                "\"max_output_tokens\": 16384",
            ),
            ("\"reasoning_effort\": \"none\"", "\"messages\": []"),
            (
                "http://127.0.0.1:8081/v1",
                "http://user:secret@localhost/v1",
            ),
            (
                "\"default_profile\": \"deepseek\"",
                "\"default_profile\": \"missing\"",
            ),
        ] {
            assert!(
                AppConfig::parse(&example.replace(from, to)).is_err(),
                "accepted {to}"
            );
        }
        let local = AppConfig::parse(example)
            .unwrap()
            .resolve_model(Some("strata"), None)
            .unwrap();
        assert!(local.validate_auth().is_ok());
        assert_eq!(
            local.identity(),
            "strata · qwen3.8-flash-next-iq2_xs · chat_completions"
        );
    }

    #[test]
    fn protocol_selection_reaches_identity_and_both_model_instances() {
        let example = include_str!("../config.example.json");
        let config =
            AppConfig::parse(&example.replace("\"chat_completions\"", "\"responses\"")).unwrap();
        let selected = config.resolve_model(Some("strata"), None).unwrap();
        assert_eq!(
            selected.identity(),
            "strata · qwen3.8-flash-next-iq2_xs · responses"
        );
        let main = selected.model_config().unwrap();
        let compact = selected.model_config().unwrap();
        assert_eq!(main.protocol(), codebase_agent::ModelProtocol::Responses);
        assert_eq!(compact.protocol(), codebase_agent::ModelProtocol::Responses);
        assert_eq!(main, compact);
        let legacy = AppConfig::legacy_model(None);
        assert!(legacy.identity().ends_with("chat_completions"));
    }

    #[test]
    fn defaults_and_explicit_tool_limits_are_validated() {
        let defaults = AppConfig::parse("{}").unwrap();
        assert_eq!(
            (defaults.parallel_tools(), defaults.execution_capacity()),
            (2, 2)
        );
        let serial = AppConfig::parse(r#"{"tools":{"parallel_limit":1}}"#).unwrap();
        assert_eq!(
            (serial.parallel_tools(), serial.execution_capacity()),
            (1, 2)
        );
        let parallel =
            AppConfig::parse(r#"{"tools":{"parallel_limit":3,"execution_capacity":4}}"#).unwrap();
        assert_eq!(
            (parallel.parallel_tools(), parallel.execution_capacity()),
            (3, 4)
        );
        for invalid in [
            "not json",
            r#"{"tools":{"parallel_limit":0}}"#,
            r#"{"tools":{"parallel_limit":-1}}"#,
            r#"{"tools":{"parallel_limit":1.5}}"#,
            r#"{"tools":{"parallel_limit":"2"}}"#,
            r#"{"tools":{"parallel_limit":999999999999999999999999999}}"#,
            r#"{"tools":{"parallel_limit":3,"execution_capacity":2}}"#,
            r#"{"tools":{"execution_capacity":0}}"#,
            r#"{"tools":{"paralel_limit":2}}"#,
            r#"{"tool":{}}"#,
        ] {
            assert!(AppConfig::parse(invalid).is_err(), "accepted {invalid}");
        }
    }

    #[test]
    fn example_configuration_is_loadable() {
        let config = AppConfig::parse(include_str!("../config.example.json")).unwrap();
        assert_eq!(config.parallel_tools(), 2);
        assert_eq!(config.execution_capacity(), 2);
    }

    #[test]
    fn loading_distinguishes_missing_invalid_and_unreadable_files() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("app-config-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("config.json");
        assert_eq!(AppConfig::load(&path).unwrap().parallel_tools(), 2);
        std::fs::write(&path, r#"{"tools":{"parallel_limit":3}}"#).unwrap();
        let config = AppConfig::load(&path).unwrap();
        assert_eq!(
            (config.parallel_tools(), config.execution_capacity()),
            (3, 3)
        );
        std::fs::write(&path, "broken").unwrap();
        assert!(
            AppConfig::load(&path)
                .err()
                .unwrap()
                .contains("invalid application config")
        );
        assert!(
            AppConfig::load(&directory)
                .err()
                .unwrap()
                .contains("cannot read application config")
        );
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }
}
