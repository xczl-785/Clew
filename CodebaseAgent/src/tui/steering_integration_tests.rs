use super::*;
use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, Model, ModelContentObserver, ModelContentUpdate, ModelError,
    ModelRequest, ModelResponse, ModelSample, SessionIdentity, TurnInput,
};
use tokio::sync::{Semaphore, mpsc};

struct GatedReplies {
    requests: Arc<Mutex<Vec<ModelRequest>>>,
    entered: mpsc::UnboundedSender<usize>,
    release: Arc<Semaphore>,
}

impl Model for GatedReplies {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        let sequence = {
            let mut requests = self.requests.lock().unwrap();
            requests.push(request);
            requests.len()
        };
        self.entered.send(sequence).unwrap();
        self.release.acquire().await.unwrap().forget();
        Ok(ModelResponse::final_text(format!("answer {sequence}")))
    }

    async fn sample_observed(
        &mut self,
        request: ModelRequest,
        observer: &mut dyn ModelContentObserver,
    ) -> Result<ModelSample, ModelError> {
        let sequence = self.requests.lock().unwrap().len() + 1;
        observer.observe(ModelContentUpdate::Snapshot(format!("preview {sequence}")));
        self.sample(request).await.map(ModelSample::without_usage)
    }
}

fn state() -> TuiState {
    let mut ui = TuiState::new(super::tests::metadata());
    ui.delivery.steering_enabled = true;
    ui
}

fn model() -> (GatedReplies, mpsc::UnboundedReceiver<usize>) {
    let (entered, receiver) = mpsc::unbounded_channel();
    (
        GatedReplies {
            requests: Arc::new(Mutex::new(Vec::new())),
            entered,
            release: Arc::new(Semaphore::new(0)),
        },
        receiver,
    )
}

