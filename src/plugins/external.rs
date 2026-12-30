//! External package identities, durable intent, and the shared Skill mount boundary.
use super::{PluginSettings, direct_file};
use crate::{
    external_plugin_package::{Package, PackageOrigin, read_installed},
    local_data_root::LocalDataRoot,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ExternalOrigin {
    Github {
        repository: String,
        commit: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subdirectory: Option<String>,
    },
    Local {
        #[serde(skip_serializing_if = "Option::is_none")]
        path: Option<PathBuf>,
    },
}
impl ExternalOrigin {
    pub fn from_package(source: &PackageOrigin) -> Self {
        match source {
            PackageOrigin::Github {
                repository,
                commit,
                reference,
                subdirectory,
            } => Self::Github {
                repository: repository.clone(),
                commit: commit.clone(),
                reference: reference.clone(),
                subdirectory: subdirectory.clone(),
            },
            PackageOrigin::Local { path } => Self::Local {
                path: Some(path.clone()),
            },
        }
    }

    fn package_origin(&self) -> Option<PackageOrigin> {
        Some(match self {
            Self::Github {
                repository,
                commit,
                reference,
                subdirectory,
            } => PackageOrigin::Github {
                repository: repository.clone(),
                commit: commit.clone(),
                reference: reference.clone(),
                subdirectory: subdirectory.clone(),
            },
            Self::Local { path } => PackageOrigin::Local {
                path: path.clone()?,
            },
        })
    }

    pub fn valid_github_lock(repository: &str, commit: &str, reference: Option<&str>) -> bool {
        use crate::external_plugin_package::{
            fixed_reference, valid_commit, valid_reference, validate_repository,
        };
        validate_repository(repository)
            && valid_commit(commit)
            && reference.is_none_or(|reference| {
                valid_reference(reference)
                    && (!fixed_reference(reference) || reference.eq_ignore_ascii_case(commit))
            })
    }

    pub fn same_publisher(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Github {
                    repository: a,
                    subdirectory: pa,
                    ..
                },
                Self::Github {
                    repository: b,
                    subdirectory: pb,
                    ..
                },
            ) => a == b && pa == pb,
            (Self::Local { path: a }, Self::Local { path: b }) => a == b,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalRecovery {
    pub origin: ExternalOrigin,
    pub digest: String,
}

impl ExternalOrigin {
    fn verified_package(&self, root: &LocalDataRoot, id: &str, digest: &str) -> Option<Package> {
        if !valid_id(id) || !valid_digest(digest) {
            return None;
        }
        let snapshot = read_installed(
            &external_directory(root, id, digest),
            self.package_origin()?,
        )
        .ok()?;
        (snapshot.digest == digest && snapshot.id == id).then_some(snapshot)
    }
}
impl ExternalRecovery {
    pub fn package(&self, root: &LocalDataRoot, id: &str) -> Option<Package> {
        self.origin.verified_package(root, id, &self.digest)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalInstall {
    pub origin: ExternalOrigin,
    pub digest: String,
    /// Previous immutable package only. Grants and credentials never travel with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<ExternalRecovery>,
    pub enabled: bool,
    #[serde(default)]
    pub materialized: bool,
    /// Saved desired state survives export/import. It is not an execution grant.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub wanted_tools: BTreeMap<String, Vec<String>>,
    /// Only populated by the local probe + explicit approval action.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub granted_tools: BTreeMap<String, Vec<String>>,
    /// Discover-all intent with named exclusions; it is never a portable execution grant.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub wanted_denied_tools: BTreeMap<String, Vec<String>>,
    /// Runtime policy locally bound to this materialized package and service credential.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub granted_denied_tools: BTreeMap<String, Vec<String>>,
}
impl ExternalOrigin {
    fn valid(&self) -> bool {
        match self {
            ExternalOrigin::Github {
                repository,
                commit,
                reference,
                subdirectory,
            } => {
                ExternalOrigin::valid_github_lock(repository, commit, reference.as_deref())
                    && subdirectory
                        .as_deref()
                        .is_none_or(crate::external_plugin_package::valid_subdirectory)
            }
            ExternalOrigin::Local { path } => path
                .as_ref()
                .is_none_or(|p| p.is_absolute() && p.as_os_str().len() <= 4096),
        }
    }
}
impl ExternalInstall {
    pub fn well_formed(&self) -> bool {
        self.origin.valid()
            && self.recovery.as_ref().is_none_or(|r| {
                self.materialized
                    && r.origin.valid()
                    && self.origin.same_publisher(&r.origin)
                    && valid_digest(&r.digest)
                    && r.digest != self.digest
            })
            && valid_digest(&self.digest)
            && (!self.materialized || !matches!(&self.origin, ExternalOrigin::Local { path: None }))
            && (self.materialized
                || (self.granted_tools.is_empty() && self.granted_denied_tools.is_empty()))
            && valid_map(&self.wanted_tools)
            && valid_map(&self.granted_tools)
            && valid_map(&self.wanted_denied_tools)
            && valid_map(&self.granted_denied_tools)
            && self
                .wanted_denied_tools
                .keys()
                .all(|key| !self.wanted_tools.contains_key(key))
            && self
                .granted_denied_tools
                .iter()
                .all(|(key, denied)| self.wanted_denied_tools.get(key) == Some(denied))
            && self.granted_tools.iter().all(|(key, grants)| {
                self.wanted_tools
                    .get(key)
                    .is_some_and(|wanted| grants.iter().all(|name| wanted.contains(name)))
            })
    }

    pub fn package(&self, root: &LocalDataRoot, id: &str) -> Option<Package> {
        if !self.materialized {
            return None;
        }
        self.origin.verified_package(root, id, &self.digest)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ExternalCredential {
    Bearer {
        server_id: String,
        endpoint: String,
        reference: String,
    },
    OAuth {
        server_id: String,
        endpoint: String,
    },
}
impl ExternalCredential {
    pub fn server_id(&self) -> &str {
        match self {
            Self::Bearer { server_id, .. } | Self::OAuth { server_id, .. } => server_id,
        }
    }
}

fn valid_map(map: &BTreeMap<String, Vec<String>>) -> bool {
    map.iter().all(|(id, tools)| {
        crate::external_plugin_package::valid_server_id(id)
            && tools.iter().collect::<BTreeSet<_>>().len() == tools.len()
            && tools.iter().all(|name| valid_tool(name))
    })
}

pub fn valid_tool(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 128
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(b))
}

pub fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn valid_id(value: &str) -> bool {
    crate::external_plugin_package::valid_plugin_id(value)
}

pub fn external_directory(root: &LocalDataRoot, id: &str, digest: &str) -> PathBuf {
    root.path().join("plugins/external").join(id).join(digest)
}

/// Keep trial evidence outside both the immutable package and config.json.
/// A successful call must not change the configuration revision of an open UI.
pub fn external_trials(root: &LocalDataRoot, id: &str, digest: &str) -> PathBuf {
    external_directory(root, id, digest).with_file_name(format!(".trials-{digest}"))
}

pub fn record_external_success(
    root: &LocalDataRoot,
    id: &str,
    digest: &str,
    server_id: &str,
) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    if !valid_id(id)
        || !valid_digest(digest)
        || !crate::external_plugin_package::valid_server_id(server_id)
    {
        return Err(Error::from(ErrorKind::InvalidInput));
    }
    // Only activation can create this directory. Late results cannot create a
    // trial for a retired package, or credit the revision which replaced it.
    let dir = external_trials(root, id, digest);
    if !super::is_direct(&dir) {
        return Ok(());
    }
    match fs::File::create_new(dir.join(format!("ok-{server_id}"))) {
        Ok(_) => Ok(()),
        Err(e) if matches!(e.kind(), ErrorKind::AlreadyExists | ErrorKind::NotFound) => Ok(()),
        Err(e) => Err(e),
    }
}

pub fn external_verified(root: &LocalDataRoot, package: &Package) -> bool {
    let dir = external_trials(root, &package.id, &package.digest);
    !package.servers.is_empty()
        && package
            .servers
            .iter()
            .all(|s| direct_file(&dir.join(format!("ok-{}", s.id)), 0))
}

fn settings(root: &Path) -> Option<PluginSettings> {
    #[derive(Deserialize)]
    struct Config {
        #[serde(default)]
        plugins: PluginSettings,
    }
    let p = root.join("config.json");
    if !direct_file(&p, 4 * 1024 * 1024) {
        return None;
    }
    serde_json::from_slice::<Config>(&fs::read(p).ok()?)
        .ok()
        .map(|x| x.plugins)
}

pub fn external_skill_identity(path: &Path) -> Option<(&str, &Path)> {
    let id = path.ancestors().nth(3)?.file_name()?.to_str()?;
    let digest = path.ancestors().nth(2)?.file_name()?.to_str()?;
    (valid_id(id)
        && valid_digest(digest)
        && path.parent()?.file_name()?.to_str()? == "skills"
        && path.ancestors().nth(4)?.file_name()?.to_str()? == "external"
        && path.ancestors().nth(5)?.file_name()?.to_str()? == "plugins")
        .then_some((id, path.ancestors().nth(6)?))
}

pub(crate) fn external_skill_snapshot(path: &Path) -> Option<Package> {
    let (id, root) = external_skill_identity(path)?;
    let cfg = settings(root)?;
    let wanted = cfg.external.get(id)?;
    let digest = path.ancestors().nth(2)?.file_name()?.to_str()?;
    if !wanted.enabled || wanted.digest != digest {
        return None;
    }
    let package = wanted.package(&LocalDataRoot::new(root), id)?;
    let name = path.file_name()?.to_str()?;
    package
        .skills
        .iter()
        .any(|skill| skill.name == name)
        .then_some(package)
}

pub fn external_skill_enabled(path: &Path) -> bool {
    external_skill_snapshot(path).is_some()
}

pub fn external_skill_roots(root: &LocalDataRoot) -> Vec<PathBuf> {
    let Some(settings) = settings(root.path()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (id, wanted) in settings
        .external
        .iter()
        .filter(|(_, wanted)| wanted.enabled)
    {
        if let Some(package) = wanted.package(root, id) {
            let directory = external_directory(root, id, &wanted.digest).join("skills");
            out.extend(
                package
                    .skills
                    .into_iter()
                    .map(|skill| directory.join(skill.name)),
            );
        }
    }
    out
}
