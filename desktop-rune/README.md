# Clew Desktop · Rune spike

This independent Cargo workspace pins [Rune](https://github.com/anomalyco/rune/tree/47f3650542e1af633b1dba6a31fd75ee0bf7401a), including Rune Kit Core, on the experimental branch. It does not join the parent Cargo workspace and does not change the existing Desktop or TUI artifacts.

## Portable build

On this branch the root Desktop shortcuts package Rune. Use rustup with the pinned toolchain and the native build tools. Build on each target OS.

- Windows (MSVC) — run `package-clew-desktop.cmd`, extract the entire `dist/clew-rune-windows-*.zip` and launch `Clew Rune/clew-desktop-rune.exe`.
- macOS (Xcode command line tools and Python 3) — run `package-clew-desktop.command`, extract `dist/clew-rune-macos-*.zip` and open `Clew Rune.app`. The app is signed locally and is not notarized.

Keep the bundled CLI and helpers together. Packaging leaves the installed CLI and Electron app alone. The portable app still uses your normal Clew configuration and history.

## Run

Install or stage the same Clew CLI used by desktop. Then build this directory with its pinned Rust toolchain. The Rune binary looks for the sidecar next to itself, in the standard installed Clew Desktop resources folder, under `~/.local/bin`, and on PATH. The shared CLI resolves ordinary Clew data in the standard home; the front end does not need duplicate providers, credentials, or history. A redirected `CLEW_RUNE_BACKEND` is for isolated development fixtures only.

```sh
cargo build --locked --bin clew
cd desktop-rune
cargo build --locked
cp ../target/debug/clew target/debug/clew     # clew.exe on Windows
./target/debug/clew-desktop-rune
```

Using this spike does not install or overwrite Electron, TUI, or the command in PATH. The right pane's Rust interface is exposed by `clew-workspace`; opening a file or viewing Git does not send its contents to a model. Electron still uses its existing implementation.

## Verification

`cargo test --workspace --locked` checks local workspace/Git behavior, production-bridge state reductions, and Rune's `App::headless_runtime` virtualized workbench. `scripts/capture.sh` records synthetic `--snap` and `--tree` fixture scenes. Launch the application with `--inspect-socket PATH` to drive the same window through Rune's native inspection surface. These scenes and a real Clew sidecar backed by a loopback fixture are different evidence from a configured paid provider or Windows desktop input.

Branch evidence: [M1/M2 handoff](../.handoff/rune-poc/README.md) and [view rewrite: same-fixture visual comparison](../.handoff/rune-poc/ui-rewrite/README.md).

Replay a real-transport native capture with the checked-in fixture launcher:

    node desktop-rune/scripts/serve-loopback-fixture.mjs /absolute/path/to/clew /tmp/clew-rune-fixture.json
    python3 desktop-rune/scripts/native-smoke.py desktop-rune/target/debug/clew-desktop-rune /tmp/clew-rune-fixture.json .handoff/rune-poc

Run the second command from another shell and terminate the fixture server when
finished. Do not check in the temporary JSON. The fixture starts Clew with
isolated history and a local model response, not a paid provider or user home.
