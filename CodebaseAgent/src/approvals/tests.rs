use super::*;
use futures::FutureExt;
use serde_json::json;

fn identity(call_id: u64) -> Identity {
    Identity {
        thread_id: "thread".into(),
        session_id: "session".into(),
        turn: 1,
        step: 1,
        call_id,
    }
}

fn action(command: &str) -> Action {
    Action::new(
        "run_command",
        json!({"command": command, "cwd": "/repo"}),
        Some("test request".into()),
        true,
    )
}

#[tokio::test]
async fn manual_approval_is_pending_then_consumable_exactly_once() {
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 2);
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    let requested = action("build");
    let mut waiting =
        Box::pin(session.authorize(identity(1), requested.clone(), true, &cancellation));
    assert!(waiting.as_mut().now_or_never().is_none());
    let pending = broker.pending();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].action, requested);
    broker
        .respond(pending[0].request_id, Decision::Approved)
        .unwrap();
    let mut token = waiting.await.unwrap();
    assert_eq!(token.action(), &requested);
    assert_eq!(token.identity(), &identity(1));
    assert!(!token.receipt().start_admitted);
    assert_eq!(token.receipt().source, ApprovalSource::User);
    assert_eq!(token.commit_start(), Ok(()));
    assert!(token.receipt().start_admitted);
    assert_eq!(token.commit_start(), Err(ApprovalError::AlreadyConsumed));
    assert_eq!(
        broker.respond(pending[0].request_id, Decision::Approved),
        Err(ApprovalError::UnknownRequest)
    );
}

#[tokio::test]
async fn allow_and_full_access_tokens_are_invalidated_before_start() {
    for (mode, needs_approval) in [(ApprovalMode::Ask, false), (ApprovalMode::FullAccess, true)] {
        let broker = ApprovalBroker::new(mode, 1);
        let session = broker.session("thread", "session");
        let cancellation = TurnCancellation::new();
        let mut token = session
            .authorize(identity(1), action("build"), needs_approval, &cancellation)
            .await
            .unwrap();
        broker.set_mode(ApprovalMode::Ask).unwrap();
        assert_eq!(token.commit_start(), Err(ApprovalError::Stale));
        assert!(broker.pending().is_empty());
    }
}

#[tokio::test]
async fn pending_capacity_drop_and_cancel_do_not_leave_requests() {
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 1);
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    let mut waiting =
        Box::pin(session.authorize(identity(1), action("build"), true, &cancellation));
    assert!(waiting.as_mut().now_or_never().is_none());
    let id = broker.pending()[0].request_id;
    assert!(matches!(
        session
            .authorize(identity(2), action("other"), true, &cancellation)
            .await,
        Err(ApprovalError::QueueFull)
    ));
    drop(waiting);
    assert!(broker.pending().is_empty());
    assert_eq!(
        broker.respond(id, Decision::Approved),
        Err(ApprovalError::UnknownRequest)
    );
    let mut waiting =
        Box::pin(session.authorize(identity(3), action("other"), true, &cancellation));
    assert!(waiting.as_mut().now_or_never().is_none());
    cancellation.cancel();
    assert!(matches!(waiting.await, Err(ApprovalError::Cancelled)));
    assert!(broker.pending().is_empty());
}

#[tokio::test]
async fn switch_invalidates_waiting_and_approved_but_not_started() {
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 1);
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    let mut waiting =
        Box::pin(session.authorize(identity(1), action("build"), true, &cancellation));
    assert!(waiting.as_mut().now_or_never().is_none());
    broker.set_mode(ApprovalMode::FullAccess).unwrap();
    assert!(matches!(waiting.await, Err(ApprovalError::Stale)));
    broker.set_mode(ApprovalMode::Ask).unwrap();
    let mut waiting =
        Box::pin(session.authorize(identity(2), action("build"), true, &cancellation));
    assert!(waiting.as_mut().now_or_never().is_none());
    broker
        .respond(broker.pending()[0].request_id, Decision::Approved)
        .unwrap();
    let mut token = waiting.await.unwrap();
    broker.invalidate();
    assert_eq!(token.commit_start(), Err(ApprovalError::Stale));
}

