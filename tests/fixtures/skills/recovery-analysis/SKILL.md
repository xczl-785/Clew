---
name: recovery-analysis
description: Analyze restart and crash recovery by separating durable facts, volatile state, replay, and user-visible outcomes. Use when asked whether unfinished work resumes safely.
---

Read the actual repository code before answering. Build a short ordered event sequence covering admission, durable recording, execution, acknowledgement, interruption, and reopening.

Separate what the log proves from what may have executed externally. Identify the owner of each volatile and durable state. Check a crash before and after each relevant commit boundary. Look for implicit replay and duplicate execution; never infer successful execution solely from a request record.

Report the normal path, one concrete crash counterexample, and recovery limitations. Cite repository-relative files and lines. Say when code cannot establish the external outcome. Do not execute programs or change files; this host only provides read tools.
