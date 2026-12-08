# Product overview

## Purpose and capabilities

CBA, short for CodebaseAgent, is a local coding agent. It can understand a codebase,
make requested changes, run appropriate checks, and report the result through the
tools and permissions actually provided by its host.

The product includes repository reading, controlled file editing and commands,
persistent conversations, context compaction, configurable model connections,
local Skills, subagent collaboration, and an MCP client. A feature being part of
CBA does not mean it is enabled, supported on this platform, or exposed in this
particular session. Check the current tool list and host state for availability.

CBA is implemented in Rust. Codex is an architectural reference, not the runtime
behind CBA. Codex commands, configuration paths, plugins, subscriptions, and cloud
capabilities do not automatically apply to CBA.

## Product surfaces

| Surface | Use and scope |
| --- | --- |
| CLI/TUI | Run `codebase-agent` in a target directory, or use `--repo <root>` to choose it explicitly. Ordinary startup opens the interactive terminal interface; `tui` is an alias. |
| Desktop | A local graphical client with projects, conversations, settings, and worktree review. It uses the shared Rust application services and stdio conversation runtime. |
| Maintenance CLI | Inspect configuration, list/archive/restore conversations, or inspect logs. These are explicit operator commands, not extra model tools. |

CLI/TUI and desktop share application configuration and conversation storage.
Different conversations may run independently; a single conversation permits
only one writer at a time. The desktop app is not a remote execution service,
and a stored conversation is not a background job that continues after exit.

The terminal interface and desktop do not have identical controls. Label concrete
steps by surface instead of applying a terminal shortcut to a desktop menu.

## Starting and continuing work

Run from the intended project directory, or specify it:

```sh
codebase-agent --repo <project-root>
```

Connect a model through the available model/service settings, select the working
model and reasoning option, and submit a task. In TUI, `/configure` manages
connections and `/models` selects a working model. In desktop, use the model
selector and Settings model/connection pages. Exact labels can vary by version.

Continue a managed root conversation by its full ID:

```sh
codebase-agent --resume <full-thread-id>
```

Resume uses the conversation's saved project binding; do not combine `--resume`
with `--repo`. See the conversations guide for recovery and archive semantics.

## Choosing an extension point

| Need | Starting point |
| --- | --- |
| A constraint for this task | State it in the current conversation. |
| Project conventions and commands | Project `AGENTS.md` and project-owned documentation. |
| A reusable method or specialized knowledge | A Skill with focused references as needed. |
| External tools and resources | An explicitly configured and permitted MCP service. |
| Model connection, execution preferences, or permissions | The corresponding application settings. |

The customization guide explains these choices. Product documentation describes
what CBA provides; it does not prescribe a development workflow for every project.
