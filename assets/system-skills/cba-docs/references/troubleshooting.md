# Troubleshooting

## Start with the observed failure

Identify the surface, installed version if available, operation, exact visible
error, and whether the problem affects a new conversation or an existing one.
Reuse information already supplied. Read only relevant settings or diagnostics;
do not collect an entire home directory, credential store, or conversation archive.

Separate documented behavior from an observed fault and a possible cause. A
successful request proves that request worked, not that every selector or cache
path is healthy. Do not use restart, cache deletion, or reconnection as an
unexplained universal remedy.

## Models and reasoning options

| Symptom | What to distinguish and inspect |
| --- | --- |
| Model or reasoning selector becomes empty while conversation still works | Active runtime selection versus selector projection, saved configuration, and directory state. Continued generation does not prove the selector is correct. |
| Directory refresh does not change the active model | Refresh updates model information; it is not a working-model switch. Inspect the actual refresh result and selection separately. |
| Working selection disappears after reopening | Selected configuration source, explicit startup selection, default, last successful selection, persisted preference, and save errors. Check evidence before editing defaults. |
| Reasoning choices are absent | Whether metadata is unknown, the service uses its default, or the exact model/protocol disallows the choice. Do not fabricate an effort level. |
| A new Turn fails after configuration changes | The new Turn resolves current configuration; an earlier successful Turn used its own snapshot. Check the referenced service, model, and authentication. |

Connection saving, directory discovery, generation, reasoning compatibility, and
history compatibility are different stages. HTTP 403 does not by itself prove a
bad key; 404 does not by itself prove a model is absent. A directory endpoint
failure does not prove the generation endpoint is unavailable.

Custom and overridden endpoints do not inherit every official provider guarantee.
If a probe or generation could contact a service, make its target and effect clear
and follow the actual authorization path. Do not silently run a billable request
just to answer a product question.

## Configuration changes appear ineffective

First check the actual configuration source with `codebase-agent config path`,
including any explicit `--config` override. Then identify the relevant lifecycle:

- A running model Turn retains its configuration snapshot; a new Turn resolves
  current model configuration.
- The root MCP runtime adopts saved changes before the next ordinary Turn's
  first model request. The selected adapter and existing model window determine
  which tool definitions the model can see.
- Child resident-capacity changes require a restart.
- Rule snapshots are loaded during Session construction; reopening reloads them.
- Skills catalog updates and method-body reads are separate operations.

On a concurrent configuration conflict, reread rather than overwrite unrelated
settings. Do not convert a diagnostic discrepancy into a new hidden preference
or compatibility layer.

## Conversation cannot be resumed

Check the full root Thread ID, saved workspace binding, archive state, file
integrity, and whether another process already owns the conversation. Resume
does not accept prefixes, arbitrary paths, or child Thread IDs. Restoring an
archived conversation and recovering interrupted history are different operations.

Do not delete the history or force a second writer to clear an occupancy error.
If the original project is missing or the log is damaged, report that specific
failure rather than opening another project as if it were the same conversation.
An interrupted operation with an unknown result needs state inspection before retry.

## A Skill or MCP tool is missing

For Skills, inspect catalog source, enablement, completeness/diagnostics, duplicate
names, and actual reads. A preserved last-known list can be unverified; it does not
grant reading access. A system-cache installation failure can affect the System
source without removing user/project packages.

For MCP, distinguish saved, allowed, enabled, successfully checked, and actually
published in this Session. Check platform/transport support, current permissions,
and authentication. After saving a change, check the next ordinary Turn in the
same conversation. If the refreshed catalog lacks a model-visible declaration
in the existing window, check the adapter or start a new conversation. Checking
a service does not enable it, approve a call, or guarantee arbitrary third-party
compatibility. An existing historical tool result is not a currently callable tool.

## Subagent did not continue

`send_message` does not start an idle child; `followup_task` submits executable
work. Inspect the actual lifecycle state. An unloaded recoverable child needs
explicit follow-up; a permanently closed identity cannot continue. Check resident
capacity and saved model-profile validity. A wait timeout does not cancel the child.

## Local diagnostics

Use the read-only operator command:

```sh
codebase-agent logs
```

It reports log location and health for recently completed runs, skipping active
files. It is not live monitoring of another process. The default application root
is `~/.cba`; use reported paths rather than assuming older platform locations.

For a necessary reproduction, the startup prefix `--log-filter` or environment
variable `CODEBASE_AGENT_LOG` selects logging detail. For example:

```sh
codebase-agent --log-filter 'codebase_agent=debug' --repo <project-root>
```

This affects the newly launched process, not an already-running app. Debug cannot
recover details that were never collected. Logs contain bounded diagnostic events,
not a full transcript or a credential dump; correlate available run, Thread, Turn,
and call identifiers. Missing health summaries can mean interruption or logging
failure, not zero errors. Share only the relevant diagnostic excerpt and describe
what it establishes and what remains unknown.
