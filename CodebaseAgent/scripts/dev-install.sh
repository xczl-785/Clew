#!/usr/bin/env bash
# Development build + install. Use --skip-build to install the last artifact.
set -euo pipefail

release=false
skip_build=false
install_root=${CARGO_HOME:-"$HOME/.cargo"}
while (($#)); do
    case "$1" in
        --release) release=true ;;
        --skip-build) skip_build=true ;;
        --install-root)
            if (($# < 2)) || [[ -z "$2" ]]; then echo '--install-root requires a directory' >&2; exit 2; fi
            install_root=$2; shift ;;
        -h|--help)
            echo 'Usage: bash scripts/dev-install.sh [--release] [--skip-build] [--install-root DIR]'
            exit 0 ;;
        *) echo "Unknown argument: $1" >&2; exit 2 ;;
    esac
    shift
done

# Resolve a relative installation directory before changing into the source tree.
case "$install_root" in /*) ;; *) install_root="$PWD/$install_root" ;; esac
source_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
cd -- "$source_root"
native_target=$(rustc -vV | sed -n 's/^host: //p')
if [[ -z "$native_target" ]]; then echo 'Cannot determine the native Rust target.' >&2; exit 1; fi
profile=debug
$release && profile=release
target_dir="$source_root/target/dev-install"
artifact="$target_dir/$native_target/$profile/codebase-agent"
if ! $skip_build; then
    cargo_args=(build --locked --bin codebase-agent --target "$native_target" --target-dir "$target_dir")
    $release && cargo_args+=(--release)
    if ! cargo "${cargo_args[@]}"; then
        echo 'Build failed; the installed executable was not changed.' >&2
        exit 1
    fi
fi
if [[ ! -f "$artifact" ]]; then
    echo "No $profile artifact at $artifact. Run without --skip-build first." >&2
    exit 1
fi
mkdir -p -- "$install_root/bin"
bin_dir=$(cd -- "$install_root/bin" && pwd -P)
destination="$bin_dir/codebase-agent"
if [[ -d "$destination" ]]; then echo "Install destination is a directory: $destination" >&2; exit 1; fi
staged=$(mktemp "$bin_dir/.codebase-agent.XXXXXXXX")
trap 'rm -f -- "$staged"' EXIT
if ! cp -- "$artifact" "$staged" || ! chmod 755 "$staged" || ! mv -f -- "$staged" "$destination"; then
    echo 'Install failed; the previous executable was not removed. Retry with --skip-build and the same --release/--install-root options.' >&2
    exit 1
fi
printf 'Installed (%s): %s\n' "$profile" "$destination"
case ":$PATH:" in
    *":$bin_dir:"*) ;;
    *) printf 'Add to your shell configuration, then open a new terminal:\n  export PATH=%q:"$PATH"\n' "$bin_dir" ;;
esac
resolved=$(command -v codebase-agent || true)
if [[ -n "$resolved" && "$resolved" != "$destination" ]]; then
    printf 'Warning: another command takes precedence: %s (installed: %s). Adjust PATH.\n' "$resolved" "$destination" >&2
fi
