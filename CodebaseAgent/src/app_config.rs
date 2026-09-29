//! Application-owned startup configuration; never loaded from the target repository.

use serde::Deserialize;
use std::path::Path;

pub(crate) struct AppConfig {
    parallel_tools: usize,
    execution_capacity: usize,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ConfigFile {
    tools: ToolSettings,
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
        Ok(Self {
            parallel_tools,
            execution_capacity,
        })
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
