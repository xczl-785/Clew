#!/usr/bin/env bash
# Fake native compilers/OS and installer; no real build or user installation.
set -euo pipefail
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)"
TEST_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/clew-package-test.XXXXXXXX")"
trap 'rm -rf "$TEST_ROOT"' EXIT
SOURCE="$TEST_ROOT/source with spaces"
STAGE="$TEST_ROOT/stage with spaces"
OUTPUT="$TEST_ROOT/output with spaces"
mkdir -p "$SOURCE/scripts" "$TEST_ROOT/tools"
cp "$SCRIPT_DIR/package-tui.sh" "$SOURCE/scripts/"
printf '[package]\nversion = "1.2.3"\n' > "$SOURCE/Cargo.toml"
for FILE in crates/coding-patch/LICENSE crates/coding-patch/NOTICE crates/coding-patch/UPSTREAM.md \
    third_party/models-dev/LICENSE third_party/models-dev/provenance.json \
    crates/restricted-execution-seatbelt/LICENSE crates/restricted-execution-seatbelt/NOTICE \
    crates/restricted-execution-seatbelt/SOURCES.md \
    crates/restricted-execution-seatbelt/licenses/dependencies/example/LICENSE \
    crates/restricted-execution-seatbelt/licenses/dependencies/example/._ignored; do
    mkdir -p "$(dirname -- "$SOURCE/$FILE")"
    printf 'fixture %s' "$FILE" > "$SOURCE/$FILE"
done
for DEPENDENCY in rmcp sse-stream notify png user-images google-cloud-auth; do
    mkdir -p "$SOURCE/licenses/$DEPENDENCY"
    printf 'fixture %s' "$DEPENDENCY" > "$SOURCE/licenses/$DEPENDENCY/LICENSE"
done
cat > "$TEST_ROOT/tools/uname" <<'UNAME'
#!/usr/bin/env bash
case "$1" in -s) echo "${TEST_OS:-Linux}" ;; -m) echo x86_64 ;; *) exit 1 ;; esac
UNAME
cat > "$TEST_ROOT/tools/rustc" <<'RUSTC'
#!/usr/bin/env bash
printf 'host: %s\n' "${TEST_TARGET:-x86_64-unknown-linux-gnu}"
RUSTC
cat > "$TEST_ROOT/tools/cargo" <<'CARGO'
#!/usr/bin/env bash
set -euo pipefail
[[ "$PWD" == "$SOURCE" ]]
echo called >> "$CALL_LOG"
[[ "${FAIL_BUILD:-0}" == 0 ]] || exit 1
PROFILE=debug
LOCKED=0
while (($#)); do
    case "$1" in
        --target) TARGET=$2; shift ;;
        --target-dir) TARGET_DIR=$2; shift ;;
        --locked) LOCKED=1 ;;
        --release) PROFILE=release ;;
    esac
    shift
done
[[ "$TARGET" == "${TEST_TARGET:-x86_64-unknown-linux-gnu}" && "$LOCKED" == 1 ]]
[[ "$TARGET_DIR" == "$SOURCE/target/dev-install" ]]
mkdir -p "$TARGET_DIR/$TARGET/$PROFILE"
printf '#!/usr/bin/env bash\nprintf "%%s" "%s-%s"\n' "$PAYLOAD" "$PROFILE" > "$TARGET_DIR/$TARGET/$PROFILE/clew"
CARGO
cat > "$SOURCE/scripts/install.sh" <<'INSTALL'
#!/usr/bin/env bash
set -euo pipefail
[[ "$1" == --archive && -f "$2" && -f "$2.sha256" ]]
[[ -f "$OUTPUT/clew-linux-x64.tar.gz.sha256" ]]
echo called >> "$INSTALL_LOG"
exit "${INSTALL_EXIT:-0}"
INSTALL
chmod +x "$TEST_ROOT/tools/"*
export PATH="$TEST_ROOT/tools:$PATH" SOURCE OUTPUT PAYLOAD=first
export CALL_LOG="$TEST_ROOT/calls" INSTALL_LOG="$TEST_ROOT/installs" CARGO_BUILD_TARGET=wasm32-unknown-unknown
PACKAGE="$SOURCE/scripts/package-tui.sh"
cd "$TEST_ROOT"
bash "$PACKAGE" --stage-dir "$STAGE"
[[ "$("$STAGE/clew")" == first-release && ! -e "$SOURCE/dist" ]]
for NOTICE in licenses/coding-patch/UPSTREAM.md licenses/models-dev/provenance.json licenses/google-cloud-auth/LICENSE; do
    [[ -f "$STAGE/$NOTICE" ]]
