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
async fn forced_ask_is_human_even_in_auto_non_cacheable_and_refuses_full_access() {
    for mode in [ApprovalMode::Auto, ApprovalMode::Ask] {
        let broker = ApprovalBroker::new(mode, 1);
        let session = broker.session("thread", "session");
        let cancellation = TurnCancellation::new();
        let mut first = Box::pin(session.authorize(
            identity(1),
            action("external operation"),
            AdmissionDecision::ForceAsk,
            &cancellation,
        ));
        assert!(first.as_mut().now_or_never().is_none());
        let pending = broker.pending().pop().expect("real user request");
        assert_eq!(pending.mode, ApprovalMode::Ask);
        assert!(pending.forced_ask);
        broker
            .respond(pending.request_id, Decision::ApprovedForSession)
            .unwrap();
        let mut authorization = first.await.unwrap();
        assert!(authorization.is_forced_ask());
        assert_eq!(authorization.decision(), &Decision::Approved);
        authorization.commit_start().unwrap();

        let mut repeated = Box::pin(session.authorize(
            identity(2),
            action("external operation"),
            AdmissionDecision::ForceAsk,
            &cancellation,
        ));
        assert!(
            repeated.as_mut().now_or_never().is_none(),
            "forced Ask cannot use a cached grant"
        );
        broker
            .respond(broker.pending()[0].request_id, Decision::Denied)
            .unwrap();
        assert!(matches!(repeated.await, Err(ApprovalError::Denied)));
        assert_eq!(
            broker.mode_snapshot().0,
            mode,
            "the global setting was not changed"
        );
    }

    let broker = ApprovalBroker::new(ApprovalMode::FullAccess, 1);
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    assert!(matches!(
        session
            .authorize(
                identity(1),
                action("external operation"),
                AdmissionDecision::ForceAsk,
                &cancellation
            )
            .await,
        Err(ApprovalError::Forbidden),
    ));
    let observed = session.rejection_for(&identity(1)).unwrap();
    let failure =
        crate::tools::approval_failure_for_model(ApprovalError::Forbidden, Some(&observed));
    let result: serde_json::Value = serde_json::from_str(failure.content()).unwrap();
    assert_eq!(result["started"], false);
    assert_eq!(result["error"]["source"], "policy_deny");
    assert_eq!(result["error"]["approval_requirement"], "explicit_human");
    assert!(
        result["error"]["message"]
            .as_str()
            .unwrap()
            .contains("explicit human approval")
    );
    assert!(!failure.content().contains("external operation"));
    assert!(broker.pending().is_empty());
}

#[tokio::test]
async fn admission_forbidden_precedes_all_modes_without_pending_or_token() {
    for mode in [
        ApprovalMode::Ask,
        ApprovalMode::Auto,
        ApprovalMode::FullAccess,
    ] {
        let broker = ApprovalBroker::new(mode, 1);
        let session = broker.session("thread", "session");
        let cancellation = TurnCancellation::new();
        let result = session
            .authorize(
                identity(1),
                action("blocked"),
                AdmissionDecision::Forbidden {
                    reason: "command policy forbids this action".into(),
                },
                &cancellation,
            )
            .now_or_never();
        assert!(
            matches!(result, Some(Err(ApprovalError::Forbidden))),
            "{mode:?}"
        );
        assert!(broker.pending().is_empty(), "{mode:?}");
    }
}

#[tokio::test]
async fn admission_forbidden_cannot_be_overridden_by_existing_session_grant() {
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 1);
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    let mut waiting = Box::pin(session.authorize(
        identity(1),
        action("same command"),
        AdmissionDecision::NeedsApproval,
        &cancellation,
    ));
    assert!(waiting.as_mut().now_or_never().is_none());
    broker
        .respond(broker.pending()[0].request_id, Decision::ApprovedForSession)
        .unwrap();
    waiting.await.unwrap().commit_start().unwrap();

    let mut cached = session
        .authorize(
            identity(2),
            action("same command"),
            AdmissionDecision::NeedsApproval,
            &cancellation,
        )
        .now_or_never()
        .expect("the original action must actually have a session grant")
        .unwrap();
    assert_eq!(cached.receipt().source, ApprovalSource::SessionCache);
    cached.commit_start().unwrap();

    let result = session
        .authorize(
            identity(3),
            action("same command"),
            AdmissionDecision::Forbidden {
                reason: "policy denial overrides prior approval".into(),
            },
            &cancellation,
        )
        .now_or_never();
    assert!(matches!(result, Some(Err(ApprovalError::Forbidden))));
    assert!(broker.pending().is_empty());
    let receipt = session.receipt_for(&identity(3)).unwrap();
    assert_eq!(receipt.source, ApprovalSource::PolicyDeny);
    assert!(!receipt.start_admitted);
}

