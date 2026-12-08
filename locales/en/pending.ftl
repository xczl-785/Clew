pending-stopped-unrecorded = Turn stopped; input has not been confirmed in history.

pending-awaiting = Awaiting receipt

pending-rejected = Not sent (Ctrl+U to recover when idle)

pending-input = { $status } · { $content }{ $reason }

pending-reason = { " " }· { $reason }

pending-queued = Queued { $index } · { $content }

pending-more = { $count ->
        [one] 1 more pending input
       *[other] { $count } more pending inputs
    }

pending-no-active-turn = No active turn accepted this input.

pending-turn-mismatch = Target turn changed (expected { $expected }, current { $actual }).

pending-not-steerable = The current turn cannot accept additional input.

pending-duplicate = This input was already submitted; wait for its receipt.
