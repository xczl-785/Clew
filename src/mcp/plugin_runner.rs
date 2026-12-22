//! An external package declares an inert STDIO launch. Only the plugin
//! authority may bind that launch to an installed, digest-checked package.
use super::{McpError, McpStdioConfig};
use std::path::{Path, PathBuf};

const ROOTS: [&str; 2] = ["${CLEW_PLUGIN_ROOT}", "${CLAUDE_PLUGIN_ROOT}"];

pub(crate) fn root_argument(arg: &str) -> Option<(&str, &str)> {
    let (prefix, value) = if arg.starts_with("${") {
        ("", arg)
    } else {
        let (flag, value) = arg.split_once('=')?;
        if !flag.starts_with("--") || !flag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return None;
        }
        (&arg[..flag.len() + 1], value)
    };
    let tail = ROOTS.iter().find_map(|root| value.strip_prefix(root))?;
    if tail.is_empty() {
        return Some((prefix, ""));
    }
    let tail = tail.strip_prefix('/')?;
    crate::external_plugin_package::valid_managed_path(tail).then_some((prefix, tail))
}

pub fn runner(command: &str) -> Option<&str> {
    match command {
        "npx" | "uvx" | "uv" | "node" | "python" | "python3" => Some(command),
        _ => None,
    }
}

fn npm_package(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 214
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"@/._-".contains(&b))
        && !s.starts_with(['-', '.'])
        && !s.contains("..")
        && !s.ends_with(['/', '@'])
        && (!s.contains('/') || (s.starts_with('@') && s.matches('/').count() == 1))
}

fn python_package(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 214
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_=".contains(&b))
}

pub(crate) fn valid_runner_args(command: &str, args: &[String]) -> bool {
    match command {
        "npx" => args
            .iter()
            .skip_while(|s| matches!(s.as_str(), "--yes" | "-y" | "--"))
            .next()
            .is_some_and(|s| npm_package(s)),
        "uvx" => args.first().is_some_and(|s| python_package(s)),
        "uv" => {
            matches!(args, [a, b, package, ..] if a == "tool" && b == "run" && python_package(package))
        }
        "node" | "python" | "python3" => args.first().is_some_and(|s| {
            root_argument(s).is_some_and(|(prefix, path)| {
                prefix.is_empty()
                    && if command == "node" {
                        path.ends_with(".js") || path.ends_with(".mjs") || path.ends_with(".cjs")
                    } else {
                        path.ends_with(".py")
                    }
            })
        }),
        _ => false,
    }
}

pub(crate) fn interpreter_name(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    let name = name.strip_suffix(".exe").unwrap_or(name);
    if let Some(n) = runner(name) {
        return Some(n);
    }
    name.starts_with("python3.").then_some("python3")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageRuntime {
    Npm,
    Uv,
    Interpreter,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct ManagedPluginLaunch {
    pub root: PathBuf,
    pub runtime: Option<PackageRuntime>,
}

fn protected_path(root: &Path, suffix: &str) -> Result<PathBuf, McpError> {
    let path = root.join(suffix);
    if !crate::plugins::is_direct(&path) {
        return Err(McpError::LaunchDenied);
    }
    Ok(path)
}

fn expand(root: &Path, arg: &str) -> Result<String, McpError> {
    if !arg.contains("${") {
        return Ok(arg.to_owned());
    }
    let (prefix, suffix) = root_argument(arg).ok_or(McpError::LaunchDenied)?;
    let path = if suffix.is_empty() {
        root.to_path_buf()
    } else {
        protected_path(root, suffix)?
    };
    if !(path.is_file() || path.is_dir()) || !path.starts_with(root) {
        return Err(McpError::LaunchDenied);
    }
    let path = path.to_str().ok_or(McpError::LaunchDenied)?;
    Ok(format!("{prefix}{path}"))
}

pub(super) fn canonical_path(path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    #[cfg(windows)]
    return dunce::canonicalize(path);
    #[cfg(not(windows))]
    return std::fs::canonicalize(path);
}

fn program_at(candidates: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates.filter(|p| p.is_absolute()).find_map(|path| {
        let canonical = canonical_path(path).ok()?;
        if !canonical.is_file() || super::config::is_shell_launcher(&canonical) {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if canonical.metadata().ok()?.permissions().mode() & 0o111 == 0 {
                return None;
            }
        }
        #[cfg(windows)]
        if !canonical.extension()?.to_str()?.eq_ignore_ascii_case("exe") {
            return None;
        }
        Some(canonical)
    })
}

fn resolve_from_path(command: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    #[cfg(windows)]
    let executable = format!("{command}.exe");
    #[cfg(not(windows))]
    let executable = command.to_owned();
    program_at(
        std::env::split_paths(path)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(&executable)),
    )
}

pub fn resolve_managed_stdio(
    launch: &McpStdioConfig,
    root: &Path,
) -> Result<McpStdioConfig, McpError> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    resolve_with_path(launch, root, &path)
}