#[tokio::test]
async fn admission_allow_in_auto_does_not_call_reviewer() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct CountingReviewer(Arc<AtomicUsize>);
    impl ApprovalReviewer for CountingReviewer {
        fn review<'a>(
            &'a self,
            _: &'a ApprovalRequest,
            _: &'a TurnCancellation,
        ) -> BoxFuture<'a, Decision> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Decision::Denied })
        }
    }

    let broker = ApprovalBroker::new(ApprovalMode::Auto, 1);
    let calls = Arc::new(AtomicUsize::new(0));
    broker.set_reviewer(Some(Arc::new(CountingReviewer(calls.clone()))));
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    let original = action("ordinary unknown executable");
    let mut token = session
        .authorize(
            identity(1),
            original.clone(),
            AdmissionDecision::Allow,
            &cancellation,
        )
        .now_or_never()
        .expect("policy allow must not wait for review")
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert!(broker.pending().is_empty());
    assert_eq!(token.action(), &original);
    assert_eq!(token.receipt().source, ApprovalSource::PolicyAllow);
    assert!(!token.receipt().start_admitted);
    token.commit_start().unwrap();
    assert!(token.receipt().start_admitted);
}

#[tokio::test]
async fn admission_forbidden_receipt_is_policy_owned_bounded_and_not_started() {
    let broker = ApprovalBroker::new(ApprovalMode::Auto, 1);
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    let reason = "政策拒绝".repeat(1024);
    let result = session
        .authorize(
            identity(7),
            action("ACTION_BODY_MUST_NOT_BE_COPIED"),
            AdmissionDecision::Forbidden {
                reason: reason.clone(),
            },
            &cancellation,
        )
        .now_or_never();
    assert!(matches!(result, Some(Err(ApprovalError::Forbidden))));
    let receipt = session.receipt_for(&identity(7)).unwrap();
    assert_eq!(receipt.mode, ApprovalMode::Auto);
    assert_eq!(receipt.version, broker.mode_snapshot().1);
    assert_eq!(receipt.source, ApprovalSource::PolicyDeny);
    assert_eq!(receipt.failure, Some(ApprovalError::Forbidden));
    assert_eq!(receipt.decision, None);
    assert!(!receipt.start_admitted);
    let explanation = receipt.rationale.as_ref().unwrap();
    assert!(!explanation.is_empty());
    assert!(explanation.len() <= receipt::MAX_RATIONALE_BYTES);
    assert!(reason.starts_with(explanation));
    assert!(receipt.is_valid());
    let persisted = serde_json::to_value(&receipt).unwrap();
    assert!(
        !persisted
            .to_string()
            .contains("ACTION_BODY_MUST_NOT_BE_COPIED")
    );
    assert!(persisted.get("action").is_none());
    assert!(persisted.get("token").is_none());
    assert_eq!(
        serde_json::from_value::<Receipt>(persisted).unwrap(),
        receipt
    );
}