#[tokio::test]
async fn session_cache_matches_action_not_call_and_never_crosses_sessions() {
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 3);
    let session = broker.session("thread", "session");
    let child = broker.session("child", "child-session");
    let cancellation = TurnCancellation::new();
    let mut waiting =
        Box::pin(session.authorize(identity(1), action("build"), true, &cancellation));
    assert!(waiting.as_mut().now_or_never().is_none());
    broker
        .respond(broker.pending()[0].request_id, Decision::ApprovedForSession)
        .unwrap();
    waiting.await.unwrap().commit_start().unwrap();
    let mut cached = session
        .authorize(identity(2), action("build"), true, &cancellation)
        .await
        .unwrap();
    assert_eq!(cached.decision(), &Decision::ApprovedForSession);
    cached.commit_start().unwrap();
    let child_id = Identity {
        thread_id: "child".into(),
        session_id: "child-session".into(),
        ..identity(3)
    };
    let mut child_waiting =
        Box::pin(child.authorize(child_id, action("build"), true, &cancellation));
    assert!(child_waiting.as_mut().now_or_never().is_none());
    drop(child_waiting);
    let mut changed =
        Box::pin(session.authorize(identity(4), action("different"), true, &cancellation));
    assert!(changed.as_mut().now_or_never().is_none());
    drop(changed);
    broker.invalidate();
    let mut reset = Box::pin(session.authorize(identity(5), action("build"), true, &cancellation));
    assert!(reset.as_mut().now_or_never().is_none());
}

struct FixedReviewer(Decision);
impl ApprovalReviewer for FixedReviewer {
    fn review<'a>(
        &'a self,
        _: &'a ApprovalRequest,
        _: &'a TurnCancellation,
    ) -> BoxFuture<'a, Decision> {
        Box::pin(async { self.0.clone() })
    }
}

#[tokio::test]
async fn automatic_decisions_and_missing_reviewer_fail_closed() {
    let broker = ApprovalBroker::new(ApprovalMode::Auto, 1);
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    assert!(matches!(
        session
            .authorize(identity(1), action("build"), true, &cancellation)
            .await,
        Err(ApprovalError::ReviewFailed)
    ));
    for (decision, error) in [
        (Decision::Denied, ApprovalError::Denied),
        (Decision::Abort, ApprovalError::Abort),
        (Decision::TimedOut, ApprovalError::TimedOut),
        (Decision::ReviewFailed, ApprovalError::ReviewFailed),
    ] {
        broker.set_reviewer(Some(Arc::new(FixedReviewer(decision))));
        assert!(
            matches!(session.authorize(identity(2), action("build"), true, &cancellation).await, Err(actual) if actual == error)
        );
    }
    broker.set_reviewer(Some(Arc::new(FixedReviewer(Decision::Approved))));
    session
        .authorize(identity(3), action("build"), true, &cancellation)
        .await
        .unwrap()
        .commit_start()
        .unwrap();
    assert!(broker.pending().is_empty());
}

#[tokio::test]
async fn session_close_and_cancellation_reject_prepared_tokens() {
    let broker = ApprovalBroker::new(ApprovalMode::FullAccess, 1);
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    let mut token = session
        .authorize(identity(1), action("build"), false, &cancellation)
        .await
        .unwrap();
    cancellation.cancel();
    assert_eq!(token.commit_start(), Err(ApprovalError::Cancelled));
    let cancellation = TurnCancellation::new();
    let mut token = session
        .authorize(identity(2), action("build"), false, &cancellation)
        .await
        .unwrap();
    session.close();
    assert_eq!(token.commit_start(), Err(ApprovalError::SessionClosed));
}

struct WaitingReviewer;
impl ApprovalReviewer for WaitingReviewer {
    fn review<'a>(
        &'a self,
        _: &'a ApprovalRequest,
        cancellation: &'a TurnCancellation,
    ) -> BoxFuture<'a, Decision> {
        Box::pin(async move {
            cancellation.cancelled().await;
            Decision::Abort
        })
    }
}