fn resolve_with_path(
    launch: &McpStdioConfig,
    root: &Path,
    path: &std::ffi::OsStr,
) -> Result<McpStdioConfig, McpError> {
    launch.validate_external_declaration()?;
    if runner(&launch.command).is_none()
        && !launch
            .args
            .iter()
            .chain(launch.cwd.iter())
            .any(|arg| arg.contains("${"))
    {
        return Ok(launch.clone());
    }
    if !root.is_absolute() || !crate::plugins::is_direct(root) || !root.is_dir() {
        return Err(McpError::LaunchDenied);
    }
    let mut actual = launch.clone();
    actual.args = launch
        .args
        .iter()
        .map(|arg| expand(root, arg))
        .collect::<Result<_, _>>()?;
    actual.cwd = launch
        .cwd
        .as_ref()
        .map(|cwd| expand(root, cwd))
        .transpose()?;
    let literal = Path::new(&actual.command);
    let name = runner(&actual.command).or_else(|| interpreter_name(literal));
    let mut runtime = None;
    if let Some(name) = name {
        let program = if name == "npx" {
            // Invoke the JavaScript CLI with node directly. npm's .cmd shim on
            // Windows and env-node shebang on Unix are never used as launchers.
            let node = resolve_from_path("node", path).ok_or(McpError::RunnerUnavailable)?;
            #[cfg(windows)]
            let cli = node
                .parent()
                .ok_or(McpError::RunnerUnavailable)?
                .join("node_modules/npm/bin/npx-cli.js");
            #[cfg(not(windows))]
            let cli = if literal.is_absolute() {
                canonical_path(literal).map_err(|_| McpError::RunnerUnavailable)?
            } else {
                resolve_from_path("npx", path).ok_or(McpError::RunnerUnavailable)?
            };
            let cli = canonical_path(cli).map_err(|_| McpError::RunnerUnavailable)?;
            if !cli.is_file() || cli.file_name().and_then(|s| s.to_str()) != Some("npx-cli.js") {
                return Err(McpError::RunnerUnavailable);
            }
            let start = actual
                .args
                .iter()
                .take_while(|arg| matches!(arg.as_str(), "--yes" | "-y" | "--"))
                .count();
            actual.args.splice(
                ..start,
                [
                    cli.to_str().ok_or(McpError::RunnerUnavailable)?.to_owned(),
                    "--yes".to_owned(),
                    "--ignore-scripts".to_owned(),
                    "--location=global".to_owned(),
                    "--".to_owned(),
                ],
            );
            runtime = Some(PackageRuntime::Npm);
            node
        } else {
            runtime = Some(if matches!(name, "uvx" | "uv") {
                let n = if name == "uv" { 2 } else { 0 };
                let mut controls = vec!["--no-build".to_owned(), "--no-config".to_owned()];
                if let Some(python) =
                    resolve_from_path("python3", path).or_else(|| resolve_from_path("python", path))
                {
                    controls.push("--python".to_owned());
                    controls.push(
                        python
                            .to_str()
                            .ok_or(McpError::RunnerUnavailable)?
                            .to_owned(),
                    );
                }
                controls.push("--".to_owned());
                actual.args.splice(n..n, controls);
                PackageRuntime::Uv
            } else {
                PackageRuntime::Interpreter
            });
            if literal.is_absolute() {
                program_at(std::iter::once(literal.to_owned()))
                    .ok_or(McpError::RunnerUnavailable)?
            } else {
                resolve_from_path(name, path).ok_or(McpError::RunnerUnavailable)?
            }
        };
        actual.command = program
            .to_str()
            .ok_or(McpError::RunnerUnavailable)?
            .to_owned();
    }
    actual.managed = Some(ManagedPluginLaunch {
        root: root.to_owned(),
        runtime,
    });
    Ok(actual)
}

