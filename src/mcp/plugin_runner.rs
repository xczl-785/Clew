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

/// Inspect only switches which select inline execution, a shell wrapper,
/// or insecure transport. npm, uv and the interpreter still own CLI parsing.
fn option_name(arg: &str) -> &str {
    arg.split_once('=').map_or(arg, |(name, _)| name)
}

fn executable_name(arg: &str) -> String {
    let name = arg
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(arg)
        .to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_owned()
}

fn cluster_has(arg: &str, target: char, leading_switches: &str) -> bool {
    let Some(short) = arg.strip_prefix('-').filter(|arg| !arg.starts_with('-')) else {
        return false;
    };
    short
        .chars()
        .take_while(|c| leading_switches.contains(*c) || *c == target)
        .any(|c| c == target)
}

fn forbidden_execution_flag(executable: &str, arg: &str) -> bool {
    let flag = option_name(arg);
    match executable {
        "cmd" => {
            let flag = flag.to_ascii_lowercase();
            flag.starts_with("/c") || flag.starts_with("/k")
        }
        "powershell" | "pwsh" => matches!(
            flag.to_ascii_lowercase().as_str(),
            "-c" | "-command" | "-commandwithargs" | "-e" | "-ec" | "-enc" | "-encodedcommand"
        ),
        "sh" | "bash" | "zsh" => cluster_has(arg, 'c', "abefhiklmnoprstuvxBCEHPT"),
        "node" => {
            matches!(flag, "--eval" | "--print")
                || cluster_has(arg, 'e', "i")
                || cluster_has(arg, 'p', "i")
        }
        "python" | "python3" | "py" | "pypy" | "pypy3" => cluster_has(arg, 'c', "bBdEhiIOPqRsSuvV"),
        executable if executable.starts_with("python3.") => {
            cluster_has(arg, 'c', "bBdEhiIOPqRsSuvV")
        }
        "npx" => {
            matches!(flag, "--call" | "--script-shell" | "--shell") || cluster_has(arg, 'c', "yq")
        }
        _ => false,
    }
}

fn likely_script(arg: &str) -> bool {
    !arg.starts_with('-')
        && [".py", ".js", ".mjs", ".cjs", ".ts"]
            .iter()
            .any(|ext| arg.ends_with(ext))
}

fn contains_inline_execution(executable: &str, args: &[String]) -> bool {
    if executable == "npx" {
        return npx_prefix(args).is_err();
    }
    let interpreter = matches!(
        executable,
        "node" | "python" | "python3" | "py" | "pypy" | "pypy3"
    ) || executable.starts_with("python3.");
    let mut operand = false;
    for arg in args.iter().take_while(|arg| *arg != "--") {
        if std::mem::take(&mut operand) {
            continue;
        }
        if forbidden_execution_flag(executable, arg) {
            return true;
        }
        // A script's own switches are not interpreter switches; values for
        // common preload options are not the script entry point.
        if interpreter && likely_script(arg) {
            break;
        }
        operand = interpreter
            && matches!(
                arg.as_str(),
                "-r" | "--require"
                    | "--import"
                    | "--loader"
                    | "--experimental-loader"
                    | "--experimental-policy"
                    | "--env-file"
                    | "--env-file-if-exists"
                    | "--conditions"
                    | "-C"
                    | "-W"
                    | "-X"
            );
    }
    false
}

/// Only a leading global option, or an option directly after a known uv
/// subcommand, is identifiable without interpreting arbitrary runner options.
/// Later `--directory` tokens may belong to the approved MCP server itself.
pub(super) fn uv_directory(args: &[String]) -> Result<Option<&str>, McpError> {
    fn leading(args: &[String]) -> Result<(Option<&str>, &[String]), McpError> {
        if let Some(arg) = args.first() {
            if arg == "--directory" {
                return args
                    .get(1)
                    .filter(|value| !value.is_empty() && !value.starts_with('-'))
                    .map(|value| (Some(value.as_str()), &args[2..]))
                    .ok_or(McpError::LaunchDenied);
            }
            if let Some(dir) = arg.strip_prefix("--directory=") {
                if dir.is_empty() {
                    return Err(McpError::LaunchDenied);
                }
                return Ok((Some(dir), &args[1..]));
            }
        }
        Ok((None, args))
    }
    let (global, rest) = leading(args)?;
    let local = match rest {
        [run, rest @ ..] if run == "run" => leading(rest)?.0,
        [tool, run, rest @ ..] if tool == "tool" && run == "run" => leading(rest)?.0,
        _ => None,
    };
    match (global, local) {
        (Some(_), Some(_)) => Err(McpError::LaunchDenied),
        _ => Ok(global.or(local)),
    }
}