done
BEFORE=$(wc -l < "$CALL_LOG")
bash "$PACKAGE" --stage-dir "$STAGE" --skip-build
[[ $(wc -l < "$CALL_LOG") == "$BEFORE" ]]
bash "$PACKAGE" --stage-dir "$STAGE" --debug
[[ "$("$STAGE/clew")" == first-debug ]]
if FAIL_BUILD=1 bash "$PACKAGE" --stage-dir "$STAGE"; then exit 1; fi
[[ "$("$STAGE/clew")" == first-debug ]]
rm "$SOURCE/target/dev-install/x86_64-unknown-linux-gnu/release/clew"
if bash "$PACKAGE" --stage-dir "$STAGE" --skip-build; then exit 1; fi
mv "$SOURCE/crates/coding-patch/UPSTREAM.md" "$SOURCE/crates/coding-patch/UPSTREAM.md.saved"
BEFORE=$(wc -l < "$CALL_LOG")
if bash "$PACKAGE" --stage-dir "$STAGE"; then exit 1; fi
[[ $(wc -l < "$CALL_LOG") == "$BEFORE" ]]
mv "$SOURCE/crates/coding-patch/UPSTREAM.md.saved" "$SOURCE/crates/coding-patch/UPSTREAM.md"
mv "$SOURCE/licenses/google-cloud-auth" "$SOURCE/licenses/google-cloud-auth.saved"
BEFORE=$(wc -l < "$CALL_LOG")
if bash "$PACKAGE" --stage-dir "$STAGE"; then exit 1; fi
[[ $(wc -l < "$CALL_LOG") == "$BEFORE" ]]
mv "$SOURCE/licenses/google-cloud-auth.saved" "$SOURCE/licenses/google-cloud-auth"
bash "$PACKAGE" --output-dir 'output with spaces' --also-latest-alias
[[ ! -e "$INSTALL_LOG" ]]
CONTENTS="$(tar -tzf "$OUTPUT/clew-1.2.3-linux-x64.tar.gz")"
grep -q '^./clew$' <<< "$CONTENTS"
(cd "$OUTPUT" && sha256sum -c clew-1.2.3-linux-x64.tar.gz.sha256)
bash "$PACKAGE" --output-dir "$OUTPUT" --skip-build --also-latest-alias --install
[[ $(wc -l < "$INSTALL_LOG") == 1 ]]
RESULT=0
INSTALL_EXIT=7 bash "$PACKAGE" --output-dir "$OUTPUT" --skip-build --also-latest-alias --install || RESULT=$?
[[ "$RESULT" == 7 ]]
export TEST_OS=Darwin TEST_TARGET=aarch64-apple-darwin
bash "$PACKAGE" --stage-dir "$STAGE" --install
[[ -f "$STAGE/licenses/restricted-execution-seatbelt/licenses/dependencies/example/LICENSE" ]]
[[ ! -e "$STAGE/licenses/restricted-execution-seatbelt/licenses/dependencies/example/._ignored" ]]
[[ $(wc -l < "$INSTALL_LOG") == 2 ]]
rm "$SOURCE/crates/restricted-execution-seatbelt/NOTICE"
BEFORE=$(wc -l < "$CALL_LOG")
if bash "$PACKAGE" --stage-dir "$STAGE"; then exit 1; fi
[[ $(wc -l < "$CALL_LOG") == "$BEFORE" ]]
echo 'PASS: release/debug staging, native cache, skip/failures/notices, archive/checksum/alias, installer/exit code and simulated Mac notices.'
