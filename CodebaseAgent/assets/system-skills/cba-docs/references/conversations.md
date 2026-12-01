# Conversations and collaboration

## Conversation, session, and turn

A Thread is the persistent conversation identity and its recorded facts. A Session
is a running instance opened over that Thread. A Turn is one task execution,
which can include several model requests and tool calls. Reopening the same
Thread creates a new Session without creating a different conversation.

The persistent record and model-visible context serve different purposes.
Persisted history supports recovery and inspection. The model receives the
current projection, which may include a compacted summary, subsequent messages,
project instructions, and host state. A long visible transcript does not prove
that the model receives every original message verbatim on every request.

## Resume, archive, and recovery

`codebase-agent --resume <full-thread-id>` locates a managed root conversation
across stored workspace partitions and uses its saved project. It accepts neither
an ID prefix nor an arbitrary log path, and it does not search child conversations.
Missing, ambiguous, damaged, occupied, or invalidly bound conversations fail
explicitly instead of silently opening an empty one.

Useful operator commands are:

```sh
codebase-agent thread list --repo <project-root>
codebase-agent thread list --repo <project-root> --archived
codebase-agent thread archive --id <full-thread-id>
codebase-agent thread restore --id <full-thread-id>
```

Archiving preserves the ID and history but hides the conversation from the active
list and blocks resume until explicitly restored. Archive and restore do not stop
another writer; an occupied conversation is rejected. TUI `/sessions` lists active
conversations and `/new` starts another conversation in the managed workspace.

Recovery rebuilds committed facts. It does not automatically repeat an unfinished
model request or tool call. A prior interruption can leave a tool's outcome unknown;
inspect the resulting state before deciding whether to retry an operation.

## Context compaction

Automatic compaction can summarize the active model context when its configured
threshold is reached and then continue the same Turn. Explicit model compaction
is a separate task; it does not send an ordinary user question or replay tools.
It cannot accept running-input steering while it is compacting.

A successful checkpoint changes the active context while keeping durable history
available for recovery. It is not a guarantee that every detail survives the
summary. Skills may survive as usage clues rather than full text and can be read
again from their current package. Project rules are supplied separately from the
history being compacted.

Do not confuse interactive model compaction with the operator maintenance command
`thread compact --state <file> --summary-file <file>`, which accepts a summary
provided by the operator. Do not invoke that maintenance operation as a routine
way to improve an active conversation.

## Running input and cancellation

Queue schedules input for subsequent work; Steer supplies input to the current
eligible Turn at a safe boundary. Neither changes a request already in flight.
An accepted input is not necessarily recorded or seen by the model yet. Use actual
recording/request feedback rather than interpreting queue acceptance as completion.

In TUI, Esc requests cancellation of the current Turn. Cancellation does not undo
file changes or committed history, and stopping local model waiting does not prove
the remote provider stopped. If a tool's execution outcome is unconfirmed, check
the actual state before repeating it. Ctrl+C exits the terminal interface and is
not equivalent to a confirmed cooperative cancellation.

## Subagent collaboration

Use the collaboration tools actually declared in the session. The parent owns
delegation and integration; children run their own model/tool loop and do not
automatically receive later parent conversation messages.

| Operation | Meaning |
| --- | --- |
| `spawn_agent` | Create a direct child and submit its initial task. The creation receipt is not a finished task. |
| `send_message` | Deliver information; an idle child is not started by this operation. |
| `followup_task` | Submit work and start an idle child, or arrange input for a busy child. It can explicitly reload a recoverable unloaded child. |
| `list_agents` | Inspect lifecycle state; idle or a result notification is not proof that the business goal succeeded. |
| `wait_agent` | Wait for mailbox activity or accepted user steering. A timeout ends the wait, not the child task. |
| `interrupt_agent` | Request cancellation while preserving the identity for later work. The request receipt is not confirmation of completed cancellation. |
| `close_agent` | Permanently close that child identity, retain history, and release resident capacity after shutdown. |

Children share the working files. Delegation does not create a worktree, file lock,
automatic merge, or task-level write isolation. Assign clear file ownership and
verify the combined result. The parent's per-turn diff does not aggregate child edits.

The configurable resident-child limit defaults to four; zero disables creation.
Changing it requires a restart. Unloaded historical children do not occupy resident
capacity. After reopening the parent, inspect the child list and use explicit
follow-up to continue a recoverable child; old unconsumed mail is not guaranteed
to survive. A child's model configuration must still resolve successfully.

Parent completion or Turn cancellation does not itself stop children. Closing the
owning application collaboration session shuts them down. The TUI `/agents` or
Ctrl+G view is for inspecting direct children, not taking over their execution.