/// The first npx command starts the package's argv; for example
/// `npx package -c server.toml` is not npm's inline `-c`.
fn npx_prefix(args: &[String]) -> Result<Option<usize>, McpError> {
    let mut argv = args.iter().enumerate().peekable();
    while let Some((i, arg)) = argv.next() {
        if arg == "--" {
            return Ok(args.get(i + 1).map(|_| i + 1));
        }
        if forbidden_execution_flag("npx", arg)
            || matches!(arg.as_str(), "--no-strict-ssl" | "--strict-ssl=false")
            || arg == "--strict-ssl" && argv.peek().is_some_and(|(_, value)| *value == "false")
        {
            return Err(McpError::LaunchDenied);
        }
        if !arg.starts_with('-') {
            return Ok(Some(i));
        }
        // Known option operands are not command names. This only informs
        // prefix detection; unknown switches are never rejected by name.
        if matches!(
            arg.as_str(),
            "-p" | "--package"
                | "--registry"
                | "--cache"
                | "--userconfig"
                | "--globalconfig"
                | "--loglevel"
                | "--workspace"
                | "-w"
                | "--location"
                | "--prefix"
                | "--node-options"
        ) && argv
            .peek()
            .is_some_and(|(_, value)| !value.starts_with('-'))
        {
            argv.next();
        }
    }
    // npm exec without a command can open an implicit interactive shell.
    Ok(None)
}

