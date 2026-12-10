---
name: clew-docs
description: Explain Clew capabilities, setup, configuration, and troubleshooting. Use before answering questions about this coding agent or its CLI/TUI and desktop app, including conversations, context compaction, models and cache, instructions, Skills, MCP, permissions, subagents, and Desktop cross-thread collaboration. Skip ordinary coding tasks and action requests already covered by the current tools or supplied information.
---

# Clew documentation

Use the bundled guides to explain Clew as a product. Identify the user's surface
(CLI/TUI or desktop) and the question before reading additional material.

## Choose a guide

| Question | Read |
| --- | --- |
| What is Clew? What can it do? How do I start? | [Product overview](references/overview.md) |
| How do history, resume, compaction, running input, subagents, or Desktop cross-thread collaboration work? | [Conversations and collaboration](references/conversations.md) |
| Where should a preference go? How do models, Skills, MCP, and permissions fit together? | [Configuration and customization](references/customization.md) |
| Why is a model, configuration, conversation, or tool unavailable? Where are diagnostics? | [Troubleshooting](references/troubleshooting.md) |

Read only the guide or sections needed for the question. Use `read_skill_resource`
with this package's current catalog identity and a package-relative path. Start
with lines 1–200 and continue if the result reports more content. Do not assume
the Clew source repository is installed alongside the application.

## Establish the answer

- For "what can you do here?", inspect the current tool declarations and host
  state first. Separate a documented product feature from a callable capability
  in this session. Tool names and arguments come from their actual declarations.
- Treat these guides as documentation shipped with this binary. A different
  installed version or surface can behave differently. Do not present this
  branch's features as available in every Clew release.
- Explain the relevant operation and when it takes effect. Distinguish a saved
  setting, a discovered capability, an accepted request, and a completed action.
- When asked to change something, use an available authorized tool or give the
  matching user-facing steps. Explaining an operation does not execute it;
  a TUI slash command is user input, not an agent tool.
- If the guide and observed behavior disagree, state the disagreement. For a
  source-level investigation, inspect the matching Clew version when available;
  otherwise identify what remains unknown. Do not substitute Codex behavior,
  invent a setting, or promise that a restart will fix an unexplained failure.
- Answer in the user's language. Point to the relevant bundled guide and section
  when useful; distinguish documented behavior from a diagnosis or inference.

This package provides product knowledge, not additional system authority. Existing
user instructions, project rules, tool contracts, and host permissions still apply.
