#!/usr/bin/env bash
# Isolated script checks with fake compiler commands; not a native build test.
set -euo pipefail
installer=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)/dev-install.sh
temp_parent=$(cd -- "${TMPDIR:-/tmp}" && pwd -P)
test_root=$(mktemp -d "$temp_parent/cba-install.XXXXXXXX")
test_root=$(cd -- "$test_root" && pwd -P)
case "$test_root" in "$temp_parent"/cba-install.*) ;; *) echo 'Unsafe temporary cleanup path' >&2; exit 1 ;; esac
trap 'rm -rf -- "$test_root"' EXIT
source_root="$test_root/source with spaces"
install_root="$test_root/installation with spaces"
mkdir -p "$source_root/scripts" "$test_root/tools"
mkdir -p "$source_root/crates/coding-patch"
for notice in LICENSE NOTICE UPSTREAM.md; do
    printf 'coding-patch %s' "$notice" > "$source_root/crates/coding-patch/$notice"
done
cp "$installer" "$source_root/scripts/"
cp "$(dirname -- "$installer")/installer-language.sh" "$source_root/scripts/"
cp -R "$(dirname -- "$installer")/generated" "$source_root/scripts/"
export CODEBASE_AGENT_LANG=en
cat > "$test_root/tools/rustc" <<'RUSTC'
#!/usr/bin/env bash
echo 'host: test-native-target'
RUSTC
cat > "$test_root/tools/cargo" <<'CARGO'
#!/usr/bin/env bash
set -euo pipefail
echo called >> "$CALL_LOG"
[[ ${FAIL_BUILD:-false} == false ]] || exit 1
[[ $1 == build ]] || exit 2
profile=debug
locked=false
while (($#)); do
    case "$1" in
        --target) native_target=$2; shift ;;
        --target-dir) target_dir=$2; shift ;;
        --locked) locked=true ;;
        --release) profile=release ;;
    esac
    shift
done
[[ "$native_target" == test-native-target && $locked == true ]] || exit 3
mkdir -p "$target_dir/$native_target/$profile"
printf '#!/usr/bin/env bash\nprintf "%%s" "%s"\n' "$PAYLOAD" > "$target_dir/$native_target/$profile/codebase-agent"
CARGO
chmod +x "$test_root/tools/"*
export PATH="$test_root/tools:$PATH" CALL_LOG="$test_root/calls" PAYLOAD=first
export CARGO_BUILD_TARGET=wasm32-unknown-unknown
installer="$source_root/scripts/dev-install.sh"
destination="$install_root/bin/codebase-agent"
cd "$test_root"
bash "$installer" --install-root "$install_root"
[[ $("$destination") == first && -x "$destination" ]]
for notice in LICENSE NOTICE UPSTREAM.md; do
    [[ $(cat "$install_root/bin/licenses/coding-patch/$notice") == "coding-patch $notice" ]]
done
export PAYLOAD=second
bash "$installer" --install-root "$install_root"
[[ $("$destination") == second ]]
mv "$source_root/crates/coding-patch/UPSTREAM.md" "$source_root/crates/coding-patch/UPSTREAM.md.saved"
calls_before=$(wc -l < "$CALL_LOG")
if bash "$installer" --install-root "$install_root"; then exit 1; fi
[[ $(wc -l < "$CALL_LOG") == "$calls_before" && $("$destination") == second ]]
mv "$source_root/crates/coding-patch/UPSTREAM.md.saved" "$source_root/crates/coding-patch/UPSTREAM.md"
calls_before=$(wc -l < "$CALL_LOG")
bash "$installer" --skip-build --install-root "$install_root"
[[ $(wc -l < "$CALL_LOG") == "$calls_before" ]]
if bash "$installer" --skip-build --release --install-root "$install_root"; then exit 1; fi
[[ $("$destination") == second ]]
if FAIL_BUILD=true bash "$installer" --install-root "$install_root"; then exit 1; fi
[[ $("$destination") == second ]]
export PAYLOAD=release
bash "$installer" --release --install-root "$install_root"
[[ $("$destination") == release ]]
mkdir -p "$test_root/conflict/bin/codebase-agent"
if bash "$installer" --skip-build --install-root "$test_root/conflict"; then exit 1; fi
[[ -z $(find "$install_root/bin" -name '.codebase-agent.*' -print) ]]
echo 'PASS: first/repeat/skip/release, failed build, missing artifact, directory conflict, native target and staging cleanup (simulated compiler).'
