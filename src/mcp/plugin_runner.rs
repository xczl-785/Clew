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

fn python_source(s: &str) -> bool {
    if !s.is_empty()
        && s.len() <= 214
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_=<>!~,[]".contains(&b))
    {
        return true;
    }
    let url = s.strip_prefix("git+").unwrap_or(s);
    url.starts_with("https://")
        && url::Url::parse(url).is_ok_and(|url| {
            url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
        })
}

fn uv_entry(s: &str, tool: bool) -> bool {
    let lower = s.to_ascii_lowercase();
    let name = lower.split(['=', '[']).next().unwrap_or_default();
    let basename = name.strip_suffix(".exe").unwrap_or(name);
    !super::config::is_shell_launcher(Path::new(basename))
        && !matches!(
            basename,
            "busybox"
                | "wscript"
                | "cscript"
                | "node"
                | "npm"
                | "npx"
                | "uv"
                | "uvx"
                | "py"
                | "ruby"
                | "perl"
                | "awk"
                | "rundll32"
                | "mshta"
                | "wsl"
        )
        && !basename.starts_with("python")
        && !basename.starts_with("pypy")
        && ![".cmd", ".bat", ".ps1"]
            .iter()
            .any(|suffix| name.ends_with(suffix))
        && if tool {
            !s.contains("://") && python_source(s)
        } else {
            !s.is_empty()
                && s.as_bytes()[0].is_ascii_alphanumeric()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
        }
}

struct UvArgs<'a> {
    directory: Option<(std::ops::Range<usize>, &'a str)>,
}

fn option(flag: &str) -> (&str, Option<&str>) {
    flag.split_once('=')
        .map_or((flag, None), |(k, v)| (k, Some(v)))
}

fn value<'a>(inline: Option<&'a str>, args: &'a [String], i: &mut usize) -> Option<&'a str> {
    match inline {
        Some(value) if !value.is_empty() => Some(value),
        Some(_) => None,
        None => {
            let value: &str = args.get(*i)?;
            if value.starts_with('-') || value.is_empty() {
                return None;
            }
            *i += 1;
            Some(value)
        }
    }
}

