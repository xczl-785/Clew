use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Component, Path},
};

use super::{SkillDocument, SkillError, SkillId, SkillLimits, SkillPackage, SkillResource};

pub(crate) fn parse_metadata(text: &str) -> Result<(String, String), SkillError> {
    if text.contains('\0') {
        return Err(SkillError::InvalidUtf8);
    }
    let mut lines = text.trim_start_matches('\u{feff}').split_inclusive('\n');
    if lines.next().map(|line| line.trim_end_matches(['\r', '\n'])) != Some("---") {
        return Err(SkillError::InvalidPackage);
    }
    let mut front_matter = String::new();
    let mut closed = false;
    for line in lines {
        if line.trim_end_matches(['\r', '\n']) == "---" {
            closed = true;
            break;
        }
        front_matter.push_str(line);
    }
    if !closed {
        return Err(SkillError::InvalidPackage);
    }
    let metadata: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&front_matter).map_err(|_| SkillError::InvalidPackage)?;
    let mapping = metadata.as_mapping().ok_or(SkillError::InvalidPackage)?;
    let field = |key: &str| {
        mapping
            .get(serde_yaml_ng::Value::String(key.to_owned()))
            .and_then(serde_yaml_ng::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .ok_or(SkillError::InvalidPackage)
    };
    Ok((field("name")?, field("description")?))
}

/// Treat alternate casing of the reserved layout as managed, never as an
/// ordinary untrusted-source exemption. Canonicalization alone can preserve
/// alternate names on case-insensitive filesystems.
fn resembles_external_layout(root: &Path) -> bool {
    let name = |depth| root.ancestors().nth(depth)?.file_name()?.to_str();
    name(1).is_some_and(|n| n.eq_ignore_ascii_case("skills"))
        && name(2).is_some_and(|n| n.len() == 64 && n.bytes().all(|b| b.is_ascii_hexdigit()))
        && name(3).is_some_and(|n| {
            n.len() <= 64
                && crate::external_plugin_package::valid_plugin_id(&n.to_ascii_lowercase())
        })
        && name(4).is_some_and(|n| n.eq_ignore_ascii_case("external"))
        && name(5).is_some_and(|n| n.eq_ignore_ascii_case("plugins"))
}

pub(super) fn ensure_current_external(root: &Path) -> Result<(), SkillError> {
    if resembles_external_layout(root) && !crate::plugins::external_skill_enabled(root) {
        return Err(SkillError::SelectionChanged);
    }
    Ok(())
}

pub(crate) fn read_package(path: &Path, limits: &SkillLimits) -> Result<SkillDocument, SkillError> {
    limits.validate()?;
    if path.file_name().is_none_or(|name| name != "SKILL.md") {
        return Err(SkillError::InvalidPackage);
    }
    let declared_root = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    // An ordinary linked package can be explicitly configured, but an already
    // managed package path must not silently switch owners through a link.
    let declared_external = resembles_external_layout(declared_root);
    if declared_external
        && (crate::plugins::external_skill_identity(declared_root).is_none()
            || !crate::plugins::is_direct(declared_root))
    {
        return Err(SkillError::SelectionChanged);
    }
    let root = declared_root.canonicalize().map_err(io_error)?;
    let identity = path.canonicalize().map_err(io_error)?;
    if !identity.starts_with(&root) {
        return Err(SkillError::PathEscapesPackage);
    }
    let external = resembles_external_layout(&root);
    if declared_external && !external {
        return Err(SkillError::SelectionChanged);
    }
    let content = if external {
        // Read exactly the bytes approved by intake, never an extra on-disk
        // file or the untrusted publisher's host UI/activation settings.
        read_external_text(&root, Path::new("SKILL.md"), limits.max_package_bytes)?
    } else {
        read_text(&identity, limits.max_package_bytes)?
    };
    let (name, description) = parse_metadata(&content)?;
    let metadata = if external {
        HostMetadata::default()
    } else {
        read_host_metadata(&root, limits)?
    };
    Ok(SkillDocument {
        package: SkillPackage {
            id: SkillId(identity),
            root,
            name,
            description,
            allow_implicit_invocation: !external && metadata.allow_implicit_invocation,
            display_name: metadata.display_name,
            short_description: metadata.short_description,
        },
        content,
    })
}