#[tokio::test]
async fn automatic_wait_is_bounded_read_only_to_ui_and_cancelable() {
    let broker = ApprovalBroker::new(ApprovalMode::Auto, 1);
    broker.set_reviewer(Some(Arc::new(WaitingReviewer)));
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    let mut waiting =
        Box::pin(session.authorize(identity(1), action("build"), true, &cancellation));
    assert!(waiting.as_mut().now_or_never().is_none());
    let request = broker.pending()[0].clone();
    assert_eq!(
        broker.respond(request.request_id, Decision::Approved),
        Err(ApprovalError::WrongReviewer)
    );
    broker.cancel_request(request.request_id).unwrap();
    assert!(cancellation.is_cancelled());
    assert!(matches!(waiting.await, Err(ApprovalError::Cancelled)));
    assert!(broker.pending().is_empty());
}

#[tokio::test]
async fn policy_update_cancels_auto_review_without_applying_its_result() {
    let broker = ApprovalBroker::new(ApprovalMode::Auto, 1);
    broker.set_reviewer(Some(Arc::new(WaitingReviewer)));
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    let mut waiting =
        Box::pin(session.authorize(identity(1), action("build"), true, &cancellation));
    assert!(waiting.as_mut().now_or_never().is_none());
    broker.set_mode(ApprovalMode::Ask).unwrap();
    assert!(matches!(waiting.await, Err(ApprovalError::Stale)));
    assert!(broker.pending().is_empty());
}

#[tokio::test]
async fn foreign_identity_never_creates_a_request() {
    let broker = ApprovalBroker::new(ApprovalMode::FullAccess, 1);
    let session = broker.session("other", "other-session");
    let cancellation = TurnCancellation::new();
    assert!(matches!(
        session
            .authorize(identity(1), action("build"), true, &cancellation)
            .await,
        Err(ApprovalError::IdentityMismatch)
    ));
    assert!(broker.pending().is_empty());
}

#[tokio::test]
async fn explicit_input_budget_fallback_preserves_action_and_requires_human_response() {
    let broker = ApprovalBroker::new(ApprovalMode::Auto, 1);
    broker.set_reviewer(Some(Arc::new(FixedReviewer(Decision::FallbackToUser))));
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    let requested = action("build").with_context("User requested a build.");
    let mut waiting =
        Box::pin(session.authorize(identity(1), requested.clone(), true, &cancellation));
    assert!(waiting.as_mut().now_or_never().is_none());
    let pending = broker.pending()[0].clone();
    assert_eq!(pending.mode, ApprovalMode::Ask);
    assert_eq!(pending.action, requested);
    broker
        .respond(pending.request_id, Decision::Approved)
        .unwrap();
    let mut token = waiting.await.unwrap();
    assert_eq!(token.mode(), ApprovalMode::Auto);
    assert_eq!(token.receipt().source, ApprovalSource::User);
    assert_eq!(token.action(), &requested);
    token.commit_start().unwrap();
}

#[tokio::test]
async fn cancelled_waiter_releases_capacity_before_it_is_polled_again() {
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 1);
    let session = broker.session("thread", "session");
    let first_cancel = TurnCancellation::new();
    let mut first = Box::pin(session.authorize(identity(1), action("first"), true, &first_cancel));
    assert!(first.as_mut().now_or_never().is_none());
    first_cancel.cancel();
    let second_cancel = TurnCancellation::new();
    let mut second =
        Box::pin(session.authorize(identity(2), action("second"), true, &second_cancel));
    assert!(second.as_mut().now_or_never().is_none());
    assert_eq!(broker.pending()[0].identity.call_id, 2);
    assert!(matches!(first.await, Err(ApprovalError::Cancelled)));
}