fn runtime(model: GatedReplies, observer: content_channel::ChannelObserver) -> Agent<GatedReplies> {
    Agent::new(
        model,
        AgentLimits::new(6, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    )
    .with_run_observer(observer)
}

fn drain_with_duplicate_receipts(
    ui: &mut TuiState,
    events: &mut content_channel::ObservationReceiver,
) {
    while let Some(Some(event)) = events.next().now_or_never() {
        ui.observe(event.clone());
        if matches!(
            event,
            RunObservation::UserMessageRecorded { .. }
                | RunObservation::AssistantMessageCommitted { .. }
        ) {
            ui.observe(event);
        }
    }
}

fn has_user(request: &ModelRequest, text: &str) -> bool {
    request
        .history()
        .iter()
        .any(|entry| matches!(entry, HistoryEntry::UserMessage(content) if content == text))
}

#[tokio::test]
async fn same_turn_receipts_keep_equal_text_distinct_and_protect_two_committed_answers() {
    let (model, mut entered) = model();
    let release = model.release.clone();
    let requests = model.requests.clone();
    let (observer, mut events) = observation_channel();
    let mut agent = runtime(model, observer);
    let handle = agent.turn_input_handle();
    let mut ui = state();
    let initial = ui
        .delivery
        .pending_inputs
        .create("question".into())
        .unwrap();
    ui.delivery
        .pending_inputs
        .register_pending(initial.clone(), 0);
    ui.begin_turn(initial.content().into());
    let cancellation = TurnCancellation::new();
    let run = agent.run_turn_with_steering(initial, &cancellation);
    tokio::pin!(run);
    tokio::select! {
        result = &mut run => panic!("must wait at first request: {result:?}"),
        sequence = entered.recv() => assert_eq!(sequence, Some(1)),
    }
    drain_with_duplicate_receipts(&mut ui, &mut events);
    let turn = ui.delivery.active_turn_id.unwrap();
    ui.submit_steer(&handle.clone().into(), "same supplement".into());
    ui.submit_steer(&handle.clone().into(), "same supplement".into());
    let ids = ui
        .delivery
        .pending_inputs
        .pending()
        .iter()
        .map(|p| p.input.id().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    release.add_permits(1);
    tokio::select! {
        result = &mut run => panic!("supplements should continue same Turn: {result:?}"),
        sequence = entered.recv() => assert_eq!(sequence, Some(2)),
    }
    drain_with_duplicate_receipts(&mut ui, &mut events);
    assert!(ui.delivery.pending_inputs.pending().is_empty());
    assert_eq!(
        ui.conversation
            .messages
            .iter()
            .filter(|m| m.source == "You\nsame supplement")
            .count(),
        2
    );
    assert_eq!(ui.delivery.active_turn_id, Some(turn));
    ui.submit_steer(&handle.clone().into(), "continue again".into());
    release.add_permits(1);
    tokio::select! {
        result = &mut run => panic!("third request must remain active: {result:?}"),
        sequence = entered.recv() => assert_eq!(sequence, Some(3)),
    }
    drain_with_duplicate_receipts(&mut ui, &mut events);
    // A fresh preview must address a fresh display row even if throttling has
    // coalesced the channel's latest snapshot.
    let scope = ui.content_scope.clone().unwrap();
    ui.observe(RunObservation::ContentSnapshot {
        scope,
        text: "third preview".into(),
    });
    for text in ["Agent\nanswer 1", "Agent\nanswer 2"] {
        let answer = ui
            .conversation
            .messages
            .iter()
            .find(|m| m.source == text)
            .unwrap();
        assert_eq!(answer.delivery, DeliveryState::Delivered);
    }
    assert!(ui.conversation.join("\n").contains("third preview"));
    assert_eq!(
        requests.lock().unwrap()[1]
            .history()
            .iter()
            .filter(|entry| {
                matches!(entry, HistoryEntry::UserMessage(text) if text == "same supplement")
            })
            .count(),
        2
    );
    release.add_permits(1);
    let result = run.await;
    drain_with_duplicate_receipts(&mut ui, &mut events);
    ui.finish_turn(result);
    assert_eq!(
        ui.conversation
            .messages
            .iter()
            .filter(|m| matches!(m.presentation, MessagePresentation::Agent))
            .count(),
        3
    );
}

#[tokio::test]
async fn queue_starts_serial_distinct_turns_and_is_absent_from_earlier_requests() {
    let (model, mut entered) = model();
    let release = model.release.clone();
    let requests = model.requests.clone();
    let (observer, mut events) = observation_channel();
    let mut agent = runtime(model, observer);
    let mut ui = state();
    ui.delivery
        .pending_inputs
        .enqueue("queued one".into())
        .unwrap();
    ui.delivery
        .pending_inputs
        .enqueue("queued two".into())
        .unwrap();
    let mut input = ui.delivery.pending_inputs.create("initial".into()).unwrap();
    let mut turns = Vec::new();
    for sequence in 1..=3 {
        ui.delivery
            .pending_inputs
            .register_pending(input.clone(), 0);
        ui.begin_turn(input.content().into());
        let cancellation = TurnCancellation::new();
        let result = {
            let run = agent.run_turn_with_steering(input, &cancellation);
            tokio::pin!(run);
            tokio::select! {
                result = &mut run => panic!("must wait for model: {result:?}"),
                actual = entered.recv() => assert_eq!(actual, Some(sequence)),
            }
            drain_with_duplicate_receipts(&mut ui, &mut events);
            turns.push(ui.delivery.active_turn_id.unwrap());
            assert!(ui.next_queued_start().is_none());
            release.add_permits(1);
            run.await
        };
        drain_with_duplicate_receipts(&mut ui, &mut events);
        ui.finish_turn(result);
        if sequence < 3 {
            input = ui
                .next_queued_start()
                .expect("normal completion releases next queued input");
        } else {
            assert!(ui.next_queued_start().is_none());
            break;
        }
    }
    assert_ne!(turns[0], turns[1]);
    assert_ne!(turns[1], turns[2]);
    let requests = requests.lock().unwrap();
    assert!(!has_user(&requests[0], "queued one"));
    assert!(!has_user(&requests[0], "queued two"));
    assert!(has_user(&requests[1], "queued one"));
    assert!(!has_user(&requests[1], "queued two"));
    assert!(has_user(&requests[2], "queued two"));
}

#[tokio::test]
async fn closed_turn_steer_schedules_same_input_only_after_old_future_is_finished() {
    let (model, _receiver) = model();
    model.release.add_permits(1);
    let (observer, mut events) = observation_channel();
    let mut agent = runtime(model, observer);
    let handle = agent.turn_input_handle();
    let mut ui = state();
    ui.begin_turn("first".into());
    let result = agent
        .run_turn_with_steering(
            TurnInput::new("first", "first").unwrap(),
            &TurnCancellation::new(),
        )
        .await;
    drain_with_duplicate_receipts(&mut ui, &mut events);
    assert!(handle.active_turn_id().is_none());
    ui.submit_steer(&handle.clone().into(), "arrived during closing".into());
    let pending = ui.delivery.pending_inputs.pending()[0].input.clone();
    assert_eq!(
        ui.delivery
            .pending_inputs
            .queued()
            .front()
            .and_then(pending_inputs::QueuedRequest::input),
        Some(&pending)
    );
    assert!(ui.next_queued_start().is_none());
    ui.finish_turn(result);
    assert_eq!(ui.next_queued_start(), Some(pending));
    assert!(ui.next_queued_start().is_none());
}

#[tokio::test]
async fn stale_turn_retries_actual_turn_once_and_legacy_rejection_retains_input() {
    let (model, mut entered) = model();
    let release = model.release.clone();
    let (observer, mut events) = observation_channel();
    let mut agent = runtime(model, observer);
    let handle = agent.turn_input_handle();
    let mut ui = state();
    release.add_permits(1);
    ui.begin_turn("old".into());
    let result = agent
        .run_turn_with_steering(
            TurnInput::new("old", "old").unwrap(),
            &TurnCancellation::new(),
        )
        .await;
    assert_eq!(entered.recv().await, Some(1));
    drain_with_duplicate_receipts(&mut ui, &mut events);
    let old = ui.delivery.active_turn_id.unwrap();
    ui.finish_turn(result);
    ui.begin_turn("new".into());
    let cancellation = TurnCancellation::new();
    {
        let run =
            agent.run_turn_with_steering(TurnInput::new("new", "new").unwrap(), &cancellation);
        tokio::pin!(run);
        tokio::select! {
            result = &mut run => panic!("must wait at current Turn: {result:?}"),
            sequence = entered.recv() => assert_eq!(sequence, Some(2)),
        }
        let actual = handle.active_turn_id().unwrap();
        assert_ne!(actual, old);
        ui.delivery.active_turn_id = Some(old);
        ui.submit_steer(&handle.clone().into(), "retry supplement".into());
        let pending = &ui.delivery.pending_inputs.pending()[0];
        assert_eq!(pending.target_turn, actual.value());
        assert_eq!(
            pending.status,
            pending_inputs::PendingStatus::AwaitingRecord
        );
        let input = pending.input.clone();
        assert!(
            ui.delivery
                .pending_inputs
                .retry(
                    input.id(),
                    &codebase_agent::SteerError::ExpectedTurnMismatch {
                        expected: old,
                        actual
                    }
                )
                .is_none()
        );
        cancellation.cancel();
        let _ = run.await;
    }
    let mut legacy_ui = state();
    legacy_ui.begin_turn("legacy".into());
    let cancellation = TurnCancellation::new();
    let run = agent.run_turn_with_cancellation("legacy", &cancellation);
    tokio::pin!(run);
    tokio::select! {
        result = &mut run => panic!("legacy request must wait: {result:?}"),
        sequence = entered.recv() => assert_eq!(sequence, Some(3)),
    }
    legacy_ui.submit_steer(&handle.clone().into(), "retained".into());
    let pending = &legacy_ui.delivery.pending_inputs.pending()[0];
    assert_eq!(pending.input.content(), "retained");
    assert!(matches!(
        pending.status,
        pending_inputs::PendingStatus::Rejected(_)
    ));
    assert!(legacy_ui.delivery.scheduled_starts.is_empty());
    cancellation.cancel();
    let _ = run.await;
}

#[tokio::test]
async fn cancelled_turn_resubmits_unrecorded_steer_with_original_identity_in_next_turn() {
    let (model, mut entered) = model();
    let release = model.release.clone();
    let requests = model.requests.clone();
    let (observer, mut events) = observation_channel();
    let mut agent = runtime(model, observer);
    let handle = agent.turn_input_handle();
    let mut ui = state();
    ui.delivery
        .pending_inputs
        .enqueue("later queue".into())
        .unwrap();
    ui.begin_turn("first".into());
    let cancellation = TurnCancellation::new();
    let (pending, old_turn, result) = {
        let run = agent
            .run_turn_with_steering(TurnInput::new("initial", "first").unwrap(), &cancellation);
        tokio::pin!(run);
        tokio::select! {
            result = &mut run => panic!("first request should wait: {result:?}"),
            sequence = entered.recv() => assert_eq!(sequence, Some(1)),
        }
        drain_with_duplicate_receipts(&mut ui, &mut events);
        let old_turn = ui.delivery.active_turn_id.unwrap();
        ui.submit_steer(&handle.clone().into(), "unrecorded supplement".into());
        let pending = ui.delivery.pending_inputs.pending()[0].input.clone();
        cancellation.cancel();
        ui.observe_cancellation(&cancellation);
        assert!(ui.next_queued_start().is_none());
        (pending, old_turn, run.await)
    };
    assert!(matches!(result, Err(TurnError::Cancelled)));
    drain_with_duplicate_receipts(&mut ui, &mut events);
    assert_eq!(ui.delivery.pending_inputs.pending()[0].input, pending);
    ui.finish_turn(result);
    let next = ui
        .next_queued_start()
        .expect("unrecorded Steer must be scheduled after cancellation completes");
    assert_eq!(next, pending);
    assert!(ui.next_queued_start().is_none());

    ui.begin_turn(next.content().into());
    let cancellation = TurnCancellation::new();
    let result = {
        let run = agent.run_turn_with_steering(next, &cancellation);
        tokio::pin!(run);
        tokio::select! {
            result = &mut run => panic!("replacement Turn should wait: {result:?}"),
            sequence = entered.recv() => assert_eq!(sequence, Some(2)),
        }
        drain_with_duplicate_receipts(&mut ui, &mut events);
        assert_ne!(ui.delivery.active_turn_id.unwrap(), old_turn);
        assert!(ui.delivery.pending_inputs.pending().is_empty());
        assert_eq!(
            ui.conversation
                .messages
                .iter()
                .filter(|message| message.source == "You\nunrecorded supplement")
                .count(),
            1
        );
        release.add_permits(1);
        run.await
    };
    drain_with_duplicate_receipts(&mut ui, &mut events);
    ui.finish_turn(result);
    assert_eq!(ui.next_queued_start().unwrap().content(), "later queue");
    let requests = requests.lock().unwrap();
    assert!(!has_user(&requests[0], pending.content()));
    assert!(has_user(&requests[1], pending.content()));
    assert!(!has_user(&requests[1], "later queue"));
}

#[tokio::test]
async fn cancelled_turn_merges_unrecorded_steers_into_one_replacement_turn() {
    let (model, mut entered) = model();
    let release = model.release.clone();
    let requests = model.requests.clone();
    let (observer, mut events) = observation_channel();
    let mut agent = runtime(model, observer);
    let handle = agent.turn_input_handle();
    let mut ui = state();
    ui.delivery
        .pending_inputs
        .enqueue("later queue".into())
        .unwrap();
    ui.begin_turn("first".into());
    let cancellation = TurnCancellation::new();
    let (pending, old_turn, result) = {
        let run = agent
            .run_turn_with_steering(TurnInput::new("initial", "first").unwrap(), &cancellation);
        tokio::pin!(run);
        tokio::select! {
            result = &mut run => panic!("first request should wait: {result:?}"),
            sequence = entered.recv() => assert_eq!(sequence, Some(1)),
        }
        drain_with_duplicate_receipts(&mut ui, &mut events);
        let old_turn = ui.delivery.active_turn_id.unwrap();
        ui.submit_steer(&handle.clone().into(), "unrecorded supplement".into());
        ui.submit_steer(&handle.clone().into(), "second supplement".into());
        let pending = ui.delivery.pending_inputs.pending()[0].input.clone();
        cancellation.cancel();
        ui.observe_cancellation(&cancellation);
        assert!(ui.next_queued_start().is_none());
        (pending, old_turn, run.await)
    };
    assert!(matches!(result, Err(TurnError::Cancelled)));
    drain_with_duplicate_receipts(&mut ui, &mut events);
    assert_eq!(ui.delivery.pending_inputs.pending()[0].input, pending);
    ui.finish_turn(result);
    let next = ui
        .next_queued_start()
        .expect("unrecorded Steer must be scheduled after cancellation completes");
    assert_ne!(next.id(), pending.id());
    assert_eq!(next.content(), "unrecorded supplement\nsecond supplement");
    assert!(ui.next_queued_start().is_none());

    ui.begin_input_turn(&next);
    let cancellation = TurnCancellation::new();
    let result = {
        let run = agent.run_turn_with_steering(next, &cancellation);
        tokio::pin!(run);
        tokio::select! {
            result = &mut run => panic!("replacement Turn should wait: {result:?}"),
            sequence = entered.recv() => assert_eq!(sequence, Some(2)),
        }
        drain_with_duplicate_receipts(&mut ui, &mut events);
        assert_ne!(ui.delivery.active_turn_id.unwrap(), old_turn);
        assert!(ui.delivery.pending_inputs.pending().is_empty());
        assert_eq!(
            ui.conversation
                .messages
                .iter()
                .filter(|message| message.source == "You\nunrecorded supplement\nsecond supplement")
                .count(),
            1
        );
        release.add_permits(1);
        run.await
    };
    drain_with_duplicate_receipts(&mut ui, &mut events);
    ui.finish_turn(result);
    assert_eq!(ui.next_queued_start().unwrap().content(), "later queue");
    let requests = requests.lock().unwrap();
    assert!(!has_user(&requests[0], pending.content()));
    assert!(has_user(
        &requests[1],
        "unrecorded supplement\nsecond supplement"
    ));
    assert!(!has_user(&requests[1], pending.content()));
    assert_eq!(requests.len(), 2);
    assert!(!has_user(&requests[1], "later queue"));
}

#[tokio::test]
async fn receipt_arriving_after_escape_removes_pending_before_cancellation_resubmission() {
    let (model, mut entered) = model();
    let release = model.release.clone();
    let (observer, mut events) = observation_channel();
    let mut agent = runtime(model, observer);
    let handle = agent.turn_input_handle();
    let mut ui = state();
    ui.delivery
        .pending_inputs
        .enqueue("later queue".into())
        .unwrap();
    ui.input = "draft".to_owned().into();
    ui.begin_turn("first".into());
    let cancellation = TurnCancellation::new();
    let result = {
        let run = agent
            .run_turn_with_steering(TurnInput::new("initial", "first").unwrap(), &cancellation);
        tokio::pin!(run);
        tokio::select! {
            result = &mut run => panic!("first request should wait: {result:?}"),
            sequence = entered.recv() => assert_eq!(sequence, Some(1)),
        }
        drain_with_duplicate_receipts(&mut ui, &mut events);
        ui.submit_steer(
            &handle.clone().into(),
            "recorded before cancellation".into(),
        );
        release.add_permits(1);
        tokio::select! {
            result = &mut run => panic!("second request should wait: {result:?}"),
            sequence = entered.recv() => assert_eq!(sequence, Some(2)),
        }
        // Runtime has already recorded this input, but the UI has not yet
        // processed the receipt when Escape is pressed.
        assert_eq!(ui.delivery.pending_inputs.pending().len(), 1);
        cancellation.cancel();
        ui.observe_cancellation(&cancellation);
        assert_eq!(ui.delivery.pending_inputs.pending().len(), 1);
        run.await
    };
    assert!(matches!(result, Err(TurnError::Cancelled)));
    drain_with_duplicate_receipts(&mut ui, &mut events);
    assert!(ui.delivery.pending_inputs.pending().is_empty());
    ui.finish_turn(result);
    assert_eq!(ui.input.text, "later queue\ndraft");
    assert!(ui.delivery.scheduled_starts.is_empty());
    assert!(
        ui.next_queued_start().is_none(),
        "receipted input must not start another Turn"
    );
    assert_eq!(
        ui.conversation
            .messages
            .iter()
            .filter(|message| message.source == "You\nrecorded before cancellation")
            .count(),
        1
    );
}