pub(crate) fn read_resource(
    package: &SkillPackage,
    relative: &Path,
    start: usize,
    end: usize,
    limits: &SkillLimits,
) -> Result<SkillResource, SkillError> {
    limits.validate()?;
    if start == 0 || end < start {
        return Err(SkillError::InvalidRange);
    }
    if relative.is_absolute() || relative.has_root() {
        return Err(SkillError::AbsolutePath);
    }
    if relative
        .components()
        .any(|component| component == Component::ParentDir)
    {
        return Err(SkillError::ParentTraversal);
    }
    let relative_text = relative.to_str().ok_or(SkillError::UnsupportedPath)?;
    // Reject drive-relative names and Windows alternate streams on every host.
    if relative_text.is_empty() || relative_text.contains([':', '\0']) {
        return Err(SkillError::UnsupportedPath);
    }
    let text = if resembles_external_layout(&package.root) {
        read_external_text(&package.root, relative, limits.max_resource_file_bytes)?
    } else {
        let path = package
            .root
            .join(relative)
            .canonicalize()
            .map_err(io_error)?;
        if !path.starts_with(&package.root) {
            return Err(SkillError::PathEscapesPackage);
        }
        read_text(&path, limits.max_resource_file_bytes)?
    };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    if start > lines.len() {
        return Err(SkillError::LineOutOfBounds);
    }
    let mut content = String::new();
    let mut end_line = start;
    let mut partial_line = false;
    for (offset, line) in lines
        .iter()
        .enumerate()
        .take(end)
        .skip(start - 1)
        .take(limits.max_resource_lines)
    {
        let remaining = limits.max_resource_bytes - content.len();
        let mut length = line.len().min(remaining);
        while !line.is_char_boundary(length) {
            length -= 1;
        }
        content.push_str(&line[..length]);
        end_line = offset + 1;
        if length < line.len() {
            partial_line = true;
            break;
        }
        if content.len() == limits.max_resource_bytes {
            break;
        }
    }
    Ok(SkillResource {
        relative_path: relative.to_path_buf(),
        content,
        start_line: start,
        end_line,
        has_more: partial_line || end_line < lines.len(),
    })
}

fn read_external_text(root: &Path, relative: &Path, limit: u64) -> Result<String, SkillError> {
    let mut snapshot =
        crate::plugins::external_skill_snapshot(root).ok_or(SkillError::SelectionChanged)?;
    let name = root
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(SkillError::UnsupportedPath)?;
    let mut key = format!("skills/{name}");
    for part in relative.components() {
        if let Component::Normal(part) = part {
            key.push('/');
            key.push_str(part.to_str().ok_or(SkillError::UnsupportedPath)?);
        } else {
            return Err(SkillError::UnsupportedPath);
        }
    }
    decode_text(
        snapshot.files.remove(&key).ok_or(SkillError::NotFound)?,
        limit,
    )
}

fn io_error(error: io::Error) -> SkillError {
    match error.kind() {
        io::ErrorKind::NotFound => SkillError::NotFound,
        kind => SkillError::Io(kind),
    }
}

fn read_text(path: &Path, limit: u64) -> Result<String, SkillError> {
    if !fs::metadata(path).map_err(io_error)?.is_file() {
        return Err(SkillError::NotAFile);
    }
    let file = File::open(path).map_err(io_error)?;
    if !file.metadata().map_err(io_error)?.is_file() {
        return Err(SkillError::NotAFile);
    }
    let mut bytes = Vec::new();
    file.take(limit.checked_add(1).ok_or(SkillError::InvalidLimits)?)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    decode_text(bytes, limit)
}

fn decode_text(bytes: Vec<u8>, limit: u64) -> Result<String, SkillError> {
    if bytes.len() as u64 > limit {
        return Err(SkillError::FileTooLarge);
    }
    if bytes.contains(&0) {
        return Err(SkillError::InvalidUtf8);
    }
    String::from_utf8(bytes).map_err(|_| SkillError::InvalidUtf8)
}

struct HostMetadata {
    allow_implicit_invocation: bool,
    display_name: Option<String>,
    short_description: Option<String>,
}

impl Default for HostMetadata {
    fn default() -> Self {
        Self {
            allow_implicit_invocation: true,
            display_name: None,
            short_description: None,
        }
    }
}

