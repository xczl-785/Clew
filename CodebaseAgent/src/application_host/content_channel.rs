//! Ordered lifecycle facts plus replaceable answer and cumulative process snapshots.
use codebase_agent::{ObservationDeliveryError, RunObservation, RunObserver, TraceEvent};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::{Stream, task::AtomicWaker};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;
#[derive(Default)]
struct PreviewState {
    scope: Option<codebase_agent::ContentScope>,
    latest: Option<RunObservation>,
    process_scope: Option<codebase_agent::ContentScope>,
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