#[tokio::test]
async fn admission_prepared_under_old_policy_is_stale_before_any_decision() {
    for admission in [
        AdmissionDecision::Allow,
        AdmissionDecision::NeedsApproval,
        AdmissionDecision::Forbidden {
            reason: "dangerous under the previous Full Access policy".into(),
        },
    ] {
        let broker = ApprovalBroker::new(ApprovalMode::FullAccess, 1);
        let session = broker.session("thread", "session");
        let cancellation = TurnCancellation::new();
        let (_, version) = broker.mode_snapshot();
        let original = action("same original command").with_policy_version(version);
        broker.set_mode(ApprovalMode::Ask).unwrap();

        let result = session
            .authorize(identity(1), original, admission, &cancellation)
            .now_or_never();
        assert!(matches!(result, Some(Err(ApprovalError::Stale))));
        assert!(broker.pending().is_empty());
        assert!(session.receipt_for(&identity(1)).is_none());
    }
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
    ] {
        broker.set_reviewer(Some(Arc::new(FixedReviewer(decision))));
        assert!(
            matches!(session.authorize(identity(2), action("build"), true, &cancellation).await, Err(actual) if actual == error)
        );
    }
    for decision in [Decision::TimedOut, Decision::ReviewFailed] {
        broker.set_reviewer(Some(Arc::new(FixedReviewer(decision))));
        let mut waiting =
            Box::pin(session.authorize(identity(2), action("build"), true, &cancellation));
        assert!(waiting.as_mut().now_or_never().is_none());
        let pending = broker.pending()[0].clone();
        assert_eq!(pending.mode, ApprovalMode::Ask);
        broker
            .respond(pending.request_id, Decision::Denied)
            .unwrap();
        assert!(matches!(waiting.await, Err(ApprovalError::Denied)));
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

#[tokio::test]
async fn cache_cannot_transfer_an_mcp_grant_to_a_replacement_binding() {
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 1);
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    let action = |binding: &str| {
        Action::new("mcp__fixture__write", json!({"value":1}), None, false)
            .with_mcp_binding(binding.to_owned())
    };
    let mut first = Box::pin(session.authorize(identity(1), action("first"), true, &cancellation));
    assert!(first.as_mut().now_or_never().is_none());
    broker
        .respond(broker.pending()[0].request_id, Decision::ApprovedForSession)
        .unwrap();
    first.await.unwrap().commit_start().unwrap();
    let cached = session
        .authorize(identity(2), action("first"), true, &cancellation)
        .now_or_never()
        .unwrap()
        .unwrap();
    assert_eq!(cached.receipt().source, ApprovalSource::SessionCache);
    let mut replacement =
        Box::pin(session.authorize(identity(3), action("replacement"), true, &cancellation));
    assert!(replacement.as_mut().now_or_never().is_none());
    broker
        .respond(broker.pending()[0].request_id, Decision::Denied)
        .unwrap();
    assert!(matches!(replacement.await, Err(ApprovalError::Denied)));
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

#[tokio::test]
async fn explicit_policy_external_revocation_stales_start_and_never_reuses_old_cache() {
    let root = tempfile::tempdir().unwrap();
    let store = crate::execpolicy::PolicyStore::new(root.path());
    store.save_prefix(&["git".into(), "status".into()]).unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    broker.bind_policy_store(store.clone());
    let session = broker.session("thread", "session");
    let action = Action::new(
        "run_command",
        serde_json::json!({"command":"git status"}),
        None,
        false,
    )
    .with_explicit_policy(
        store.snapshot().revision,
        Some(vec!["git".into(), "status".into()]),
    );
    let identity = Identity {
        thread_id: "thread".into(),
        session_id: "session".into(),
        turn: 1,
        step: 1,
        call_id: 1,
    };
    let mut token = session
        .authorize(
            identity,
            action,
            AdmissionDecision::Allow,
            &TurnCancellation::new(),
        )
        .await
        .unwrap();
    let id = store.snapshot().rules[0].id.clone();
    // Simulate desktop-data or a second application instance, not broker.invalidate.
    store.set_enabled(&id, false).unwrap();
    assert_eq!(token.commit_start(), Err(ApprovalError::Stale));
}

#[tokio::test]
async fn persistent_approval_write_failure_preserves_pending_and_grants_nothing() {
    let root = tempfile::tempdir().unwrap();
    let store = crate::execpolicy::PolicyStore::new(root.path());
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    broker.bind_policy_store(store.clone());
    let session = broker.session("thread", "session");
    let action = Action::new(
        "run_command",
        serde_json::json!({"command":"git status --short"}),
        None,
        false,
    )
    .with_explicit_policy(
        store.snapshot().revision,
        Some(vec!["git".into(), "status".into()]),
    );
    let identity = Identity {
        thread_id: "thread".into(),
        session_id: "session".into(),
        turn: 1,
        step: 1,
        call_id: 1,
    };
    let task = tokio::spawn(async move {
        session
            .authorize(
                identity,
                action,
                AdmissionDecision::NeedsApproval,
                &TurnCancellation::new(),
            )
            .await
    });
    let pending = tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            if let Some(p) = broker.pending().into_iter().next() {
                break p;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.path().join(".lock"))
        .unwrap();
    lock.try_lock().unwrap();
    assert!(matches!(
        broker.respond_persistent(pending.request_id),
        Err(ApprovalError::RuleWriteFailed { .. })
    ));
    assert_eq!(broker.pending().len(), 1);
    assert!(!root.path().join("default.rules").exists());
    drop(lock);
    // Deterministically interleave a second application's successful write
    // after the prefix is saved and before the approval reads its revision.
    assert_eq!(
        broker.respond_persistent_with_save(pending.request_id, |store, prefix| {
            store.save_prefix(prefix)?;
            let external = store.read_file("external.rules")?;
            store.save_file(
                "external.rules",
                &external.revision,
                r#"prefix_rule(pattern=["git", "status"], decision="forbidden")"#,
            )
        }),
        Err(ApprovalError::Forbidden)
    );
    assert_eq!(broker.pending().len(), 1);
    assert!(!task.is_finished());
    assert!(
        !broker
            .shared
            .state
            .lock()
            .unwrap()
            .persistent_revisions
            .contains_key(&pending.request_id)
    );
    // The requested allow was saved, but it cannot override the intervening
    // forbidden. The user may repair the source and retry the same dialog.
    assert_eq!(store.snapshot().rules.len(), 2);
    let external = store.read_file("external.rules").unwrap();
    store
        .save_file("external.rules", &external.revision, "")
        .unwrap();
    broker.respond_persistent(pending.request_id).unwrap();
    let mut token = task.await.unwrap().unwrap();
    token.commit_start().unwrap();
    assert_eq!(store.snapshot().rules.len(), 1);
}

#[tokio::test]
async fn explicit_prompt_and_forbidden_respect_ask_auto_and_full_never() {
    for mode in [
        ApprovalMode::Ask,
        ApprovalMode::Auto,
        ApprovalMode::FullAccess,
    ] {
        let broker = ApprovalBroker::new(mode, 8);
        let session = broker.session("thread", "session");
        assert!(matches!(
            session
                .authorize(
                    identity(1),
                    action("git reset --hard"),
                    AdmissionDecision::Forbidden {
                        reason: "explicit forbidden".into()
                    },
                    &TurnCancellation::new()
                )
                .await,
            Err(ApprovalError::Forbidden)
        ));
        let waiting = tokio::spawn(async move {
            session
                .authorize(
                    identity(2),
                    action("git status"),
                    AdmissionDecision::ForceAsk,
                    &TurnCancellation::new(),
                )
                .await
        });
        if mode == ApprovalMode::FullAccess {
            assert!(matches!(
                waiting.await.unwrap(),
                Err(ApprovalError::Forbidden)
            ));
            assert!(broker.pending().is_empty());
        } else {
            let pending = tokio::time::timeout(std::time::Duration::from_secs(2), async {
                loop {
                    if let Some(p) = broker.pending().into_iter().next() {
                        break p;
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
            assert_eq!(pending.mode, ApprovalMode::Ask);
            assert!(pending.forced_ask);
            broker
                .respond(pending.request_id, Decision::Approved)
                .unwrap();
            waiting.await.unwrap().unwrap().commit_start().unwrap();
        }
    }
}

#[tokio::test]
async fn command_rule_management_keeps_unrelated_patch_approval_alive() {
    let root = tempfile::tempdir().unwrap();
    let store = crate::execpolicy::PolicyStore::new(root.path());
    store.save_prefix(&["git".into(), "status".into()]).unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    broker.bind_policy_store(store.clone());
    let command_session = broker.session("thread", "session");
    let patch_session = command_session.clone();
    let command = action("git status").with_explicit_policy(store.snapshot().revision, None);
    let command_task = tokio::spawn(async move {
        command_session
            .authorize(
                identity(30),
                command,
                AdmissionDecision::NeedsApproval,
                &TurnCancellation::new(),
            )
            .await
    });
    let patch_task = tokio::spawn(async move {
        patch_session
            .authorize(
                identity(31),
                Action::new("apply_patch", json!({"patch":"fixture"}), None, true),
                AdmissionDecision::NeedsApproval,
                &TurnCancellation::new(),
            )
            .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while broker.pending().len() != 2 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let version = broker.mode_snapshot().1;
    broker
        .set_rule_enabled(&store.snapshot().rules[0].id, false)
        .unwrap();
    assert_eq!(broker.mode_snapshot().1, version);
    assert!(matches!(
        command_task.await.unwrap(),
        Err(ApprovalError::Stale)
    ));
    let patch = broker.pending();
    assert_eq!(patch.len(), 1);
    assert_eq!(patch[0].action.tool_name(), "apply_patch");
    broker
        .respond(patch[0].request_id, Decision::ApprovedForSession)
        .unwrap();
    patch_task.await.unwrap().unwrap().commit_start().unwrap();
}

#[test]
fn broker_policy_io_does_not_hold_global_state_and_poison_is_recoverable() {
    let root = tempfile::tempdir().unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    broker.bind_policy_store(crate::execpolicy::PolicyStore::new(root.path()));
    broker
        .edit_policy(|store| {
            assert!(broker.shared.state.try_lock().is_ok());
            assert_eq!(broker.mode_snapshot().0, ApprovalMode::Ask);
            let snapshot = broker.policy_snapshot().unwrap();
            assert!(snapshot.rules.is_empty());
            store.save_prefix(&["git".into(), "status".into()])
        })
        .unwrap();
    assert_eq!(broker.policy_snapshot().unwrap().rules.len(), 1);
    let clone = broker.clone();
    assert!(
        std::thread::spawn(move || {
            let _state = clone.shared.state.lock().unwrap();
            panic!("fixture poison");
        })
        .join()
        .is_err()
    );
    assert_eq!(broker.mode_snapshot().0, ApprovalMode::Ask);
    let session = broker.session("thread", "after-poison");
    drop(session);
    broker.invalidate();
}

#[tokio::test]
async fn rule_revocation_serializes_with_start_but_not_unrelated_admission() {
    let root = tempfile::tempdir().unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    broker.bind_policy_store(crate::execpolicy::PolicyStore::new(root.path()));
    let session = broker.session("thread", "session");
    let cancellation = TurnCancellation::new();
    let mut command = session
        .authorize(
            identity(1),
            action("git status")
                .with_explicit_policy(broker.policy_snapshot().unwrap().revision, None),
            false,
            &cancellation,
        )
        .await
        .unwrap();
    let mut unrelated = session
        .authorize(
            identity(2),
            Action::new("apply_patch", json!({"patch":"fixture"}), None, false),
            false,
            &cancellation,
        )
        .await
        .unwrap();
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let clone = broker.clone();
    let edit = std::thread::spawn(move || {
        clone.edit_policy(|store| {
            assert!(clone.shared.state.try_lock().is_ok());
            entered_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            let file = store.read_file("default.rules")?;
            store.save_file(
                "default.rules",
                &file.revision,
                "prefix_rule(pattern=['git','status'], decision='forbidden')",
            )
        })
    });
    entered_rx.recv().unwrap();
    // A policy write cannot hold the global lock or stall patch admission.
    assert_eq!(broker.mode_snapshot().0, ApprovalMode::Ask);
    unrelated.commit_start().unwrap();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let start = std::thread::spawn(move || done_tx.send(command.commit_start()).unwrap());
    assert!(
        done_rx
            .recv_timeout(std::time::Duration::from_millis(20))
            .is_err()
    );
    release_tx.send(()).unwrap();
    edit.join().unwrap().unwrap();
    assert_eq!(done_rx.recv().unwrap(), Err(ApprovalError::Stale));
    start.join().unwrap();
}