fn read_host_metadata(root: &Path, limits: &SkillLimits) -> Result<HostMetadata, SkillError> {
    let agents = root.join("agents");
    match fs::symlink_metadata(&agents) {
        Ok(_) => {
            if !agents.canonicalize().map_err(io_error)?.starts_with(root) {
                return Err(SkillError::PathEscapesPackage);
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(HostMetadata::default()),
        Err(error) => return Err(io_error(error)),
    }
    let policy_path = agents.join("openai.yaml");
    match fs::symlink_metadata(&policy_path) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(HostMetadata::default()),
        Err(error) => return Err(io_error(error)),
    }
    let policy_path = policy_path.canonicalize().map_err(io_error)?;
    if !policy_path.starts_with(root) {
        return Err(SkillError::PathEscapesPackage);
    }
    let text = read_text(&policy_path, limits.max_package_bytes)?;
    let document: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&text).map_err(|_| SkillError::InvalidPolicy)?;
    let document = document.as_mapping().ok_or(SkillError::InvalidPolicy)?;
    let mut metadata = HostMetadata::default();
    if let Some(policy) = document.get(serde_yaml_ng::Value::String("policy".into())) {
        let policy = policy.as_mapping().ok_or(SkillError::InvalidPolicy)?;
        if let Some(value) = policy.get(serde_yaml_ng::Value::String(
            "allow_implicit_invocation".into(),
        )) {
            metadata.allow_implicit_invocation =
                value.as_bool().ok_or(SkillError::InvalidPolicy)?;
        }
    }
    if let Some(interface) = document.get(serde_yaml_ng::Value::String("interface".into())) {
        let interface = interface.as_mapping().ok_or(SkillError::InvalidInterface)?;
        metadata.display_name = interface_text(interface, "display_name", 128)?;
        metadata.short_description = interface_text(interface, "short_description", 512)?;
    }
    Ok(metadata)
}