fn npm_args(args: &[String]) -> bool {
    let mut index = 0;
    let mut explicit_package = false;
    while let Some(arg) = args.get(index) {
        if arg == "--" {
            index += 1;
            break;
        }
        if !arg.starts_with('-') {
            break;
        }
        let (flag, inline) = option(arg);
        index += 1;
        match flag {
            // These select a different shell or deliberately run arbitrary
            // command strings instead of an inspectable argv tuple.
            "-c" | "--call" | "--script-shell" | "--shell" => return false,
            "-p" | "--package" => {
                if !value(inline, args, &mut index).is_some_and(npm_package) {
                    return false;
                }
                explicit_package = true;
            }
            "-y"
            | "--yes"
            | "--no"
            | "--quiet"
            | "-q"
            | "--silent"
            | "--offline"
            | "--prefer-offline"
            | "--prefer-online"
            | "--ignore-scripts"
            | "--foreground-scripts"
            | "--color" => {}
            "--loglevel" | "--registry" => {
                let Some(value) = value(inline, args, &mut index) else {
                    return false;
                };
                if flag == "--registry" && !plain_url(value) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    let Some(entry) = args.get(index) else {
        return false;
    };
    // Package binaries are names, never a system shell or inline interpreter.
    // A bare package spec is also the default bin selector in npx.
    let name = entry.split('@').find(|s| !s.is_empty()).unwrap_or_default();
    let name = name.rsplit('/').next().unwrap_or_default();
    if !uv_entry(name, false) {
        return false;
    }
    if explicit_package {
        uv_entry(entry, false)
    } else {
        npm_package(entry)
    }
}

fn plain_url(value: &str) -> bool {
    url::Url::parse(value).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
    })
}

fn managed_python_script(entry: &str) -> bool {
    root_argument(entry).is_some_and(|(prefix, path)| prefix.is_empty() && path.ends_with(".py"))
}

fn python_request(value: &str) -> bool {
    // Versions/identifiers are resolved by uv. An absolute executable may
    // be supplied explicitly; the spawn boundary checks its canonical scope.
    Path::new(value).is_absolute()
        || !value.is_empty()
            && value.len() < 128
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_@+".contains(&b))
}

fn uv_args<'a>(command: &str, args: &'a [String]) -> Option<UvArgs<'a>> {
    let mut i = 0;
    let mut directory = None;
    let mut take_directory = |i: &mut usize| -> Option<()> {
        let start = *i;
        let flag = args.get(start)?;
        let value = if let Some(value) = flag.strip_prefix("--directory=") {
            *i += 1;
            value
        } else if flag == "--directory" {
            *i += 2;
            args.get(start + 1)?
        } else {
            return None;
        };
        if directory.is_some()
            || !(value == "."
                || crate::external_plugin_package::valid_managed_path(
                    value.strip_prefix("./").unwrap_or(value),
                )
                || root_argument(value).is_some_and(|(prefix, _)| prefix.is_empty()))
        {
            return None;
        }
        directory = Some((start..*i, value));
        Some(())
    };
    let is_directory = |i| {
        args.get(i)
            .is_some_and(|s: &String| s == "--directory" || s.starts_with("--directory="))
    };
    let mut project_run = false;
    if command == "uv" {
        loop {
            if is_directory(i) {
                take_directory(&mut i)?;
                continue;
            }
            let (flag, inline) = option(args.get(i)?);
            match flag {
                "--color" => {
                    i += 1;
                    value(inline, args, &mut i)?;
                }
                "--quiet" | "-q" | "--verbose" | "-v" | "-vv" | "--offline" | "--no-cache"
                | "--no-progress" | "--no-config" | "--refresh"
                    if inline.is_none() =>
                {
                    i += 1
                }
                _ => break,
            }
        }
        match args.get(i)?.as_str() {
            "run" => {
                project_run = true;
                i += 1;
            }
            "tool" if args.get(i + 1)?.as_str() == "run" => i += 2,
            _ => return None,
        }
    }
    let mut from = false;
    let mut script = false;
    loop {
        let flag = args.get(i)?;
        if flag == "--" || !flag.starts_with('-') {
            break;
        }
        if command == "uv" && is_directory(i) {
            take_directory(&mut i)?;
            continue;
        }
        let (name, inline) = option(flag);
        i += 1;
        match name {
            "--with" | "-w" => {
                if !value(inline, args, &mut i).is_some_and(python_source) {
                    return None;
                }
            }
            "--from" if !project_run && !from => {
                if !value(inline, args, &mut i).is_some_and(python_source) {
                    return None;
                }
                from = true;
            }
            "--python" | "-p" => {
                if !value(inline, args, &mut i).is_some_and(python_request) {
                    return None;
                }
            }
            "--index" | "--default-index" | "--index-url" | "--extra-index-url" => {
                if !value(inline, args, &mut i).is_some_and(plain_url) {
                    return None;
                }
            }
            "--color" | "--index-strategy" | "--resolution" | "--prerelease"
            | "--refresh-package" | "--upgrade-package" | "--link-mode" | "--group"
            | "--no-group" | "--only-group" | "--extra" | "--package" => {
                value(inline, args, &mut i)?;
            }
            "--script" | "-s" if project_run && inline.is_none() => script = true,
            "--quiet"
            | "-q"
            | "--verbose"
            | "-v"
            | "-vv"
            | "--refresh"
            | "--offline"
            | "--no-cache"
            | "--no-progress"
            | "--no-config"
            | "--no-build"
            | "--no-sync"
            | "--frozen"
            | "--locked"
            | "--no-project"
            | "--isolated"
            | "--no-dev"
            | "--dev"
            | "--all-groups"
            | "--no-default-groups"
            | "--all-extras"
            | "--no-editable"
            | "--no-install-project"
            | "--upgrade"
            | "-U"
            | "--managed-python"
            | "--no-managed-python"
            | "--no-python-downloads"
            | "--no-sources"
            | "--no-index"
            | "--no-env-file"
            | "--exact"
                if inline.is_none() => {}
            _ => return None,
        }
    }
    let entry_at = i + usize::from(args.get(i)?.as_str() == "--");
    let entry = args.get(entry_at)?;
    let valid_entry = if project_run {
        if script {
            managed_python_script(entry)
        } else if matches!(entry.as_str(), "python" | "python3") {
            args.get(entry_at + 1)
                .is_some_and(|arg| managed_python_script(arg))
        } else {
            managed_python_script(entry) || uv_entry(entry, false)
        }
    } else {
        uv_entry(entry, !from)
    };
    valid_entry.then_some(UvArgs { directory })
}

