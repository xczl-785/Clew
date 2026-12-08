activity-cancelling = Cancelling

activity-ready = Ready

activity-compacting = Organizing context

activity-thinking = Thinking

activity-compact-retry = Context: waiting to retry

activity-retry = Waiting to retry

activity-results = Processing results

activity-tools = Running tools

activity-completed = Completed

activity-cancelled = Cancelled

activity-failed = Turn failed

activity-interrupted = Interrupted

activity-answering = Generating answer

activity-preparing = Preparing

activity-running = Running

activity-committing = Saving answer

activity-compact-completed = Context organized

activity-compact-failed = Compaction failed

activity-request-failed = Request failed

activity-group-title =
    { $arrow } Work · { $count ->
        [one] { $count } tool call
       *[other] { $count } tool calls
    }

activity-unconfirmed = { "  " }Unconfirmed process content

tool-call-fallback = Call #{ $call }

tool-details = Arguments: { $arguments }
    Result: { $result }

tool-not-recorded = Not recorded

tool-no-result = No result yet

tool-reviewing = Reviewing
tool-approval-review-failed = Not run: review failed
tool-approval-review-timed-out = Not run: approval timed out
tool-policy-denied = Not run: policy blocked
tool-queued = Queued

tool-running = Running

tool-failure = Failed

tool-rejected = Not run: rejected

tool-skipped = Not run: cancelled

tool-aborted = Stopped waiting: result unconfirmed

tool-unknown = Result unknown

tool-read-file = Read file

tool-search-text = Search text

tool-list-files = List files

tool-find-files = Find files

tool-repository-info = Repository info

tool-apply-patch = Apply patch

tool-run-command = Run command

tool-poll-command = Read command output

tool-stop-command = Stop command

tool-web-search = Search web

tool-web-open = Read web page

tool-web-find = Find in page

command-process-starting = Waiting for process start

command-process-running = Process running

command-process-stopping = Process stopping

command-process-exited = Process exited

tool-get-turn-diff = View turn diff

patch-current-diff = This edit

patch-turn-diff = Turn net diff

patch-diff-unavailable = Turn diff unavailable: some changes are unconfirmed.

patch-current-diff-inexact = This edit may be incomplete; only confirmed differences are shown below.

patch-diff-empty = No net text differences.

patch-diff-truncated = Displayed content was truncated; this does not mean the edit is incomplete.

patch-error = Error { $code }: { $reason }

patch-scope-note = Diffs cover apply_patch only, excluding commands and external edits.


tool-wait-command = Wait for command completion
command-background-running = Running in background
command-background-resume = Running in background · will continue when finished
command-process-unknown = Final state not confirmed
