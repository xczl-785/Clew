#!/usr/bin/env bash
# Development build + install. Use --skip-build to install the last artifact.
set -euo pipefail

source "$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)/installer-language.sh"
release=false
skip_build=false
install_root=${CARGO_HOME:-"$HOME/.cargo"}
explicit_language=
has_language=false
parse_error=
parse_value=
show_help=false
# Parse before reporting errors so --lang applies to all bootstrap diagnostics.
while (($#)); do
    case "$1" in
        --release) release=true ;;
        --skip-build) skip_build=true ;;
        --lang|--install-root)
            option=$1
            if (($# < 2)) || [[ -z "$2" || $2 == --* ]]; then parse_error=missing-value; parse_value=$option; break; fi
            if [[ $option == --lang ]]; then explicit_language=$2; has_language=true; else install_root=$2; fi
            shift ;;
        -h|--help) show_help=true ;;
        *) parse_error=unknown-argument; parse_value=$1 ;;
    esac
    shift
done
installer_initialize_language "$explicit_language" "$has_language"
if [[ -n $parse_error ]]; then
    installer_text "$parse_error" "option=$parse_value" "argument=$parse_value" >&2; printf '\n' >&2; exit 2
fi
if $show_help; then
    installer_text help-unix; printf '\n'
    printf '%s\n' 'bash scripts/dev-install.sh [--release] [--skip-build] [--install-root DIR] [--lang LANG] [--help]'
    exit 0
fi

# Resolve a relative installation directory before changing into the source tree.
case "$install_root" in /*) ;; *) install_root="$PWD/$install_root" ;; esac
source_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
cd -- "$source_root"
if ! rust_version=$(rustc -vV); then installer_text rustc >&2; printf '\n' >&2; exit 1; fi
native_target=$(printf '%s\n' "$rust_version" | sed -n 's/^host: //p')
if [[ -z "$native_target" ]]; then installer_text target >&2; printf '\n' >&2; exit 1; fi
profile=debug
$release && profile=release
patch_root="$source_root/crates/coding-patch"
patch_notices=(LICENSE NOTICE UPSTREAM.md)
for notice in "${patch_notices[@]}"; do
    if [[ ! -f "$patch_root/$notice" ]]; then
        installer_text artifact "profile=$profile" "path=$patch_root/$notice" "skip=--skip-build" >&2; printf '\n' >&2
        exit 1
    fi
done
target_dir="$source_root/target/dev-install"
artifact="$target_dir/$native_target/$profile/codebase-agent"
if ! $skip_build; then
    cargo_args=(build --locked --bin codebase-agent --target "$native_target" --target-dir "$target_dir")
    $release && cargo_args+=(--release)
    if ! cargo "${cargo_args[@]}"; then
        installer_text build >&2; printf '\n' >&2
        exit 1
    fi
fi
if [[ ! -f "$artifact" ]]; then
    installer_text artifact "profile=$profile" "path=$artifact" "skip=--skip-build" >&2; printf '\n' >&2
    exit 1
fi
mkdir -p -- "$install_root/bin"
bin_dir=$(cd -- "$install_root/bin" && pwd -P)
destination="$bin_dir/codebase-agent"
if [[ -d "$destination" ]]; then installer_text destination-directory "path=$destination" >&2; printf '\n' >&2; exit 1; fi
# Ship bundled patch attribution before replacing the application binary.
patch_notice_destination="$bin_dir/licenses/coding-patch"
mkdir -p -- "$patch_notice_destination"
for notice in "${patch_notices[@]}"; do
    cp -- "$patch_root/$notice" "$patch_notice_destination/$notice"
done
staged=$(mktemp "$bin_dir/.codebase-agent.XXXXXXXX")
trap 'rm -f -- "$staged"' EXIT
if ! cp -- "$artifact" "$staged" || ! chmod 755 "$staged" || ! mv -f -- "$staged" "$destination"; then
    installer_text replace-unix >&2; printf '\n' >&2
    exit 1
fi
installer_text installed "profile=$profile" "path=$destination"; printf '\n'
case ":$PATH:" in
    *":$bin_dir:"*) ;;
    *) installer_text path-instruction; printf '\n  export PATH=%q:"$PATH"\n' "$bin_dir" ;;
esac
resolved=$(command -v codebase-agent || true)
if [[ -n "$resolved" && "$resolved" != "$destination" ]]; then
    installer_text path-conflict "command=$resolved" "path=$destination" >&2; printf '\n' >&2
fi