pub(crate) fn valid_runner_args(command: &str, args: &[String]) -> bool {
    match command {
        "npx" => npm_args(args),
        "uvx" | "uv" => uv_args(command, args).is_some(),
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

pub(crate) fn interpreter_name(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_str()?;
    let folded = name.to_ascii_lowercase();
    let name = folded.strip_suffix(".exe").unwrap_or(&folded);
    ["npx", "uvx", "uv", "node", "python", "python3"]
        .into_iter()
        .find(|runner| *runner == name)
        .or_else(|| name.starts_with("python3.").then_some("python3"))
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

#[cfg(any(windows, test))]
fn adjacent_npx_cli(node: Option<&Path>, path: &std::ffi::OsStr) -> Option<PathBuf> {
    fn layouts(dir: &Path) -> impl Iterator<Item = PathBuf> + use<> {
        std::iter::once(dir.to_path_buf())
            .chain(dir.parent().map(Path::to_path_buf))
            .flat_map(|base| {
                [
                    base.join("node_modules/npm/bin/npx-cli.js"),
                    base.join("lib/node_modules/npm/bin/npx-cli.js"),
                    base.join("npm/bin/npx-cli.js"),
                ]
            })
    }
    node.and_then(Path::parent)
        .into_iter()
        .flat_map(layouts)
        .chain(
            std::env::split_paths(path)
                .filter(|dir| {
                    dir.is_absolute()
                        && ["npx", "npx.cmd", "npx.exe"]
                            .iter()
                            .any(|name| dir.join(name).is_file())
                })
                .flat_map(|dir| {
                    let resolved_shim_parent = ["npx", "npx.cmd", "npx.exe"]
                        .iter()
                        .filter_map(|name| canonical_path(dir.join(name)).ok())
                        .filter_map(|shim| shim.parent().map(Path::to_path_buf))
                        .collect::<Vec<_>>();
                    layouts(&dir).chain(
                        resolved_shim_parent
                            .iter()
                            .flat_map(|base| layouts(base))
                            .collect::<Vec<_>>(),
                    )
                }),
        )
        .filter_map(|cli| canonical_path(cli).ok())
        .find(|cli| cli.is_file() && cli.file_name().and_then(|s| s.to_str()) == Some("npx-cli.js"))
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
    if interpreter_name(Path::new(&launch.command)).is_none()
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
            let node = resolve_from_path("node", path);
            #[cfg(windows)]
            let (program, cli) = match node
                .as_ref()
                .and_then(|node| adjacent_npx_cli(Some(node), path))
            {
                Some(cli) => (node.ok_or(McpError::RunnerUnavailable)?, Some(cli)),
                None => {
                    // The existing restricted launcher uses CREATE_NO_WINDOW.
                    // A .cmd is only a lookup hint; executing it would require cmd.exe.
                    let executable = if literal.is_absolute() {
                        program_at(std::iter::once(literal.to_owned()))
                    } else {
                        resolve_from_path("npx", path)
                    }
                    .filter(|p| {
                        p.file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| name.eq_ignore_ascii_case("npx.exe"))
                    })
                    .ok_or(McpError::RunnerUnavailable)?;
                    (executable, None)
                }
            };
            #[cfg(not(windows))]
            let (program, cli) = {
                let cli = if literal.is_absolute() {
                    canonical_path(literal).map_err(|_| McpError::RunnerUnavailable)?
                } else {
                    resolve_from_path("npx", path).ok_or(McpError::RunnerUnavailable)?
                };
                if !cli.is_file() || cli.file_name().and_then(|s| s.to_str()) != Some("npx-cli.js")
                {
                    return Err(McpError::RunnerUnavailable);
                }
                (node.ok_or(McpError::RunnerUnavailable)?, Some(cli))
            };
            if let Some(cli) = cli {
                actual.args.insert(
                    0,
                    cli.to_str().ok_or(McpError::RunnerUnavailable)?.to_owned(),
                );
            }
            runtime = Some(PackageRuntime::Npm);
            program
        } else {
            runtime = Some(if matches!(name, "uvx" | "uv") {
                let layout = uv_args(name, &launch.args).ok_or(McpError::LaunchDenied)?;
                if let Some((range, directory)) = layout.directory {
                    if actual.cwd.is_some() {
                        return Err(McpError::LaunchDenied);
                    }
                    if directory != "." {
                        actual.cwd = Some(expand(
                            root,
                            directory.strip_prefix("./").unwrap_or(directory),
                        )?);
                    }
                    actual.args.drain(range);
                }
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
    matches!(
        name.to_ascii_uppercase().as_str(),
        "PLUGIN_ROOT"
            | "PLUGIN_DATA"
            | "VIRTUAL_ENV"
            | "TMP"
            | "TEMP"
            | "NPM_CONFIG_CACHE"
            | "UV_CACHE_DIR"
            | "UV_TOOL_DIR"
            | "UV_PYTHON_INSTALL_DIR"
            | "NPM_CONFIG_SCRIPT_SHELL"
            | "NPM_CONFIG_NODE_OPTIONS"
            | "NPM_CONFIG_USERCONFIG"
            | "NPM_CONFIG_GLOBALCONFIG"
            | "UV_CONFIG_FILE"
            | "UV_ENV_FILE"
            | "GIT_SSH_COMMAND"
            | "BASH_ENV"
            | "COMSPEC"
            | "PATHEXT"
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
            env_literals: Default::default(),
            managed: None,
        }
    }

    #[test]
    fn runner_commands_are_bounded_and_inline_interpreters_stay_inert() {
        for (command, args) in [
            ("npx", vec!["-y", "@example/service@1.2.3"]),
            ("npx", vec!["-y", "-p", "@example/service@1.2.3", "service"]),
            (
                "npx",
                vec![
                    "--package=@example/service@1.2.3",
                    "--",
                    "service",
                    "--help",
                ],
            ),
            ("npx", vec!["--ignore-scripts=false", "some-package"]),
            ("uvx", vec!["sample-tool==1.2.3"]),
            (
                "uvx",
                vec!["--python", "3.12", "--refresh", "--quiet", "sample-tool"],
            ),
            ("uv", vec!["--quiet", "run", "--offline", "sample-service"]),
            (
                "uv",
                vec!["run", "python", "${CLEW_PLUGIN_ROOT}/src/serve.py"],
            ),
            (
                "uvx",
                vec!["--with", "helper>=1.0", "--from", "example-tool", "example"],
            ),
            (
                "uvx",
                vec![
                    "--from=git+https://github.com/example/tool",
                    "example",
                    "--help",
                ],
            ),
            (
                "uv",
                vec![
                    "--directory",
                    "project files",
                    "run",
                    "--with=helper",
                    "${CLEW_PLUGIN_ROOT}/serve.py",
                ],
            ),
            (
                "uv",
                vec![
                    "run",
                    "--directory",
                    "${CLEW_PLUGIN_ROOT}/scripts",
                    "${CLEW_PLUGIN_ROOT}/scripts/serve.py",
                ],
            ),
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
            ("npx", vec!["--package=example", "--call", "sh -c x"]),
            ("npx", vec!["--package=example", "sh", "-c", "x"]),
            ("npx", vec!["--package=example"]),
            ("uvx", vec!["--allow-insecure-host", "example.test", "pkg"]),
            ("uv", vec!["run", "sh", "-c", "arg"]),
            ("uv", vec!["run", "python3.13", "-c", "arg"]),
            ("uv", vec!["run", "awk", "arg"]),
            ("uvx", vec!["--with", "--no-build=false", "example"]),
            ("uvx", vec!["--from", "http://example.test/tool", "example"]),
            (
                "uvx",
                vec!["--from", "https://user:secret@example.test/tool", "example"],
            ),
            ("uvx", vec!["--from", "some-package", "cmd", "/c", "arg"]),
            (
                "uvx",
                vec!["--from", "some-package", "powershell", "-c", "arg"],
            ),
            ("uv", vec!["--directory", "../outside", "run", "example"]),
            ("uvx", vec!["--directory=example", "sample-tool"]),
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
    fn explicitly_named_absolute_runners_do_not_bypass_the_inline_guards() {
        let dir = tempfile::tempdir().unwrap();
        for (binary, args) in [("node.exe", ["-e", "arg"]), ("PYTHON3.EXE", ["-c", "arg"])] {
            let command = dir.path().join(binary);
            assert!(
                declaration(command.to_str().unwrap(), &args, None)
                    .validate_external_declaration()
                    .is_err()
            );
        }
    }

    #[test]
    fn npm_windows_shim_layout_looks_up_cli_without_running_script() {
        let temp = tempfile::tempdir().unwrap();
        let root = canonical_path(temp.path()).unwrap();
        let node = root.join("node/node.exe");
        let preferred = root.join("node/node_modules/npm/bin/npx-cli.js");
        let recovered = root.join("version-manager/lib/node_modules/npm/bin/npx-cli.js");
        let shim = root.join("version-manager/bin");
        std::fs::create_dir_all(&shim).unwrap();
        std::fs::write(shim.join("npx.cmd"), b"not invoked").unwrap();
        let path = std::env::join_paths([&shim]).unwrap();
        assert_eq!(adjacent_npx_cli(Some(&node), &path), None);
        std::fs::create_dir_all(recovered.parent().unwrap()).unwrap();
        std::fs::write(&recovered, b"fixture").unwrap();
        assert_eq!(adjacent_npx_cli(Some(&node), &path), Some(recovered));
        std::fs::create_dir_all(preferred.parent().unwrap()).unwrap();
        std::fs::write(&preferred, b"fixture").unwrap();
        assert_eq!(adjacent_npx_cli(Some(&node), &path), Some(preferred));
    }

    #[cfg(windows)]
    #[test]
    fn windows_falls_back_only_to_native_npx_with_literal_argv() {
        let root = tempfile::tempdir().unwrap();
        let root = canonical_path(root.path()).unwrap();
        let cmd = root.join("npx.cmd");
        std::fs::write(cmd, b"never used as the executable").unwrap();
        let path = std::env::join_paths([&root]).unwrap();
        let requested = declaration("npx", &["-y", "example", "a & b"], None);
        assert!(matches!(
            resolve_with_path(&requested, &root, &path),
            Err(McpError::RunnerUnavailable)
        ));
        let native = root.join("npx.exe");
        std::fs::write(&native, b"fixture (resolution only)").unwrap();
        let resolved = resolve_with_path(&requested, &root, &path).unwrap();
        assert_eq!(Path::new(&resolved.command), native);
        assert_eq!(resolved.args, ["-y", "example", "a & b"]);
    }

    #[cfg(unix)]
    #[test]
    fn uv_resolution_preserves_options_and_lowers_directory_into_reviewed_cwd() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let root = canonical_path(temp.path()).unwrap();
        for name in ["uv", "uvx"] {
            let bin = root.join(name);
            std::fs::write(&bin, b"fixture").unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let path = std::env::join_paths([&root]).unwrap();
        let script = root.join("serve.py");
        std::fs::write(&script, b"# fixture").unwrap();
        let resolved = resolve_with_path(
            &declaration(
                "uv",
                &[
                    "--directory",
                    "./project files",
                    "run",
                    "--with=helper",
                    "--",
                    "${CLEW_PLUGIN_ROOT}/serve.py",
                    "--config=plugin",
                ],
                None,
            ),
            &root,
            &path,
        )
        .unwrap();
        assert_eq!(resolved.cwd.as_deref(), Some("project files"));
        assert_eq!(
            resolved.args,
            [
                "run",
                "--with=helper",
                "--",
                script.to_str().unwrap(),
                "--config=plugin"
            ]
        );
        let resolved = resolve_with_path(
            &declaration(
                "uvx",
                &["--from", "example", "--with=helper", "entry", "--arg"],
                None,
            ),
            &root,
            &path,
        )
        .unwrap();
        assert_eq!(
            resolved.args,
            ["--from", "example", "--with=helper", "entry", "--arg"]
        );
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
