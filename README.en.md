<div align="center">

<img src="desktop/assets/icon.png" alt="Clew" width="80" height="80" />

# Clew

**A local-first, model-neutral coding agent with OS-level command sandboxing**

Rust core control plane · Independent TUI & Desktop clients · All local state under `~/.clew`

[![Release](https://img.shields.io/github/v/release/xczl-785/Clew?display_name=tag&style=flat-square)](https://github.com/xczl-785/Clew/releases)
[![Core](https://img.shields.io/badge/Core-Rust%201.85%2B-000000?style=flat-square&logo=rust)](Cargo.toml)
[![Desktop](https://img.shields.io/badge/Desktop-Electron%20%2B%20React-2F3241?style=flat-square&logo=electron)](desktop/README.md)
[![Platform](https://img.shields.io/badge/Release-Windows%20%7C%20macOS-4B5563?style=flat-square)](#install--update)
[![License](https://img.shields.io/badge/License-Apache--2.0-2563EB?style=flat-square)](LICENSE)

[中文](README.md) · **English**

[Install & Update](#install--update) · [Core Capabilities](#core-capabilities) · [Quick Start](#quick-start) · [Platforms & Boundaries](#platforms--boundaries) · [Build from Source](#build-from-source)

</div>

---

[![Clew Desktop](docs/assets/clew-desktop.png)](docs/assets/clew-desktop.png)

[![Clew TUI](docs/assets/clew-tui.png)](docs/assets/clew-tui.png)

*Captured on macOS with a sample repository and a simulated local model. Select an image to view it at full size.*

> **Status**: `0.1.x` early personal-use release. Core workflows are usable day to day; platform polish and release code signing are still in progress.

---

## Core Capabilities

- **Local-first & model-neutral**  
  No vendor lock-in and no cloud backend. Connect OpenAI, Anthropic, Gemini / Vertex, ChatGPT accounts, or custom compatible endpoints. Credentials use the OS credential store rather than plaintext config JSON, and all settings and conversation history stay on your machine under `~/.clew`.
- **OS-level command sandboxing & three-tier approvals**  
  Repository search and read tools stay read-only; edits go through a multi-file patch engine with per-turn diffs. Shell commands run inside an OS sandbox by default (bundled MXC helper on Windows restricting writes to the workspace with network disabled; macOS Seatbelt), paired with **Ask / Auto / Full Access** permission levels and auditable execution receipts.
- **Independent TUI & Desktop clients, shared sessions**  
  Install the lightweight TUI standalone, or install **Clew Desktop** for a graphical workspace (read-only file tree, Git worktree diff review, embedded terminal, and an isolated browser preview that the agent can inspect and drive). Both clients share local session storage with single-writer locking, so you can switch between them safely.
- **Built for long-running tasks**  
  Durable JSONL conversation history with crash recovery, automatic and manual context compaction, mid-turn steering and queuing, conversation forking (`/fork`), layered `AGENTS.md` instructions, `$skill` packages, MCP client support, and bounded subagent delegation.

---

## Install & Update

The TUI and Desktop clients are distributed separately. Install either or both.

### Clew TUI

No Rust toolchain required. **Re-run the same command to update in place**:

**Windows (PowerShell x64)**

```powershell
irm https://raw.githubusercontent.com/xczl-785/Clew/master/scripts/install.ps1 | iex
```

**macOS (Apple Silicon / Intel)**

```bash
curl -fsSL https://raw.githubusercontent.com/xczl-785/Clew/master/scripts/install.sh | bash
```

- Default install paths: `%LOCALAPPDATA%\Clew\bin` on Windows (added to your User `PATH` automatically) and `~/.clew/bin` on macOS (follow the printed instruction to add it to your shell `PATH`).
- On Windows, close any running `clew` sessions before updating so the executable can be replaced cleanly.
- For offline installation or manual verification, download the platform archive and `.sha256` from [GitHub Releases](https://github.com/xczl-785/Clew/releases) and run `install.ps1 -Archive <zip>` or `install.sh --archive <tar.gz>`.

### Clew Desktop

Download the installer for your platform from [GitHub Releases](https://github.com/xczl-785/Clew/releases):

- **Windows (x64)**: `Clew-Desktop-Setup-<version>-windows-x64.exe`
- **macOS (arm64 / x64)**: `Clew-Desktop-<version>-macos-<arch>.zip` (unzip and move `Clew Desktop.app` to Applications)

> Release builds are currently unsigned and unnotarized, so Windows SmartScreen or macOS Gatekeeper may prompt on first launch. See [desktop/README.md](desktop/README.md) for desktop details.

---

## Quick Start

Start Clew inside any local repository:

```bash
cd /path/to/your-repo
clew
```

First-time setup takes two steps:
1. Run `/configure` to add a model provider (or sign in with a ChatGPT account).
2. Run `/models` to pick a working model and reasoning level, then start asking questions or requesting edits.

**Common Commands & Shortcuts**

| Action | Usage |
| --- | --- |
| Target directory / resume thread | `clew --repo <dir>` · `clew --resume <thread-id>` |
| Inspect config path / logs | `clew config path` · `clew logs` |
| Send / steer / queue | `Enter` to send (steers while running), `Tab` to queue for next turn, `Ctrl+J` / `Shift+Enter` for newline |
| Cancel & salvage draft | `Esc` to cancel current turn; `Ctrl+U` when idle to recover unsent input |
| Reference files & skills | Type `@` to search workspace paths; type `$` or `/skills` to pick and manage skills |
| Sessions, context & permissions | `/sessions` · `/new` · `/fork` · `/edit` · `/compact` · `/usage` · `/permissions` · `/agents` |
| Quit | `Ctrl+Q` or `Ctrl+C` when idle (interrupted turns recover on next launch) |

---

## Platforms & Boundaries

| Platform | Prebuilt Releases | Command Sandbox Backend | Status |
| --- | --- | --- | --- |
| **Windows (x64)** | TUI `.zip` + Desktop installer | Bundled MXC helper | Supported |
| **macOS (arm64 / x64)** | TUI `.tar.gz` + Desktop `.zip` | System Seatbelt | Supported (unnotarized) |
| **Linux** | Not yet published | Not yet implemented | Source build only |

**Design boundaries**: Clew is built strictly for personal local development—no server mode or cloud multi-tenancy. Project rules, skills, and model output never bypass host permissions or approval controls.

---

## Build from Source

Requires **Rust 1.85+** (`edition = "2024"`) and native C/C++ build tools (MSVC Build Tools on Windows). Building the Desktop app also requires **Node.js 22.18+**.

### Development Install

```powershell
# Windows: package a release archive and install/update the local TUI
.\package-clew-tui.cmd

# macOS / Linux
bash scripts/package-tui.sh --also-latest-alias --install
```

On macOS you can also double-click `package-clew-tui.command`. Archives and `.sha256` files remain in `dist/`. The underlying `scripts/package-tui.ps1` / `scripts/package-tui.sh` only package by default: add `-Install` / `--install` to install, `-SkipBuild` / `--skip-build` to reuse the `target/dev-install` cache, or `-Debug` / `--debug` for debug instead of the default release profile. `-StageDir <dir>` / `--stage-dir <dir>` writes binaries and notices directly into a private directory without packaging, installing or changing PATH; Desktop sidecar uses this mode.

Installation targets `%LOCALAPPDATA%\Clew\bin` on Windows and `~/.clew/bin` on Unix, not Cargo's `bin`. If an older `~/.cargo/bin/clew` takes precedence, adjust PATH or remove the older version. The Unix installer only prints PATH instructions. Close running Windows TUI sessions if replacement fails, then retry with the existing archive. For isolated installation use `scripts/install.ps1 -Archive <zip> -InstallDir <dir> -NoPathUpdate` / `bash scripts/install.sh --archive <tar.gz> --install-dir <dir>`.

```bash
# Run TUI directly from source without installing (workspace alias in .cargo/config.toml)
cargo clew /path/to/your-repo

# Run Clew Desktop in development mode
cd desktop && npm ci && npm run dev
```

<details>
<summary><strong>Local packaging, tests & repository layout</strong></summary>

<br/>

**Local standalone packaging**
- **Package and install/update the local TUI** (archives in `dist/`): run [package-clew-tui.cmd](package-clew-tui.cmd) on Windows or [package-clew-tui.command](package-clew-tui.command) on macOS. For packaging only, call `scripts/package-tui.ps1` / `bash scripts/package-tui.sh` directly without the install switch.
- **Desktop installers** (output in `desktop/release/`): run [package-clew-desktop.cmd](package-clew-desktop.cmd) on Windows or [package-clew-desktop.command](package-clew-desktop.command) on macOS (packaging scripts default to `http://127.0.0.1:7890` for Electron downloads when no proxy env vars are set).

**Checks & cache cleanup**

```bash
cargo test                                    # Offline deterministic Rust tests
cargo check --locked -p clew --all-targets    # Full Rust target check
cd desktop && npm run typecheck && npm run test:shell
```

Clean Rust build caches under `target/` using [clean-cache.cmd](clean-cache.cmd) (Windows) or [clean-cache.command](clean-cache.command) (macOS).

**Repository layout**

```text
Clew/
├─ src/                              # Rust core turn loop, app-server control plane, CLI & TUI
├─ crates/
│  ├─ coding-patch/                  # Multi-file patch engine & turn diff tracker
│  ├─ responses-protocol/            # Responses streaming protocol validator
│  ├─ restricted-execution-mxc/      # Windows MXC sandbox & helper
│  └─ restricted-execution-seatbelt/ # macOS Seatbelt sandbox
├─ desktop/                          # Clew Desktop (Electron / React)
├─ scripts/                          # Packaging, staging & install/update scripts
├─ locales/                          # Simplified Chinese / Traditional Chinese / English locales
├─ tests/                            # Deterministic integration tests & fixture repos
└─ docs/                             # Architecture, behavior contracts, capabilities & guides
```

</details>

---

## Documentation

The [documentation guide](docs/README.md) maps current rules, practical guides, open research and historical records.

*(Note: detailed internal docs under `docs/` are currently maintained in Chinese.)*

- **Mission & Status**: [docs/MISSION.md](docs/MISSION.md) · [docs/STATUS.md](docs/STATUS.md)
- **Architecture & Contracts**: [docs/architecture/ARCHITECTURE.md](docs/architecture/ARCHITECTURE.md) · [docs/contracts/BEHAVIOR_CONTRACT.md](docs/contracts/BEHAVIOR_CONTRACT.md)
- **Capabilities & Guides**: [capabilities/README.md](capabilities/README.md) · [desktop/README.md](desktop/README.md) · [Config example](config.example.json)
- **Logging & Local Data**: [Logging guide](docs/guides/LOGGING.md) · [Local data maintenance](docs/guides/local-data.md)

---

## License

Licensed under the [Apache License 2.0](LICENSE). Third-party attributions are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