#[tokio::test]
async fn full_cache_preserves_existing_grants_and_approves_new_actions_only_once() {
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 1);
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    for call in 0..=MAX_SESSION_APPROVALS {
        let mut waiting = Box::pin(session.authorize(
            identity(call as u64),
            action(&format!("build-{call}")),
            true,
            &cancellation,
        ));
        assert!(waiting.as_mut().now_or_never().is_none());
        broker
            .respond(broker.pending()[0].request_id, Decision::ApprovedForSession)
            .unwrap();
        let mut token = waiting.await.unwrap();
        token.commit_start().unwrap();
        assert_eq!(
            token.decision(),
            if call == MAX_SESSION_APPROVALS {
                &Decision::Approved
            } else {
                &Decision::ApprovedForSession
            }
        );
    }
    session
        .authorize(identity(100), action("build-0"), true, &cancellation)
        .await
        .unwrap()
        .commit_start()
        .unwrap();
    let last_action = action(&format!("build-{MAX_SESSION_APPROVALS}"));
    let mut waiting = Box::pin(session.authorize(identity(101), last_action, true, &cancellation));
    assert!(waiting.as_mut().now_or_never().is_none());
    assert_eq!(broker.pending().len(), 1);
}

#[tokio::test]
async fn cache_canonicalizes_arguments_but_ignores_conversation_evidence() {
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 1);
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    let first = Action::new(
        "run_command",
        serde_json::from_str(r#"{"command":"build","cwd":"/repo"}"#).unwrap(),
        Some("first reason".into()),
        true,
    )
    .with_context("first conversation");
    let mut waiting = Box::pin(session.authorize(identity(1), first, true, &cancellation));
    assert!(waiting.as_mut().now_or_never().is_none());
    broker
        .respond(broker.pending()[0].request_id, Decision::ApprovedForSession)
        .unwrap();
    waiting.await.unwrap().commit_start().unwrap();
    let next = Action::new(
        "run_command",
        serde_json::from_str(r#"{"cwd":"/repo","command":"build"}"#).unwrap(),
        Some("new explanation".into()),
        true,
    )
    .with_context("later conversation");
    let token = session
        .authorize(identity(2), next, true, &cancellation)
        .await
        .unwrap();
    assert_eq!(token.receipt().source, ApprovalSource::SessionCache);
    assert!(broker.pending().is_empty());
}

struct ExplainedDenial;
impl ApprovalReviewer for ExplainedDenial {
    fn review<'a>(
        &'a self,
        _: &'a ApprovalRequest,
        _: &'a TurnCancellation,
    ) -> BoxFuture<'a, Decision> {
        Box::pin(async { Decision::Denied })
    }

    fn receipt(&self, _: u64) -> Option<Receipt> {
        Some(
            Receipt::new(ApprovalMode::Auto, 0, Decision::Denied).with_review(
                Some(model_reviewer::Risk::High),
                Some(model_reviewer::UserAuthorization::Low),
                "The destructive operation is outside the user's authorization.",
            ),
        )
    }
}

#[tokio::test]
async fn automatic_denial_retains_bounded_identity_scoped_evidence() {
    let broker = ApprovalBroker::new(ApprovalMode::Auto, 1);
    broker.set_reviewer(Some(Arc::new(ExplainedDenial)));
    let session = broker.session("thread", "session");
    let child = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    for call in 0..=MAX_RECENT_FAILURES {
        assert!(matches!(
            session
                .authorize(identity(call as u64), action("delete"), true, &cancellation)
                .await,
            Err(ApprovalError::Denied)
        ));
    }
    assert!(session.receipt_for(&identity(0)).is_none());
    let last_id = identity(MAX_RECENT_FAILURES as u64);
    let receipt = session.receipt_for(&last_id).unwrap();
    assert_eq!(receipt.version, broker.mode_snapshot().1);
    assert_eq!(receipt.source, ApprovalSource::Automatic);
    assert_eq!(receipt.decision, Some(Decision::Denied));
    assert_eq!(receipt.risk, Some(model_reviewer::Risk::High));
    assert!(
        receipt
            .rationale
            .as_ref()
            .unwrap()
            .contains("outside the user's authorization")
    );
    assert!(!receipt.start_admitted);
    assert!(child.receipt_for(&last_id).is_none());
    let mut wrong = last_id;
    wrong.step += 1;
    assert!(session.receipt_for(&wrong).is_none());
}
