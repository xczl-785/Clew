//! Real command lane + broker + runtime, no provider or filesystem side effects.
use super::*;

#[tokio::test]
async fn actual_tool_lifecycle_preserves_arguments_review_receipt_and_completion() {
    for allow in [false, true] {
        let (transport, mut client) = Peer::pair();
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let starts = Arc::new(AtomicUsize::new(0));
        let port = SessionPort::new(approval_agent(&broker, starts.clone(), false));
        let host = tokio::spawn(server::serve(transport, Some(port), || async {
            Err("unexpected")
        }));
        client
            .ask(Command::Hello { version: VERSION })
            .await
            .unwrap();
        client
            .ask(Command::Start {
                browser_control: false,
                skills: vec![],
                input_id: "activity".into(),
                text: "fixture".into(),
            })
            .await
            .unwrap();
        let mut facts = Vec::new();
        let mut request = None;
        while request.is_none() || !facts.iter().any(|e: &Value| e["type"] == "tool_review") {
            match client.next().await {
                Frame::Approval { request: r } => request = Some(r),
                Frame::Event { event, .. } => facts.push(event),
                _ => {}
            }
        }
        assert_eq!(starts.load(Ordering::SeqCst), 0);
        let invocation = facts
            .iter()
            .find(|e| e["type"] == "tool_invocation")
            .unwrap();
        assert_eq!(invocation["arguments"], "{}");
        assert_eq!(invocation["arguments_truncated"], false);
        let review = facts.iter().find(|e| e["type"] == "tool_review").unwrap();
        assert_eq!(review["mode"], "ask");
        assert_eq!(review["thread"], "thread");
        assert!(review.get("arguments").is_none());
        assert_eq!(
            client
                .ask(Command::ChildrenView {
                    parent: "thread".into(),
                    child: None,
                    before: None
                })
                .await
                .unwrap_err(),
            "collaboration_unavailable"
        );
        client
            .ask(Command::Approval {
                request_id: request.unwrap()["request_id"].as_u64().unwrap(),
                decision: if allow {
                    wire::HumanDecision::Once
                } else {
                    wire::HumanDecision::Deny
                },
            })
            .await
            .unwrap();
        loop {
            if let Frame::Event { event, .. } = client.next().await {
                let terminal = event["type"] == "turn_result";
                facts.push(event);
                if terminal {
                    break;
                }
            }
        }
        let output = facts.iter().find(|e| e["type"] == "tool_output").unwrap();
        assert_eq!(output["approval"]["source"], "user");
        assert_eq!(output["approval"]["start_admitted"], allow);
        assert_eq!(output["is_error"], !allow);
        assert_eq!(starts.load(Ordering::SeqCst), usize::from(allow));
        assert_eq!(facts.iter().any(|e| e["type"] == "tool_started"), allow);
        assert!(facts.last().unwrap()["elapsed_ms"].as_u64().is_some());
        uh_shutdown(&mut client).await;
        time(host).await.unwrap().unwrap();
    }
}
