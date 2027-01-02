//! Bounded, inert catalogs. Resolution yields a candidate source, never an install grant.
use super::*;

const INDEX_PATHS: [&str; 3] = [
    ".claude-plugin/marketplace.json",
    "marketplace.json",
    "registry.json",
];
const INDEX_BYTES: usize = 256 * 1024;
const INDEX_ENTRIES: usize = 512;
pub const CATALOG_LIMIT: usize = 16;

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Source {
    Github {
        repository: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
    },
    Https {
        url: String,
    },
    Local {
        path: PathBuf,
    },
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Github {
                repository,
                reference,
            } => f
                .debug_struct("Github")
                .field("repository", repository)
                .field("reference", reference)
                .finish(),
            // The exact source, including its query, is used for requests and
            // persisted settings only. Signed URLs do not belong in diagnostics.
            Self::Https { url } => f
                .debug_struct("Https")
                .field(
                    "host",
                    &Url::parse(url)
                        .ok()
                        .and_then(|url| url.host_str().map(str::to_owned)),
                )
                .finish(),
            Self::Local { path } => f.debug_struct("Local").field("path", path).finish(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub source: PackageSource,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Catalog {
    pub id: String,
    pub name: String,
    pub source: Source,
    pub entries: Vec<Entry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<String>,
}

impl Source {
    pub fn normalized(&self) -> Result<Self, IntakeError> {
        match self {
            Self::Github {
                repository,
                reference,
            } => {
                let (repo, reference) = github_source(repository, reference.as_deref())?;
                Ok(Self::Github {
                    repository: repo.canonical(),
                    reference: (reference != "HEAD").then_some(reference),
                })
            }
            Self::Https { url } => {
                crate::mcp::oauth::public_metadata_url(url).ok_or(IntakeError::InvalidSource)?;
                Ok(self.clone())
            }
            Self::Local { path }
                if path.is_absolute()
                    && path.as_os_str().len() <= 4096
                    && !path
                        .components()
                        .any(|part| matches!(part, Component::ParentDir | Component::CurDir)) =>
            {
                Ok(self.clone())
            }
            Self::Local { .. } => Err(IntakeError::InvalidSource),
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Github { repository, .. } => repository.rsplit('/').next().unwrap_or("").into(),
            Self::Https { url } => Url::parse(url)
                .ok()
                .and_then(|url| url.host_str().map(str::to_owned))
                .unwrap_or_default(),
            Self::Local { path } => path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("Local catalog")
                .to_owned(),
        }
    }

    fn relative_entry(&self, raw: &str) -> Result<PackageSource, IntakeError> {
        let path = raw.strip_prefix("./").unwrap_or(raw);
        if !valid_subdirectory(path) {
            return Err(IntakeError::UnsafePath);
        }
        match self {
            Self::Github {
                repository,
                reference,
            } => Ok(PackageSource::Github {
                repository: repository.clone(),
                reference: reference.clone(),
                subdirectory: Some(path.to_owned()),
            }),
            Self::Local { path: root } => Ok(PackageSource::Local {
                path: root.clone(),
                subdirectory: Some(path.to_owned()),
            }),
            Self::Https { .. } => Err(IntakeError::InvalidRegistry),
        }
    }
}

fn entry_source(
    value: &serde_json::Value,
    parent: &Source,
) -> Result<Option<PackageSource>, IntakeError> {
    if let Some(value) = value.as_str() {
        // A string in a Claude index is a marketplace-relative path.
        return parent.relative_entry(value).map(Some);
    }
    let obj = value.as_object().ok_or(IntakeError::InvalidRegistry)?;
    let kind = obj
        .get("source")
        .or_else(|| obj.get("kind"))
        .and_then(|val| val.as_str());
    if !matches!(kind, Some("github" | "git-subdir" | "url")) {
        return Ok(None); // not a Clew source (e.g., npm/pip/git on another host)
    }
    let raw = obj
        .get("repo")
        .or_else(|| obj.get("repository"))
        .or_else(|| obj.get("url"))
        .and_then(|val| val.as_str())
        .ok_or(IntakeError::InvalidRegistry)?;
    let url = if !raw.contains("://") && kind == Some("github") {
        format!("https://github.com/{raw}")
    } else {
        raw.to_owned()
    };
    if matches!(kind, Some("url" | "git-subdir")) && !url.starts_with("https://github.com/") {
        return Ok(None);
    }
    let optional = |key| {
        obj.get(key)
            .map(|value| value.as_str().ok_or(IntakeError::InvalidRegistry))
            .transpose()
    };
    let reference = optional("ref")?.or(optional("reference")?);
    let sha = optional("sha")?;
    if sha.is_some_and(|sha| !valid_commit(sha)) {
        return Err(IntakeError::InvalidRegistry);
    }
    let (repo, reference) =
        github_source(&url, reference).map_err(|_| IntakeError::InvalidRegistry)?;
    let subdirectory = if kind == Some("git-subdir") {
        let value = optional("path")?.ok_or(IntakeError::InvalidRegistry)?;
        let path = value.strip_prefix("./").unwrap_or(value);
        if !valid_subdirectory(path) {
            return Err(IntakeError::UnsafePath);
        }
        Some(path.to_owned())
    } else {
        None
    };
    Ok(Some(PackageSource::Github {
        repository: repo.canonical(),
        reference: sha
            .map(str::to_owned)
            .or_else(|| (reference != "HEAD").then_some(reference)),
        subdirectory,
    }))
}

fn parse(id: String, source: Source, data: &[u8]) -> Result<Catalog, IntakeError> {
    let value: serde_json::Value = strict_json(data, IntakeError::InvalidRegistry)?;
    let declared_name = value
        .get("name")
        .map(|v| v.as_str().ok_or(IntakeError::InvalidRegistry))
        .transpose()?;
    let name = declared_name
        .map(str::to_owned)
        .unwrap_or_else(|| source.label());
    if !optional_text(&Some(name.clone()), 100) {
        return Err(IntakeError::InvalidRegistry);
    }
    let mut diagnostics = Vec::new();
    let entries: Vec<Entry> = if value
        .get("version")
        .is_some_and(|version| version.is_number())
    {
        let report = parse_registry_report(data)?;
        diagnostics = report.diagnostics;
        report
            .entries
            .into_iter()
            .map(|entry| Entry {
                name: entry.id.clone(),
                id: entry.id,
                description: entry.description,
                source: PackageSource::Github {
                    repository: entry.repository,
                    reference: entry.reference.filter(|value| value != "HEAD"),
                    subdirectory: None,
                },
            })
            .collect()
    } else {
        let nodes = value
            .get("plugins")
            .and_then(|v| v.as_array())
            .ok_or(IntakeError::InvalidRegistry)?;
        if nodes.len() > INDEX_ENTRIES {
            return Err(IntakeError::PackageTooLarge);
        }
        let mut entries = Vec::new();
        let mut ids = BTreeSet::new();
        for (index, node) in nodes.iter().enumerate() {
            let decoded = (|| -> Result<Entry, &'static str> {
                let raw_source = node.get("source").ok_or("missing source")?;
                let candidate = entry_source(raw_source, &source)
                    .map_err(|_| "invalid source")?
                    .ok_or("unsupported source")?;
                let name = node
                    .get("name")
                    .and_then(|v| v.as_str())
                    .ok_or("missing or invalid name")?;
                if !ascii_name(name, 96) || ids.contains(name) {
                    return Err("invalid or duplicate name");
                }
                let description = node.get("description").filter(|v| !v.is_null());
                if description.is_some_and(|v| !v.is_string()) {
                    return Err("invalid description");
                }
                let description = description.and_then(|v| v.as_str()).map(str::to_owned);
                if !optional_text(&description, 512) {
                    return Err("invalid description");
                }
                ids.insert(name);
                Ok(Entry {
                    id: name.into(),
                    name: name.into(),
                    description,
                    source: candidate,
                })
            })();
            match decoded {
                Ok(entry) => entries.push(entry),
                Err(reason) => diagnostics.push(format!("Entry {}: {reason}; skipped.", index + 1)),
            }
        }
        entries
    };
    Ok(Catalog {
        diagnostics,
        id,
        name,
        source,
        entries,
    })
}

pub fn valid_saved(catalogs: &BTreeMap<String, Catalog>) -> bool {
    catalogs.len() <= CATALOG_LIMIT
        && catalogs.iter().all(|(id, item)| {
            id == &item.id
                && id == &identity(&item.source)
                && item
                    .source
                    .normalized()
                    .is_ok_and(|normalized| normalized == item.source)
                && optional_text(&Some(item.name.clone()), 100)
                && item.diagnostics.len() <= INDEX_ENTRIES
                && item
                    .diagnostics
                    .iter()
                    .all(|s| optional_text(&Some(s.clone()), 256))
                && item.entries.len() <= INDEX_ENTRIES
                && item.entries.iter().all(|entry| {
                    ascii_name(&entry.id, 96)
                        && optional_text(&Some(entry.name.clone()), 100)
                        && optional_text(&entry.description, 512)
                        && match &entry.source {
                            PackageSource::Github {
                                repository,
                                reference,
                                subdirectory,
                            } => {
                                validate_repository(repository)
                                    && reference.as_deref().is_none_or(valid_reference)
                                    && subdirectory.as_deref().is_none_or(valid_subdirectory)
                            }
                            PackageSource::Local { path, subdirectory } => {
                                matches!(&item.source, Source::Local { path: root } if root == path)
                                    && subdirectory.as_deref().is_some_and(valid_subdirectory)
                            }
                        }
                })
        })
}

pub fn identity(source: &Source) -> String {
    let canonical = serde_json::to_vec(source).expect("catalog source serialization");
    format_digest(ring::digest::digest(&SHA256, &canonical).as_ref())
}

fn read_local_index(path: &Path) -> Result<Vec<u8>, IntakeError> {
    let root = local_root(path)?;
    for relative in INDEX_PATHS {
        let candidate = root.join(relative);
        if let Some(dir) = relative
            .split('/')
            .next()
            .filter(|_| relative.contains('/'))
        {
            match fs::symlink_metadata(root.join(dir)) {
                Ok(meta) if !meta.is_dir() || is_link(&meta) => {
                    return Err(IntakeError::UnsafePath);
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => return Err(IntakeError::LocalUnavailable),
                _ => {}
            }
        }
        let meta = match fs::symlink_metadata(candidate) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err(IntakeError::LocalUnavailable),
        };
        if !meta.is_file() || is_link(&meta) {
            return Err(IntakeError::UnsafePath);
        }
        let file = open_local(&root, relative)?;
        let actual = file.metadata().map_err(|_| IntakeError::LocalUnavailable)?;
        if !actual.is_file() || is_link(&actual) {
            return Err(IntakeError::UnsafePath);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if actual.nlink() != 1 || actual.dev() != meta.dev() || actual.ino() != meta.ino() {
                return Err(IntakeError::UnsafePath);
            }
        }
        let mut data = Vec::new();
        file.take((INDEX_BYTES + 1) as u64)
            .read_to_end(&mut data)
            .map_err(|_| IntakeError::LocalUnavailable)?;
        if data.len() > INDEX_BYTES {
            return Err(IntakeError::PackageTooLarge);
        }
        return Ok(data);
    }
    Err(IntakeError::InvalidRegistry)
}

async fn github_index<A, F, S, R>(
    client: &Client,
    repo: &GithubRepository,
    reference: &str,
    network_allowed: &(impl Fn() -> bool + Sync),
    access: A,
    send: &S,
) -> Result<Vec<u8>, IntakeError>
where
    A: FnOnce() -> F,
    F: Future<Output = Option<OAuthAccess>>,
    S: Fn(Request) -> R + Sync,
    R: Future<Output = Result<Response, IntakeError>>,
{
    let (resolved, grant) =
        github_commit(client, repo, reference, network_allowed, access, send).await?;
    let tree = github_tree(
        client,
        repo,
        &resolved.commit.tree.sha,
        false,
        grant.as_ref(),
        network_allowed,
        send,
    )
    .await?;
    let nested = match tree
        .tree
        .iter()
        .find(|entry| entry.path == ".claude-plugin")
    {
        Some(dir) if dir.mode == "040000" && dir.kind == "tree" && valid_commit(&dir.sha) => Some(
            github_tree(
                client,
                repo,
                &dir.sha,
                false,
                grant.as_ref(),
                network_allowed,
                send,
            )
            .await?,
        ),
        Some(_) => return Err(IntakeError::UnsafePath),
        None => None,
    };
    for path in INDEX_PATHS {
        let entry = if let Some(relative) = path.strip_prefix(".claude-plugin/") {
            nested
                .as_ref()
                .and_then(|tree| tree.tree.iter().find(|entry| entry.path == relative))
        } else {
            tree.tree.iter().find(|entry| entry.path == path)
        };
        let Some(entry) = entry else { continue };
        if !matches!(entry.mode.as_str(), "100644" | "100755")
            || entry.kind != "blob"
            || !valid_commit(&entry.sha)
        {
            return Err(IntakeError::UnsafePath);
        }
        let size = entry
            .size
            .filter(|size| *size <= INDEX_BYTES)
            .ok_or(IntakeError::PackageTooLarge)?;
        let response = github_api_request(
            client,
            repo.api(&["git", "blobs", &entry.sha]),
            grant.as_ref(),
            GITHUB_RAW,
            network_allowed,
            send,
        )
        .await?;
        if grant.is_some() {
            authenticated_status(response.status())?;
        } else {
            accept_fetch_status(response.status())?;
        }
        let data = bounded_body(response, size).await?;
        if data.len() != size || git_blob_digest(&data) != entry.sha {
            return Err(IntakeError::SourceChanged);
        }
        return Ok(data);
    }
    Err(IntakeError::InvalidRegistry)
}

pub async fn inspect<A, F>(
    source: &Source,
    allowed: impl Fn() -> bool + Send + Sync,
    access: A,
) -> Result<Catalog, IntakeError>
where
    A: FnOnce() -> F + Send,
    F: Future<Output = Option<OAuthAccess>> + Send,
{
    let source = source.normalized()?;
    let data = match &source {
        Source::Local { path } => {
            let path = path.clone();
            tokio::task::spawn_blocking(move || read_local_index(&path))
                .await
                .map_err(|_| IntakeError::LocalUnavailable)??
        }
        Source::Github {
            repository,
            reference,
        } => {
            network_gate(allowed())?;
            let (repo, reference) = github_source(repository, reference.as_deref())?;
            let client = github_client()?;
            let send = |req| async { client.execute(req).await.map_err(fetch_error) };
            tokio::time::timeout(
                Duration::from_secs(30),
                github_index(&client, &repo, &reference, &allowed, access, &send),
            )
            .await
            .map_err(|_| IntakeError::FetchTimeout)??
        }
        Source::Https { url } => {
            network_gate(allowed())?;
            let get = async {
                let response = crate::mcp::oauth::fetch_public_metadata(url)
                    .await
                    .map_err(|_| IntakeError::FetchFailed)?;
                accept_fetch_status(response.status())?;
                bounded_body(response, INDEX_BYTES).await
            };
            tokio::time::timeout(Duration::from_secs(12), get)
                .await
                .map_err(|_| IntakeError::FetchTimeout)??
        }
    };
    if !matches!(source, Source::Local { .. }) {
        network_gate(allowed())?;
    }
    parse(identity(&source), source, &data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn github() -> Source {
        Source::Github {
            repository: "https://github.com/acme/tools".into(),
            reference: Some("catalog/release".into()),
        }
    }

    fn fixture() -> Vec<u8> {
        serde_json::to_vec(&json!({
            "name":"forge-tools", "owner":{"name":"Forge"},
            "plugins":[
                {"name":"local-note","source":"./plugins/note","description":"A note skill"},
                {"name":"outside","source":{"source":"github","repo":"Other/Package","ref":"release"}},
                {"name":"pin","source":{"source":"github","repo":"Other/Pinned","sha":"a".repeat(40)}},
                {"name":"skip-npm","source":{"source":"npm","package":"unused"}}
            ]
        })).unwrap()
    }

    #[test]
    fn claude_listing_resolves_relative_paths_and_github_refs_not_other_adapters() {
        let index = parse("fixture".into(), github(), &fixture()).unwrap();
        assert_eq!(index.entries.len(), 3);
        assert_eq!(
            index.entries[0].source,
            PackageSource::Github {
                repository: "https://github.com/acme/tools".into(),
                reference: Some("catalog/release".into()),
                subdirectory: Some("plugins/note".into()),
            }
        );
        assert!(matches!(&index.entries[1].source, PackageSource::Github {
            repository, reference: Some(reference), subdirectory: None
        } if repository == "https://github.com/other/package" && reference == "release"));
        assert!(matches!(&index.entries[2].source, PackageSource::Github {
            reference: Some(sha), ..
        } if fixed_reference(sha)));
    }

    #[test]
    fn clew_index_and_path_escape_validation() {
        let data = br#"{"version":1,"plugins":[{"id":"demo","repository":"https://github.com/owner/tools","reference":"v1"}]}"#;
        let index = parse("fixture".into(), github(), data).unwrap();
        assert_eq!(index.entries.len(), 1);
        for bad in [
            "../escape",
            "./plugins/../../escape",
            "/etc",
            "C:/x",
            "./p/%2e%2e",
            "plugins\\outside",
        ] {
            assert_eq!(
                github().relative_entry(bad),
                Err(IntakeError::UnsafePath),
                "{bad}"
            );
        }
        for bad in [
            "http://example.net/index.json",
            "https://name@example.net/index.json",
        ] {
            assert_eq!(
                Source::Https { url: bad.into() }.normalized(),
                Err(IntakeError::InvalidSource),
                "{bad}"
            );
        }
    }

    #[test]
    fn authorized_https_catalogs_use_host_dns_without_address_classification() {
        for raw in [
            "https://localhost/index.json",
            "https://127.0.0.1/index.json",
            "https://192.168.1.10/index.json",
            "https://[fc00::1]/index.json",
            "https://198.18.0.1/index.json",
            "https://plugins.local/index.json",
        ] {
            let source = Source::Https { url: raw.into() };
            assert_eq!(source.normalized(), Ok(source.clone()));
        }
    }

    #[test]
    fn hosted_catalog_preserves_query_and_only_redacts_diagnostics() {
        for query in [
            "raw=1",
            "key=stable&code=zh",
            "X-Amz-Signature=abc&sig=xyz",
            "format=json&v=v2&cdn-cache=a%2Bb&lang=zh&lang=en",
        ] {
            let url = format!("https://cdn.example.net/marketplace.json?{query}");
            let source = Source::Https { url: url.clone() };
            let normalized = source.normalized().unwrap();
            assert_eq!(normalized, source);
            let wire = serde_json::to_value(&normalized).unwrap();
            assert_eq!(wire["url"], url);
            assert_eq!(
                crate::mcp::oauth::public_metadata_url(&url)
                    .unwrap()
                    .query(),
                Some(query)
            );
            let diagnostics = format!("{normalized:?}");
            assert!(diagnostics.contains("cdn.example.net"));
            assert!(!diagnostics.contains(query));
        }
        // Cloud functions need not end in .json and fragments are client-only.
        let raw = "https://cdn.example.net/catalog?signature=fixture#feed";
        assert_eq!(
            Source::Https { url: raw.into() }.normalized(),
            Ok(Source::Https { url: raw.into() })
        );
        for url in [
            "http://example.net/index.json?raw=1",
            "https://@example.net/index.json?raw=1",
            "https://reader@example.net/index.json?raw=1",
            "https://reader:password@example.net/index.json?raw=1",
            "https://[invalid/index.json?raw=1",
        ] {
            assert_eq!(
                Source::Https { url: url.into() }.normalized(),
                Err(IntakeError::InvalidSource),
                "{url}"
            );
        }
    }

    #[tokio::test]
    async fn local_index_is_read_only_and_link_cannot_escape_catalog_root() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        fs::create_dir(root.join(".claude-plugin")).unwrap();
        fs::write(
            root.join(INDEX_PATHS[0]),
            br#"{"name":"local","plugins":[{"name":"one","source":"./p"}]}"#,
        )
        .unwrap();
        let index = inspect(
            &Source::Local { path: root.clone() },
            || false,
            || async {
                panic!("local catalog requested GitHub credentials");
            },
        )
        .await
        .unwrap();
        assert_eq!(
            index.entries[0].source,
            PackageSource::Local {
                path: root.clone(),
                subdirectory: Some("p".into())
            }
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.parent().unwrap(), root.join("p")).unwrap();
            assert!(matches!(
                super::super::inspect(&index.entries[0].source, false).await,
                Err(IntakeError::UnsafePath)
            ));
        }
    }

    #[tokio::test]
    async fn github_index_uses_immutable_blobs_and_protected_access_only_for_private_repo() {
        for private in [false, true] {
            let manifest = fixture();
            let commit = "1".repeat(40);
            let tree = "2".repeat(40);
            let nested = "3".repeat(40);
            let blob = git_blob_digest(&manifest);
            let seen = AtomicUsize::new(0);
            let grants = AtomicUsize::new(0);
            let client = github_client().unwrap();
            let sender = |req: Request| {
                let i = seen.fetch_add(1, Ordering::SeqCst);
                assert_eq!(req.url().host_str(), Some("api.github.com"));
                assert_eq!(
                    req.headers().contains_key(reqwest::header::AUTHORIZATION),
                    private && i > 0
                );
                let (status, payload) = if private && i == 0 {
                    (404, Vec::new())
                } else {
                    match i - usize::from(private) {
                        0 => {
                            assert!(req.url().path().ends_with("/commits/catalog%2Frelease"));
                            (200, serde_json::to_vec(&json!({"sha":commit,"commit":{"tree":{"sha":tree}}})).unwrap())
                        }
                        1 => (200, serde_json::to_vec(&json!({"sha":tree,"truncated":false,"tree":[
                            {"path":".claude-plugin","mode":"040000","type":"tree","sha":nested}
                        ]})).unwrap()),
                        2 => (200, serde_json::to_vec(&json!({"sha":nested,"truncated":false,"tree":[
                            {"path":"marketplace.json","mode":"100644","type":"blob","sha":blob,"size":manifest.len()}
                        ]})).unwrap()),
                        3 => {
                            assert!(req.url().path().ends_with(&blob));
                            (200, manifest.clone())
                        }
                        _ => panic!("unexpected fetch"),
                    }
                };
                std::future::ready(Ok(Response::from(
                    http::Response::builder()
                        .status(status)
                        .body(payload)
                        .unwrap(),
                )))
            };
            let repo = github_parts("acme", "tools").unwrap();
            let data = github_index(
                &client,
                &repo,
                "catalog/release",
                &|| true,
                || async {
                    grants.fetch_add(1, Ordering::SeqCst);
                    Some(OAuthAccess::new("synthetic-catalog-fixture", 0).unwrap())
                },
                &sender,
            )
            .await
            .unwrap();
            assert_eq!(data, manifest);
            assert_eq!(grants.load(Ordering::SeqCst), usize::from(private));
        }
    }
    #[tokio::test]
    async fn selected_github_subdirectory_fetches_only_the_relative_package_and_keeps_origin() {
        let client = github_client().unwrap();
        let repo = github_parts("acme", "tools").unwrap();
        let manifest = br#"{"$schema":"https://agent-plugins.org/schemas/1.0.0/plugin.schema.json","name":"note","version":"1.0.0"}"#;
        let commit = "1".repeat(40);
        let root = "2".repeat(40);
        let plugins = "3".repeat(40);
        let note = "4".repeat(40);
        let blob = git_blob_digest(manifest);
        let seen = AtomicUsize::new(0);
        let sender = |req: Request| {
            assert!(!req.headers().contains_key(reqwest::header::AUTHORIZATION));
            let step = seen.fetch_add(1, Ordering::SeqCst);
            let response = match step {
                0 => json!({"sha":commit,"commit":{"tree":{"sha":root}}}),
                1 => {
                    assert!(req.url().path().ends_with(&root) && req.url().query().is_none());
                    json!({"sha":root,"truncated":false,"tree":[{"path":"plugins","mode":"040000","type":"tree","sha":plugins}]})
                }
                2 => {
                    assert!(req.url().path().ends_with(&plugins) && req.url().query().is_none());
                    json!({"sha":plugins,"truncated":false,"tree":[{"path":"note","mode":"040000","type":"tree","sha":note}]})
                }
                3 => {
                    assert!(
                        req.url().path().ends_with(&note)
                            && req.url().query() == Some("recursive=1")
                    );
                    json!({"sha":note,"truncated":false,"tree":[{"path":"plugin.json","mode":"100644","type":"blob","sha":blob,"size":manifest.len()}]})
                }
                4 => {
                    assert_eq!(req.url().host_str(), Some("raw.githubusercontent.com"));
                    assert!(
                        req.url()
                            .path()
                            .ends_with(&format!("/{commit}/plugins/note/plugin.json"))
                    );
                    return std::future::ready(Ok(Response::from(http::Response::new(
                        manifest.to_vec(),
                    ))));
                }
                _ => panic!("unrelated repository transfer"),
            };
            std::future::ready(Ok(Response::from(http::Response::new(
                serde_json::to_vec(&response).unwrap(),
            ))))
        };
        let package = github_package_with(
            &client,
            repo,
            "catalog/release",
            Some("plugins/note"),
            &|| true,
            || async { panic!("public package asked for credentials") },
            &sender,
        )
        .await
        .unwrap();
        assert_eq!(package.id, "note");
        assert!(
            matches!(package.origin, PackageOrigin::Github { subdirectory: Some(path), .. } if path == "plugins/note")
        );
        assert_eq!(seen.load(Ordering::SeqCst), 5);
    }
}