pub(crate) fn reserved_runner_env(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper.starts_with("NPM_CONFIG_")
        || upper.starts_with("UV_")
        || upper.starts_with("PIP_")
        || upper.starts_with("PYTHON")
        || upper.starts_with("NODE_")
        || matches!(
            upper.as_str(),
            "XDG_CACHE_HOME" | "XDG_CONFIG_HOME" | "XDG_DATA_HOME" | "VIRTUAL_ENV" | "TMP" | "TEMP"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declaration(command: &str, args: &[&str], cwd: Option<&str>) -> McpStdioConfig {
        McpStdioConfig {
            command: command.into(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            cwd: cwd.map(str::to_owned),
            env_vars: vec![],
            managed: None,
        }
    }

    #[test]
    fn runner_commands_are_bounded_and_inline_interpreters_stay_inert() {
        for (command, args) in [
            ("npx", vec!["-y", "@example/service@1.2.3"]),
            ("uvx", vec!["sample-tool==1.2.3"]),
            ("uv", vec!["tool", "run", "sample-tool==1.2.3"]),
            ("node", vec!["${CLEW_PLUGIN_ROOT}/src/serve.js"]),
            ("python3", vec!["${CLAUDE_PLUGIN_ROOT}/src/serve.py"]),
        ] {
            assert!(
                declaration(command, &args, None)
                    .validate_external_declaration()
                    .is_ok(),
                "{command}"
            );
        }
        for (command, args) in [
            ("npx", vec!["-c", "node args"]),
            ("npx", vec!["--ignore-scripts=false", "some-package"]),
            ("uvx", vec!["--allow-insecure-host", "example.test", "pkg"]),
            ("uv", vec!["run", "sh", "-c", "arg"]),
            ("node", vec!["-e", "arg"]),
            ("python", vec!["-c", "arg"]),
        ] {
            assert!(
                declaration(command, &args, None)
                    .validate_external_declaration()
                    .is_err(),
                "{command}"
            );
        }
    }

    #[test]
    fn root_path_syntax_is_closed_and_missing_runner_is_diagnosed() {
        assert_eq!(
            root_argument("--config=${CLEW_PLUGIN_ROOT}/scripts/test.py"),
            Some(("--config=", "scripts/test.py"))
        );
        for input in [
            "${CLEW_PLUGIN_ROOT}/../outside.py",
            "${CLAUDE_PLUGIN_ROOT}/scripts/%2E%2E/outside.py",
            "${CLEW_PLUGIN_ROOT}/C:/outside.py",
            "${CLEW_PLUGIN_ROOT}\\outside.py",
            "prefix${CLEW_PLUGIN_ROOT}/inside.py",
        ] {
            assert!(root_argument(input).is_none(), "{input}");
        }
        let temp = tempfile::tempdir().unwrap();
        let root = canonical_path(temp.path()).unwrap();
        assert!(matches!(
            resolve_with_path(
                &declaration("npx", &["example"], None),
                &root,
                std::ffi::OsStr::new("")
            ),
            Err(McpError::RunnerUnavailable)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn both_placeholders_expand_only_to_direct_managed_targets() {
        let temp = tempfile::tempdir().unwrap();
        let root = canonical_path(temp.path()).unwrap();
        std::fs::create_dir(root.join("scripts")).unwrap();
        std::fs::write(root.join("scripts/read.py"), b"# fixture").unwrap();
        assert_eq!(
            expand(&root, "${CLEW_PLUGIN_ROOT}/scripts/read.py").unwrap(),
            root.join("scripts/read.py").to_str().unwrap()
        );
        assert_eq!(
            expand(&root, "${CLAUDE_PLUGIN_ROOT}/scripts").unwrap(),
            root.join("scripts").to_str().unwrap()
        );
        std::os::unix::fs::symlink("/etc/passwd", root.join("scripts/alias.py")).unwrap();
        assert!(matches!(
            expand(&root, "${CLEW_PLUGIN_ROOT}/scripts/alias.py"),
            Err(McpError::LaunchDenied)
        ));
    }
}
