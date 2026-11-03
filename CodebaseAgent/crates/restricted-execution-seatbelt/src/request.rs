//! Explicit host-owned requests. No Codex, Agent, Turn or SDK types.
use serde::{Deserialize, Serialize};
use std::path::{Component, Path};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionRequest {
    pub argv: Vec<String>,
    pub cwd: String,
    pub environment: Environment,
    pub filesystem: FileSystemPolicy,
    pub network: NetworkMode,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "entries", deny_unknown_fields)]
pub enum Environment {
    ProfileDefault,
    Explicit(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileSystemPolicy {
    pub readwrite: Vec<String>,
    pub readonly: Vec<String>,
    pub denied: Vec<String>,
    pub broad_read: bool,
    pub include_platform_defaults: bool,
    pub include_temp: bool,
}

impl Default for FileSystemPolicy {
    fn default() -> Self {
        Self {
            readwrite: Vec::new(),
            readonly: Vec::new(),
            denied: Vec::new(),
            broad_read: false,
            include_platform_defaults: true,
            include_temp: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetworkMode {
    Deny,
    Allow,
    HostLoopback,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestError {
    InvalidRequest,
    UnsupportedPolicy,
    PathUnavailable,
    UnsupportedPlatform,
}
impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidRequest => "invalid Seatbelt request",
            Self::UnsupportedPolicy => "unsupported Seatbelt policy",
            Self::PathUnavailable => "Seatbelt policy path unavailable",
            Self::UnsupportedPlatform => "Seatbelt execution requires macOS",
        })
    }
}
impl std::error::Error for RequestError {}

pub(crate) fn validate_path(value: &str) -> Result<(), RequestError> {
    if value.contains(['\0', '*', '?'])
        || !Path::new(value).is_absolute()
        || Path::new(value)
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
    {
        return Err(RequestError::InvalidRequest);
    }
    Ok(())
}

impl ExecutionRequest {
    pub fn validate(&self) -> Result<(), RequestError> {
        if self.argv.first().is_none_or(String::is_empty)
            || !Path::new(&self.argv[0]).is_absolute()
            || self.argv.iter().any(|arg| arg.contains('\0'))
        {
            return Err(RequestError::InvalidRequest);
        }
        validate_path(&self.cwd)?;
        for path in self
            .filesystem
            .readwrite
            .iter()
            .chain(&self.filesystem.readonly)
            .chain(&self.filesystem.denied)
        {
            validate_path(path)?;
        }
        if self.network == NetworkMode::HostLoopback
            || matches!(self.environment, Environment::ProfileDefault)
        {
            return Err(RequestError::UnsupportedPolicy);
        }
        let Environment::Explicit(entries) = &self.environment else {
            unreachable!()
        };
        let mut keys = std::collections::HashSet::new();
        for entry in entries {
            let Some((key, _)) = entry.split_once('=') else {
                return Err(RequestError::InvalidRequest);
            };
            if key.is_empty()
                || key.contains('\0')
                || !key.is_ascii()
                || entry.contains('\0')
                || !keys.insert(key)
            {
                return Err(RequestError::InvalidRequest);
            }
        }
        Ok(())
    }
}