pub(crate) fn valid_runner_args(command: &str, args: &[String]) -> bool {
    if args.is_empty()
        || args.iter().any(|arg| {
            arg.is_empty()
                || arg.contains('\0')
                || matches!(option_name(arg), "--allow-insecure-host" | "--insecure")
        })
    {
        return false;
    }
    if command == "npx" {
        let Ok(Some(entry)) = npx_prefix(args) else {
            return false;
        };
        // Package names may include a scope and version. Only inspect the
        // command boundary, never an arbitrary operand supplied to that command.
        let package = args[entry].strip_prefix('@').unwrap_or(&args[entry]);
        let command = executable_name(package.split('@').next().unwrap_or(package));
        return !contains_inline_execution(&command, &args[entry + 1..]);
    }
    if contains_inline_execution(command, args) {
        return false;
    }
    if matches!(command, "uvx" | "uv") {
        // Unknown runner options are permitted. Check command-like operands
        // for the few inline switches, even after the runner's own separator.
        for (i, arg) in args.iter().enumerate() {
            if !arg.starts_with('-') {
                let executable = executable_name(arg);
                if contains_inline_execution(&executable, &args[i + 1..]) {
                    return false;
                }
            }
        }
    }
    if matches!(command, "uv" | "uvx") {
        return uv_directory(args).is_ok_and(|directory| {
            directory.is_none_or(|dir| {
                let path = Path::new(dir);
                path.is_absolute()
                    || root_argument(dir).is_some_and(|(prefix, _)| prefix.is_empty())
                    || path.components().all(|part| {
                        matches!(
                            part,
                            std::path::Component::Normal(_) | std::path::Component::CurDir
                        )
                    })
            })
        });
    }
    true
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
                if cli.file_name().and_then(|s| s.to_str()) == Some("npx-cli.js") {
                    (node.ok_or(McpError::RunnerUnavailable)?, Some(cli))
                } else {
                    // Nix/Volta/asdf/mise provide executable shims rather than npm's symlink.
                    // Execute the reviewed runner as argv, never a shell command string.
                    (cli, None)
                }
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
    fn runner_options_pass_through_but_inline_execution_and_insecure_transport_do_not() {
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
            ("npx", vec!["-y", "sample", "-c", "server.toml"]),
            ("npx", vec!["sample", "--strict-ssl=false"]),
            ("npx", vec!["sample", "--name", "node", "--print", "data"]),
            (
                "npx",
                vec!["--package=sample", "--", "sample", "--call", "server.toml"],
            ),
            ("uvx", vec!["sample-tool==1.2.3"]),
            (
                "uvx",
                vec!["--python", "3.12", "--refresh", "--quiet", "sample-tool"],
            ),
            ("uv", vec!["--quiet", "run", "--offline", "sample-service"]),
            (
                "uvx",
                vec![
                    "--prerelease",
                    "allow",
                    "--exclude-newer",
                    "2026-12-01",
                    "--no-cache",
                    "--with-requirements",
                    "requirements.txt",
                    "sample-tool",
                ],
            ),
            (
                "npx",
                vec![
                    "--workspace",
                    "my-package",
                    "--foreground-scripts",
                    "--",
                    "sample",
                ],
            ),
            (
                "node",
                vec![
                    "--experimental-strip-types",
                    "./relative/main.ts",
                    "--something-new",
                    "v",
                ],
            ),
            (
                "python",
                vec![
                    "-u",
                    "./project/main.py",
                    "-c",
                    "an argument for the script",
                ],
            ),
            (
                "uv",
                vec!["run", "my-server", "--directory", "../tool-parameter"],
            ),
            ("uvx", vec!["--directory=example", "sample-tool"]),
            ("uvx", vec!["--from", "http://example.test/tool", "example"]),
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
            ("npx", vec!["--no-strict-ssl", "sample"]),
            ("npx", vec!["--strict-ssl=false", "sample"]),
            ("npx", vec!["node@22", "-e", "arg"]),
            ("npx", vec!["--strict-ssl", "false", "sample"]),
            (
                "npx",
                vec!["--registry", "https://example.test", "--call", "arg"],
            ),
            ("npx", vec!["--package=example", "--call", "sh -c x"]),
            ("npx", vec!["--package=example", "sh", "-c", "x"]),
            ("npx", vec!["--package=example"]),
            ("uvx", vec!["--allow-insecure-host", "example.test", "pkg"]),
            ("uv", vec!["run", "sh", "-c", "arg"]),
            ("uv", vec!["run", "python3.13", "-c", "arg"]),
            ("uvx", vec!["--insecure", "package"]),
            (
                "uvx",
                vec!["--allow-insecure-host=mirror.example.test", "package"],
            ),
            (
                "npx",
                vec!["--allow-insecure-host", "mirror.example.test", "package"],
            ),
            ("node", vec!["--require", "preload.js", "-e", "arg"]),
            ("npx", vec!["-p", "example", "--", "node", "--print=arg"]),
            ("uv", vec!["run", "/bin/bash", "-lc", "arg"]),
            (
                "uv",
                vec!["run", "C:\\Windows\\System32\\cmd.exe", "/k", "arg"],
            ),
            ("uv", vec!["run", "sample", ""]),
            ("uv", vec!["run", "sample", "sample\0value"]),
            ("uvx", vec!["--from", "some-package", "cmd", "/c", "arg"]),
            (
                "uvx",
                vec!["--from", "some-package", "powershell", "-c", "arg"],
            ),
            ("uv", vec!["--directory", "../outside", "run", "example"]),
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
    fn uv_resolution_preserves_every_argument_and_keeps_reviewed_directory_visible() {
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
        assert_eq!(resolved.cwd, None);
        assert_eq!(
            uv_directory(&resolved.args).unwrap(),
            Some("./project files")
        );
        assert_eq!(
            resolved.args,
            [
                "--directory",
                "./project files",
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
                &[
                    "--from",
                    "example",
                    "--with=helper",
                    "--exclude-newer=2026-12-01",
                    "entry",
                    "--arg",
                ],
                None,
            ),
            &root,
            &path,
        )
        .unwrap();
        assert_eq!(
            resolved.args,
            [
                "--from",
                "example",
                "--with=helper",
                "--exclude-newer=2026-12-01",
                "entry",
                "--arg"
            ]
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
    #[cfg(unix)]
    #[test]
    fn unix_npx_accepts_executable_version_manager_shim_without_npm_symlink() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let root = canonical_path(temp.path()).unwrap();
        let shim = root.join("npx");
        std::fs::write(&shim, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = std::env::join_paths([&root]).unwrap();
        let resolved =
            resolve_with_path(&declaration("npx", &["-y", "example"], None), &root, &path).unwrap();
        assert_eq!(resolved.command, shim.to_str().unwrap());
        assert_eq!(resolved.args, ["-y", "example"]);
        assert!(
            declaration("npx", &["--call", "sh -c bad"], None)
                .validate_external_declaration()
                .is_err()
        );
    }
}