fn interface_text(
    mapping: &serde_yaml_ng::Mapping,
    key: &str,
    max_chars: usize,
) -> Result<Option<String>, SkillError> {
    let Some(value) = mapping.get(serde_yaml_ng::Value::String(key.into())) else {
        return Ok(None);
    };
    let text = value.as_str().ok_or(SkillError::InvalidInterface)?.trim();
    if text.chars().count() > max_chars || text.chars().any(char::is_control) {
        return Err(SkillError::InvalidInterface);
    }
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    struct Case(PathBuf);

    impl Case {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let root = std::env::temp_dir().join(format!(
                "skills-package-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        fn skill(&self) -> PathBuf {
            let path = self.0.join("SKILL.md");
            fs::write(
                &path,
                "---\nname: method\ndescription: inspect code\n---\nRead first.\n",
            )
            .unwrap();
            path
        }
    }

    impl Drop for Case {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn metadata_supports_yaml_quoted_and_multiline_values() {
        let text = "---\nname: 'inspect: code'\ndescription: >-\n  Read behavior\n  before changing code.\nextension: [ignored]\n---\n# Instructions\n";
        assert_eq!(
            parse_metadata(text).unwrap(),
            (
                "inspect: code".into(),
                "Read behavior before changing code.".into()
            )
        );
    }

    #[test]
    fn metadata_rejects_missing_empty_malformed_and_non_string_fields() {
        for text in [
            "name: skill\ndescription: instructions",
            "---\nname: skill\n---\nbody",
            "---\nname: ' '\ndescription: useful\n---\n",
            "---\nname: skill\ndescription: []\n---\n",
            "---\nname: [\ndescription: useful\n---\n",
            "---\nname: 123\ndescription: useful\n---\n",
            "---\nname: skill\ndescription: useful\n",
        ] {
            assert!(parse_metadata(text).is_err(), "accepted {text:?}");
        }
    }

    #[test]
    fn interface_fields_fallback_validate_and_reload_without_changing_identity() {
        let case = Case::new();
        let path = case.skill();
        let limits = SkillLimits::default();
        let original = read_package(&path, &limits).unwrap();
        assert_eq!(original.package.display_name(), "method");
        assert_eq!(original.package.short_description(), "inspect code");
        fs::create_dir(case.0.join("agents")).unwrap();
        let config = case.0.join("agents/openai.yaml");
        fs::write(&config, "interface:\n  display_name: 架构分析\n  short_description: 检查职责边界\n  icon_small: ignored.png\ndependencies: {tools: []}\npolicy:\n  allow_implicit_invocation: false\n").unwrap();
        let updated = read_package(&path, &limits).unwrap();
        assert_eq!(updated.package.display_name(), "架构分析");
        assert_eq!(updated.package.short_description(), "检查职责边界");
        assert_eq!(updated.package.id(), original.package.id());
        assert_eq!(updated.package.name(), "method");
        assert_eq!(updated.package.description(), "inspect code");
        assert!(!updated.package.allows_implicit_invocation());
        fs::write(
            &config,
            "interface: {display_name: ' ', short_description: ''}",
        )
        .unwrap();
        let fallback = read_package(&path, &limits).unwrap();
        assert_eq!(fallback.package.display_name(), "method");
        assert_eq!(fallback.package.short_description(), "inspect code");
        for invalid in [
            "interface: []".to_owned(),
            "interface: {display_name: 42}".to_owned(),
            "interface: {short_description: null}".to_owned(),
            "interface: {display_name: \"a\\nb\"}".to_owned(),
            format!("interface: {{display_name: '{}' }}", "x".repeat(129)),
            format!("interface: {{short_description: '{}' }}", "x".repeat(513)),
        ] {
            fs::write(&config, invalid).unwrap();
            assert!(matches!(
                read_package(&path, &limits),
                Err(SkillError::InvalidInterface)
            ));
        }
        fs::remove_file(config).unwrap();
        assert_eq!(
            read_package(&path, &limits).unwrap().package.display_name(),
            "method"
        );
    }

    #[test]
    fn package_reads_current_body_and_strict_known_policy() {
        let case = Case::new();
        let path = case.skill();
        let limits = SkillLimits::default();
        let document = read_package(&path, &limits).unwrap();
        assert!(document.package.allow_implicit_invocation);
        assert!(document.content.ends_with("Read first.\n"));
        assert_eq!(document.package.id.0, path.canonicalize().unwrap());
        fs::create_dir(case.0.join("agents")).unwrap();
        let policy = case.0.join("agents/openai.yaml");
        fs::write(
            &policy,
            "interface:\n  display_name: ignored\npolicy:\n  allow_implicit_invocation: false\n",
        )
        .unwrap();
        assert!(
            !read_package(&path, &limits)
                .unwrap()
                .package
                .allow_implicit_invocation
        );
        for malformed in [
            "policy: []",
            "policy:\n  allow_implicit_invocation: 'false'",
            "policy:\n  allow_implicit_invocation: null",
            "policy: [",
        ] {
            fs::write(&policy, malformed).unwrap();
            assert!(matches!(
                read_package(&path, &limits),
                Err(SkillError::InvalidPolicy)
            ));
        }
    }

    #[test]
    fn package_rejects_oversized_invalid_utf8_and_nul_text() {
        let case = Case::new();
        let path = case.skill();
        let limits = SkillLimits {
            max_package_bytes: 8,
            ..SkillLimits::default()
        };
        assert!(matches!(
            read_package(&path, &limits),
            Err(SkillError::FileTooLarge)
        ));
        for bytes in [
            vec![0xff],
            b"---\nname: a\ndescription: b\n---\n\0".to_vec(),
        ] {
            fs::write(&path, bytes).unwrap();
            assert!(matches!(
                read_package(&path, &SkillLimits::default()),
                Err(SkillError::InvalidUtf8)
            ));
        }
    }

    #[test]
    fn resource_preserves_ranges_and_reports_bounded_remaining_content() {
        let case = Case::new();
        let package = read_package(&case.skill(), &SkillLimits::default())
            .unwrap()
            .package;
        fs::write(
            case.0.join("reference.md"),
            "first\nsecond\n中文末行\nlast\n",
        )
        .unwrap();
        let limits = SkillLimits {
            max_resource_lines: 1,
            ..SkillLimits::default()
        };
        let resource = read_resource(&package, Path::new("reference.md"), 2, 4, &limits).unwrap();
        assert_eq!(resource.content, "second\n");
        assert_eq!(
            (resource.start_line, resource.end_line, resource.has_more),
            (2, 2, true)
        );
        let limits = SkillLimits {
            max_resource_bytes: 4,
            ..SkillLimits::default()
        };
        let resource = read_resource(&package, Path::new("reference.md"), 3, 3, &limits).unwrap();
        assert_eq!(resource.content, "中");
        assert!(resource.has_more);
    }

    #[test]
    fn resource_rejects_escape_invalid_ranges_binary_and_large_files() {
        let case = Case::new();
        let limits = SkillLimits::default();
        let package = read_package(&case.skill(), &limits).unwrap().package;
        assert!(matches!(
            read_resource(&package, &case.0.join("SKILL.md"), 1, 1, &limits),
            Err(SkillError::AbsolutePath)
        ));
        assert!(matches!(
            read_resource(&package, Path::new("../outside"), 1, 1, &limits),
            Err(SkillError::ParentTraversal)
        ));
        assert!(matches!(
            read_resource(&package, Path::new("SKILL.md"), 0, 1, &limits),
            Err(SkillError::InvalidRange)
        ));
        assert!(matches!(
            read_resource(&package, Path::new("SKILL.md"), 99, 100, &limits),
            Err(SkillError::LineOutOfBounds)
        ));
        fs::write(case.0.join("binary"), [0, 1, 2]).unwrap();
        assert!(matches!(
            read_resource(&package, Path::new("binary"), 1, 1, &limits),
            Err(SkillError::InvalidUtf8)
        ));
        let limits = SkillLimits {
            max_resource_file_bytes: 2,
            ..limits
        };
        assert!(matches!(
            read_resource(&package, Path::new("SKILL.md"), 1, 1, &limits),
            Err(SkillError::FileTooLarge)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn package_and_resource_reject_internal_symlink_escapes() {
        use std::os::unix::fs::symlink;
        let case = Case::new();
        let outside = Case::new();
        let outside_skill = outside.skill();
        let limits = SkillLimits::default();
        symlink(&outside_skill, case.0.join("SKILL.md")).unwrap();
        assert!(matches!(
            read_package(&case.0.join("SKILL.md"), &limits),
            Err(SkillError::PathEscapesPackage)
        ));
        fs::remove_file(case.0.join("SKILL.md")).unwrap();
        let package = read_package(&case.skill(), &limits).unwrap().package;
        symlink(&outside_skill, case.0.join("escape")).unwrap();
        assert!(matches!(
            read_resource(&package, Path::new("escape"), 1, 1, &limits),
            Err(SkillError::PathEscapesPackage)
        ));
        symlink(&outside.0, case.0.join("agents")).unwrap();
        fs::write(outside.0.join("openai.yaml"), "policy: {}\n").unwrap();
        assert!(matches!(
            read_package(&case.0.join("SKILL.md"), &limits),
            Err(SkillError::PathEscapesPackage)
        ));
    }

    #[cfg(windows)]
    #[test]
    fn linked_package_root_is_allowed_but_internal_junctions_cannot_escape() {
        fn junction(target: &Path, link: &Path) {
            let output = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .expect("junction command should run");
            assert!(
                output.status.success(),
                "test requires NTFS junction support"
            );
        }

        let case = Case::new();
        let outside = Case::new();
        let installed = Case::new();
        let path = case.skill();
        outside.skill();
        let limits = SkillLimits::default();
        let linked_root = installed.0.join("linked-package");
        junction(&case.0, &linked_root);
        let package = read_package(&linked_root.join("SKILL.md"), &limits)
            .unwrap()
            .package;
        assert_eq!(package.id.0, path.canonicalize().unwrap());
        junction(&outside.0, &case.0.join("escape"));
        assert!(matches!(
            read_resource(&package, Path::new("escape/SKILL.md"), 1, 5, &limits),
            Err(SkillError::PathEscapesPackage)
        ));
        junction(&outside.0, &case.0.join("agents"));
        fs::write(outside.0.join("openai.yaml"), "policy: {}\n").unwrap();
        assert!(matches!(
            read_package(&path, &limits),
            Err(SkillError::PathEscapesPackage)
        ));
        // Remove junctions explicitly while their resolved targets are known;
        // fixture cleanup must never recurse through an outside target.
        fs::remove_dir(case.0.join("agents")).unwrap();
        fs::remove_dir(case.0.join("escape")).unwrap();
        fs::remove_dir(linked_root).unwrap();
    }
}
