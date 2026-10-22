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

activity-cancelling-detail = Cancelling · waiting for turn cleanup

activity-compact-wait = Waiting for compaction

activity-compact-active = Compacting

activity-model-wait = Waiting for model

activity-model-request = Requesting model

activity-compact-retry-wait = Waiting to retry compaction

activity-retry-wait = Waiting to retry

activity-request-detail = { $phase } · attempt { $attempt }

activity-retry-detail = { $phase } · attempt { $attempt } · backoff { $delay } ms

activity-tools-detail = Running tools: { $count }

activity-group-title =
    { $arrow } Work · { $count ->
        [one] { $count } tool call
       *[other] { $count } tool calls
    }{ $status }{ $issues }{ $checkpoint }

activity-issues-suffix = { " " }· has tool issues

activity-checkpoint-suffix = { " " }· has context boundary

activity-unconfirmed = { "  " }Unconfirmed process content

tool-call-fallback = Call #{ $call }

tool-details = Arguments: { $arguments }
    Result: { $result }

tool-not-recorded = Not recorded

tool-no-result = No result yet

tool-queued = Queued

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

