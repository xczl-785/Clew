//! Ordered lifecycle facts plus replaceable answer and cumulative process snapshots.
use clew::{ObservationDeliveryError, RunObservation, RunObserver, TraceEvent};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::{Stream, task::AtomicWaker};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;
#[derive(Default)]
struct PreviewState {
    scope: Option<clew::ContentScope>,
    latest: Option<RunObservation>,
    process_scope: Option<clew::ContentScope>,
    process_latest: Option<RunObservation>,
}
#[derive(Default)]
struct Mailbox {
    state: Mutex<PreviewState>,
    waker: AtomicWaker,
}
pub struct ChannelObserver {
    facts: UnboundedSender<RunObservation>,
    mailbox: Arc<Mailbox>,
}
pub struct ObservationReceiver {
    facts: UnboundedReceiver<RunObservation>,
    mailbox: Arc<Mailbox>,
    next_preview: tokio::time::Instant,
    timer: Option<Pin<Box<tokio::time::Sleep>>>,
}
pub fn observation_channel() -> (ChannelObserver, ObservationReceiver) {
    let (sender, receiver) = unbounded();
    let mailbox = Arc::new(Mailbox::default());
    (
        ChannelObserver {
            facts: sender,
            mailbox: mailbox.clone(),
        },
        ObservationReceiver {
            facts: receiver,
            mailbox,
            next_preview: tokio::time::Instant::now(),
            timer: None,
        },
    )
}
impl ChannelObserver {
    pub(super) fn hook_sink(&self) -> Arc<dyn Fn(clew::hooks::HookNotice) + Send + Sync> {
        let facts = self.facts.clone();
        Arc::new(move |notice| {
            let _ = facts.unbounded_send(RunObservation::HookNotice { notice });
        })
    }
}
impl RunObserver for ChannelObserver {
    fn observe(&mut self, event: &RunObservation) -> Result<(), ObservationDeliveryError> {
        let mut state = self.mailbox.state.lock().unwrap();
        match event {
            RunObservation::ProcessSnapshot { scope, .. } => {
                if state.process_scope.as_ref() == Some(scope) {
                    // A snapshot contains every process item in this attempt, so
                    // coalescing cannot drop an earlier message when another grows.
                    state.process_latest = Some(event.clone());
                    self.mailbox.waker.wake();
                }
                return Ok(());
            }
            RunObservation::ContentSnapshot { scope, .. } => {
                if state.scope.as_ref() == Some(scope) {
                    state.latest = Some(event.clone());
                    self.mailbox.waker.wake();
                }
                return Ok(());
            }
            RunObservation::ContentStarted(scope) => {
                state.latest = None;
                state.scope = Some(scope.clone());
                state.process_latest = None;
                state.process_scope = Some(scope.clone());
            }
            RunObservation::ContentWithdrawn(scope) if state.scope.as_ref() == Some(scope) => {
                state.latest = None;
                state.scope = None;
            }
            RunObservation::Trace(record)
                if state.scope.as_ref().is_some_and(|scope| {
                    scope.session_id == *record.session_id() && scope.turn_id == record.turn_id()
                }) =>
            {
                match record.event() {
                    TraceEvent::ModelRetryScheduled { .. }
                    | TraceEvent::ModelReturnedToolCalls { .. } => {
                        state.latest = None;
                        state.scope = None;
                    }
                    TraceEvent::ModelReturnedFinalAnswer
                    | TraceEvent::ModelFailed { .. }
                    | TraceEvent::TurnCompleted
                    | TraceEvent::TurnFailed { .. }
                    | TraceEvent::TurnCancelled => {
                        if let Some(snapshot) = state.latest.take() {
                            self.facts
                                .unbounded_send(snapshot)
                                .map_err(|_| ObservationDeliveryError)?;
                        }
                        state.scope = None;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        if let RunObservation::Trace(record) = event
            && state.process_scope.as_ref().is_some_and(|scope| {
                scope.session_id == *record.session_id() && scope.turn_id == record.turn_id()
            })
        {
            match record.event() {
                TraceEvent::ModelRetryScheduled { .. } => {
                    state.process_latest = None;
                    state.process_scope = None;
                }
                TraceEvent::ModelReturnedToolCalls { .. }
                | TraceEvent::ModelReturnedFinalAnswer
                | TraceEvent::ModelFailed { .. }
                | TraceEvent::TurnCompleted
                | TraceEvent::TurnFailed { .. }
                | TraceEvent::TurnCancelled => {
                    // In particular deliver the canonical mapping before the
                    // accepted-response fact and ensuing committed messages.
                    if let Some(snapshot) = state.process_latest.take() {
                        self.facts
                            .unbounded_send(snapshot)
                            .map_err(|_| ObservationDeliveryError)?;
                    }
                    state.process_scope = None;
                }
                _ => {}
            }
        }
        self.facts
            .unbounded_send(event.clone())
            .map_err(|_| ObservationDeliveryError)
    }
}
impl Stream for ObservationReceiver {
    type Item = RunObservation;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.mailbox.waker.register(cx.waker());
        // Producer enqueues lifecycle facts under this same lock. Hold it from
        // the facts check through snapshot removal: otherwise a new Started and
        // snapshot could race between those operations and arrive out of order.
        let mailbox = self.mailbox.clone();
        let mut state = mailbox.state.lock().unwrap();
        let facts = Pin::new(&mut self.facts).poll_next(cx);
        if matches!(facts, Poll::Ready(Some(_))) {
            return facts;
        }
        let pending = state.latest.is_some() || state.process_latest.is_some();
        if pending
            && tokio::time::Instant::now() < self.next_preview
            && !matches!(facts, Poll::Ready(None))
        {
            if self.timer.is_none() {
                self.timer = Some(Box::pin(tokio::time::sleep_until(self.next_preview)));
            }
            use std::future::Future;
            if self.timer.as_mut().unwrap().as_mut().poll(cx).is_pending() {
                return Poll::Pending;
            }
        }
        let snapshot = state.process_latest.take().or_else(|| state.latest.take());
        if let Some(snapshot) = snapshot {
            self.timer = None;
            self.next_preview = tokio::time::Instant::now() + Duration::from_millis(33);
            return Poll::Ready(Some(snapshot));
        }
        facts
    }
}

#[cfg(test)]
mod performance_tests {
    use super::*;
    use clew::{
        Agent, AgentLimits, Model, ModelError, ModelRequest, ModelResponse, ProviderCallId,
        ScriptedTool, SessionIdentity, ToolCallIntent, ToolResult,
    };
    use futures::{FutureExt, StreamExt};
    use std::collections::VecDeque;

    struct Replay(VecDeque<ModelResponse>);
    impl Model for Replay {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            Ok(self.0.pop_front().unwrap())
        }
    }
    struct Capture(Arc<Mutex<Vec<RunObservation>>>);
    impl RunObserver for Capture {
        fn observe(&mut self, e: &RunObservation) -> Result<(), ObservationDeliveryError> {
            self.0.lock().unwrap().push(e.clone());
            Ok(())
        }
    }
    #[tokio::test]
    #[ignore = "offline release target-platform paused-consumer queue measurement"]
    async fn a08_paused_observer_benchmark() {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let mut agent = Agent::with_tool_executor(
            Replay(VecDeque::from([
                ModelResponse::tool_call(ToolCallIntent::new(
                    ProviderCallId::new("p"),
                    "fixture",
                    "{}",
                )),
                ModelResponse::final_text("done"),
            ])),
            ScriptedTool::respond_with(ToolResult::success("output")),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("queue", "seed").unwrap(),
        )
        .with_run_observer(Capture(captured.clone()));
        agent
            .run_turn("seed actual observation types")
            .await
            .unwrap();
        let events = captured.lock().unwrap();
        let template = events
            .iter()
            .find(|e| matches!(e, RunObservation::ToolOutput { .. }))
            .unwrap()
            .clone();
        let scope = events
            .iter()
            .find_map(|e| match e {
                RunObservation::ContentStarted(s) => Some(s.clone()),
                _ => None,
            })
            .unwrap();
        for count in [1000, 10_000] {
            let (mut sender, mut receiver) = observation_channel();
            sender
                .observe(&RunObservation::ContentStarted(scope.clone()))
                .unwrap();
            assert!(receiver.next().await.is_some());
            let mut payload_bytes = 0usize;
            for index in 0..count {
                let mut event = template.clone();
                if let RunObservation::ToolOutput { content, .. } = &mut event {
                    *content = format!("{index:08}:{}", "x".repeat(4096));
                    payload_bytes += content.len();
                }
                sender.observe(&event).unwrap();
                // Thousands of previews still occupy one replaceable slot.
                sender
                    .observe(&RunObservation::ContentSnapshot {
                        scope: scope.clone(),
                        text: format!("latest-{index}"),
                    })
                    .unwrap();
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
            let queued = receiver.facts.size_hint().0;
            assert_eq!(queued, count);
            assert!(receiver.mailbox.state.lock().unwrap().latest.is_some());
            for index in 0..count {
                let Some(RunObservation::ToolOutput { content, .. }) = receiver.next().await else {
                    panic!("ordered reliable fact")
                };
                assert!(content.starts_with(&format!("{index:08}:")));
            }
            assert!(
                matches!(receiver.next().await,Some(RunObservation::ContentSnapshot{text,..}) if text==format!("latest-{}",count-1))
            );
            assert!(receiver.next().now_or_never().is_none());
            drop(receiver);
            assert!(
                sender.observe(&template).is_err(),
                "disconnected receiver is explicit observation failure"
            );
            println!(
                "{}",
                serde_json::json!({"probe":"A08","os":std::env::consts::OS,"arch":std::env::consts::ARCH,
                "reliable_queue_highwater":queued,"queued_text_bytes_lower_bound":payload_bytes,
                "replaceable_preview_slots":1,"pause_ms":250,"drained_in_order":count,
                "measurement":"real in-process observation channel; synthetic repeated tool facts, not end-to-end transport or RSS"})
            );
        }
    }
}
