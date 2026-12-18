use clew::permissions::{NetworkPermission, PermissionSettings};
use clew::web::{
    PageInput, ParallelClient, SearchResult, SearchSource, SourceCompleteness, WebError,
    WebRetrieval,
};
use clew::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, Model, ModelError, ModelRequest,
    ModelResponse, ProviderCallId, RepositoryBinding, SessionIdentity, ToolCallIntent,
    ToolRegistry, TurnCancellation,
};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicU64, AtomicUsize, Ordering},
};

mod support;
use support::ScriptedModel;

const URL: &str = "https://example.test/public/page";
const PRIVATE_TO_CACHE: &str = "MIDDLE_TEXT_NEVER_RETURNED_TO_MODEL";

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "cba-web-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(root.join("repo")).unwrap();
        Self(root)
    }
    fn registry(&self, service: Arc<dyn WebRetrieval>, network: NetworkPermission) -> ToolRegistry {
        let repo = RepositoryBinding::new(self.0.join("repo")).unwrap();
        let permissions = PermissionSettings {
            network,
            ..Default::default()
        }
        .resolve(repo.root(), &[])
        .unwrap();
        ToolRegistry::new(repo)
            .with_permissions(permissions)
            .unwrap()
            .with_web_retrieval("integration-session", service)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Service {
    fetches: AtomicUsize,
    searches: AtomicUsize,
}
impl WebRetrieval for Service {
    fn search(&self, _: &str, _: &TurnCancellation) -> Result<SearchResult, WebError> {
        self.searches.fetch_add(1, Ordering::Relaxed);
        Ok(SearchResult {
            sources: vec![SearchSource {
                url: URL.into(),
                title: Some("Public page".into()),
                snippet: Some("A search lead, not the entire page".into()),
                published_at: None,
                acquired_at: None,
            }],
            warnings: vec![],
        })
    }
    fn fetch(&self, url: &str, _: &TurnCancellation) -> Result<PageInput, WebError> {
        self.fetches.fetch_add(1, Ordering::Relaxed);
        if url.ends_with("/missing") {
            return Err(WebError {
                code: "WebExtractionFailed",
                message: "The public page was not found".into(),
            });
        }
        Ok(PageInput {
            url: url.into(),
            title: Some("Public page".into()),
            text: format!(
                "START\r\n{}{}{}TAIL_MARKER\u{4e2d}\u{1f642}",
                "x".repeat(12_000),
                PRIVATE_TO_CACHE,
                "y".repeat(12_000)
            ),
            acquired_at: None,
            warnings: vec!["upstream completeness unspecified".into()],
            completeness: SourceCompleteness::Unknown,
        })
    }
}

async fn next_web_approval(
    broker: &clew::approvals::ApprovalBroker,
) -> clew::approvals::ApprovalRequest {
    loop {
        if let Some(request) = broker.pending().into_iter().next() {
            return request;
        }
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn default_shell_deny_does_not_replace_exact_search_approval() {
    use clew::approvals::{ApprovalBroker, ApprovalMode, Decision};
    let fixture = Fixture::new();
    let service = Arc::new(Service::default());
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    let tools = fixture
        .registry(service.clone(), NetworkPermission::Deny)
        .with_approvals(broker.session("web-approval", "session"));
    let model = ScriptedModel::from_responses([
        call("web_search", json!({"query":"first source"})),
        call("web_search", json!({"query":"second source"})),
        ModelResponse::final_text("done"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(4, 65_536).unwrap(),
        SessionIdentity::new("web-approval", "session").unwrap(),
    );
    let decisions = async {
        let denied = next_web_approval(&broker).await;
        assert_eq!(denied.action.tool_name(), "web_search");
        assert_eq!(denied.action.arguments()["query"], "first source");
        assert!(denied.action.permission_scope().unwrap().network);
        assert_eq!(service.searches.load(Ordering::Relaxed), 0);
        broker.respond(denied.request_id, Decision::Denied).unwrap();
        let allowed = next_web_approval(&broker).await;
        assert_ne!(allowed.request_id, denied.request_id);
        assert_eq!(allowed.action.arguments()["query"], "second source");
        assert!(allowed.action.permission_scope().unwrap().network);
        assert_eq!(service.searches.load(Ordering::Relaxed), 0);
        broker
            .respond(allowed.request_id, Decision::Approved)
            .unwrap();
        let repeated = next_web_approval(&broker).await;
        panic!(
            "unexpected extra approval for {}",
            repeated.action.tool_name()
        );
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::select! {
            _ = decisions => unreachable!(),
            result = agent.run_turn("Check two public references") => result.unwrap(),
        }
    })
    .await
    .expect("both identified network decisions must complete");
    let (model, _, history) = agent.into_parts();
    assert_eq!(
        last_output(&model.received_requests()[1])["error"]["code"],
        "ApprovalRejected"
    );
    assert_eq!(
        last_output(&model.received_requests()[2])["sources"][0]["url"],
        URL
    );
    assert_eq!(service.searches.load(Ordering::Relaxed), 1);
    assert_eq!(service.fetches.load(Ordering::Relaxed), 0);
    assert!(broker.pending().is_empty());
    assert_causal(history.entries());
}

#[tokio::test]
async fn malformed_web_calls_return_argument_errors_without_enqueuing_approval() {
    use clew::approvals::{ApprovalBroker, ApprovalMode};
    let fixture = Fixture::new();
    let service = Arc::new(Service::default());
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    let tools = fixture
        .registry(service.clone(), NetworkPermission::Deny)
        .with_approvals(broker.session("web-validation", "session"));
    let model = ScriptedModel::from_responses([
        call("web_open", json!({"url":URL,"doc_ref":"also-supplied"})),
        call("web_search", json!({"query":" \t "})),
        call("web_open", json!({"url":"file:///not-a-web-page"})),
        call("web_open", json!({"url":URL,"limit":0})),
        ModelResponse::final_text("Corrected malformed arguments"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(6, 65_536).unwrap(),
        SessionIdentity::new("web-validation", "session").unwrap(),
    );
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::select! {
            unexpected = next_web_approval(&broker) => panic!("invalid input enqueued an approval: {}", unexpected.action.tool_name()),
            result = agent.run_turn("Check a public note") => result.unwrap(),
        }
    })
    .await
    .expect("invalid calls must resolve without external work");
    let (model, _, history) = agent.into_parts();
    assert!(broker.pending().is_empty());
    assert_eq!(model.received_requests().len(), 5);
    for followup in &model.received_requests()[1..] {
        assert_eq!(last_output(followup)["error"]["code"], "InvalidArguments");
    }
    assert_eq!(service.fetches.load(Ordering::Relaxed), 0);
    assert_eq!(service.searches.load(Ordering::Relaxed), 0);
    assert_causal(history.entries());
}

#[tokio::test]
async fn cached_read_rejects_irrelevant_resource_requests_without_enqueuing_approval() {
    use clew::approvals::{ApprovalBroker, ApprovalMode};
    let fixture = Fixture::new();
    let service = Arc::new(Service::default());
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    let tools = fixture
        .registry(service.clone(), NetworkPermission::Deny)
        .with_approvals(broker.session("cached-escalation", "session"));
    let model = ScriptedModel::from_responses([
        call(
            "web_open",
            json!({
                "doc_ref": "previous-reference",
                "sandbox_permissions": "use_additional",
                "additional_permissions": {"network": true},
            }),
        ),
        ModelResponse::final_text("No network is needed for ref"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(2, 65_536).unwrap(),
        SessionIdentity::new("cached-escalation", "session").unwrap(),
    );
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::select! {
            unexpected = next_web_approval(&broker) => panic!("local ref enqueued an approval: {}", unexpected.action.tool_name()),
            result = agent.run_turn("Continue reading the page already acquired") => result.unwrap(),
        }
    })
    .await
    .expect("inapplicable resource request must resolve without approval");
    let (model, _, history) = agent.into_parts();
    let rejected = last_output(&model.received_requests()[1]);
    assert_eq!(rejected["error"]["code"], "ApprovalRejected");
    assert_eq!(rejected["started"], false);
    assert!(broker.pending().is_empty());
    assert_eq!(service.fetches.load(Ordering::Relaxed), 0);
    assert_eq!(service.searches.load(Ordering::Relaxed), 0);
    assert_causal(history.entries());
}

fn call(name: &str, arguments: Value) -> ModelResponse {
    ModelResponse::tool_call(ToolCallIntent::new(
        ProviderCallId::new("web-call"),
        name,
        arguments.to_string(),
    ))
}
fn last_output(request: &ModelRequest) -> Value {
    request
        .history()
        .iter()
        .rev()
        .find_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => {
                Some(serde_json::from_str(output.content()).unwrap())
            }
            _ => None,
        })
        .expect("a real tool Output precedes the next model sample")
}
fn assert_causal(entries: &[HistoryEntry]) {
    let mut pending = HashSet::new();
    for entry in entries {
        match entry {
            HistoryEntry::FunctionCallBatch(batch) => {
                for call in batch.calls() {
                    assert!(pending.insert(call.id()));
                }
            }
            HistoryEntry::FunctionCallOutput(output) => {
                assert!(
                    pending.remove(&output.call_id()),
                    "Output follows one matching Call"
                );
            }
            _ => {}
        }
    }
    assert!(pending.is_empty());
}

#[derive(Default)]
struct Reader {
    step: usize,
    doc_ref: String,
    tail_offset: usize,
}
impl Model for Reader {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        let response = match self.step {
            0 => call("web_open", json!({"url": URL, "limit": 24})),
            1 => {
                let out = last_output(&request);
                assert_eq!(out["url"], URL);
                assert_eq!(out["source_completeness"], "unknown");
                assert_eq!(out["local_document_complete"], true);
                assert!(out["next_offset"].is_number());
                self.doc_ref = out["doc_ref"].as_str().unwrap().into();
                call(
                    "web_find",
                    json!({"doc_ref": self.doc_ref, "pattern": "TAIL_MARKER"}),
                )
            }
            2 => {
                let out = last_output(&request);
                self.tail_offset = out["matches"][0]["offset"].as_u64().unwrap() as usize;
                call(
                    "web_open",
                    json!({"doc_ref": self.doc_ref, "offset": self.tail_offset, "limit": 80}),
                )
            }
            3 | 5 => {
                let out = last_output(&request);
                assert_eq!(out["text"], "TAIL_MARKER\u{4e2d}\u{1f642}");
                assert!(out["next_offset"].is_null());
                ModelResponse::final_text("Verified the tail using the original source URL")
            }
            4 => call(
                "web_open",
                json!({"doc_ref": self.doc_ref, "offset": self.tail_offset, "limit": 80}),
            ),
            _ => panic!("unexpected extra model sample"),
        };
        self.step += 1;
        Ok(response)
    }
}

#[tokio::test]
async fn approved_url_fetch_does_not_request_network_for_cached_continuation() {
    use clew::approvals::{ApprovalBroker, ApprovalMode, Decision};
    let fixture = Fixture::new();
    let service = Arc::new(Service::default());
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    let registry = fixture
        .registry(service.clone(), NetworkPermission::Deny)
        .with_approvals(broker.session("cache-approval", "session"));
    let mut agent = Agent::with_tool_executor(
        Reader::default(),
        registry,
        AgentLimits::new(5, 1_048_576).unwrap(),
        SessionIdentity::new("cache-approval", "session").unwrap(),
    );
    let decisions = async {
        let approved = next_web_approval(&broker).await;
        assert_eq!(approved.action.tool_name(), "web_open");
        assert_eq!(approved.action.arguments()["url"], URL);
        assert!(approved.action.permission_scope().unwrap().network);
        assert_eq!(service.fetches.load(Ordering::Relaxed), 0);
        broker
            .respond(approved.request_id, Decision::Approved)
            .unwrap();
        let repeated = next_web_approval(&broker).await;
        panic!(
            "cached text enqueued an approval: {}",
            repeated.action.tool_name()
        );
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::select! {
            _ = decisions => unreachable!(),
            result = agent.run_turn("Read the last part of a public page") => result.unwrap(),
        }
    })
    .await
    .expect("URL fetch and both cached calls must complete");
    let (reader, _, history) = agent.into_parts();
    assert_eq!(reader.step, 4);
    assert_causal(history.entries());
    assert!(broker.pending().is_empty());
    assert_eq!(service.fetches.load(Ordering::Relaxed), 1);
    assert_eq!(service.searches.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn agent_reads_tail_across_turns_persists_only_excerpts_and_expires_reopened_refs() {
    let fixture = Fixture::new();
    let service = Arc::new(Service::default());
    let registry = fixture.registry(service.clone(), NetworkPermission::Allow);
    let repo = RepositoryBinding::new(fixture.0.join("repo")).unwrap();
    let path = fixture.0.join("thread.jsonl");
    let store = JsonlThreadStore::create(&path, "web-thread", &repo).unwrap();
    let mut agent = Agent::with_tool_executor(
        Reader::default(),
        registry,
        AgentLimits::new(5, 1_048_576).unwrap(),
        SessionIdentity::new("web-thread", "first-session").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    agent
        .run_turn("Read the end of the public page")
        .await
        .unwrap();
    agent
        .run_turn("Read the same acquired tail again")
        .await
        .unwrap();
    let (reader, registry, history) = agent.into_parts();
    assert_causal(history.entries());
    assert_eq!(
        service.fetches.load(Ordering::Relaxed),
        1,
        "ref continuation never fetches again"
    );
    let durable = std::fs::read_to_string(&path).unwrap();
    assert!(durable.contains("TAIL_MARKER"));
    assert!(durable.contains(URL));
    assert!(!durable.contains(PRIVATE_TO_CACHE));
    drop(registry);
    let model = ScriptedModel::from_responses([
        call("web_open", json!({"doc_ref": reader.doc_ref})),
        ModelResponse::final_text("Reopen the source URL"),
    ]);
    let mut restored = Agent::with_tool_executor(
        model,
        fixture.registry(service.clone(), NetworkPermission::Allow),
        AgentLimits::new(2, 1_048_576).unwrap(),
        SessionIdentity::new("web-thread", "new-session").unwrap(),
    )
    .with_thread_store(JsonlThreadStore::open(&path).unwrap())
    .unwrap();
    restored
        .run_turn("Continue the old reference")
        .await
        .unwrap();
    let (model, _, history) = restored.into_parts();
    assert_eq!(
        last_output(&model.received_requests()[1])["error"]["code"],
        "WebReferenceExpired"
    );
    assert_causal(history.entries());
    assert_eq!(service.fetches.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn service_error_is_an_output_and_the_agent_can_search_after_it() {
    let fixture = Fixture::new();
    let service = Arc::new(Service::default());
    let model = ScriptedModel::from_responses([
        call("web_open", json!({"url": "https://example.test/missing"})),
        call(
            "web_search",
            json!({"query": "public technical documentation"}),
        ),
        ModelResponse::final_text("Recovered"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        fixture.registry(service.clone(), NetworkPermission::Allow),
        AgentLimits::new(3, 1_048_576).unwrap(),
        SessionIdentity::new("error-thread", "session").unwrap(),
    );
    agent.run_turn("Find public documentation").await.unwrap();
    let (model, _, history) = agent.into_parts();
    assert_eq!(
        last_output(&model.received_requests()[1])["error"]["code"],
        "WebExtractionFailed"
    );
    let result = last_output(&model.received_requests()[2]);
    assert_eq!(result["sources"][0]["url"], URL);
    assert!(result["sources"][0]["published_at"].is_null());
    let errors: Vec<_> = history
        .entries()
        .iter()
        .filter_map(|e| match e {
            HistoryEntry::FunctionCallOutput(out) => Some(out.is_error()),
            _ => None,
        })
        .collect();
    assert_eq!(errors, [true, false]);
    assert_causal(history.entries());
}

#[tokio::test]
async fn default_shell_deny_still_retrieves_web_sources_after_auto_review() {
    use clew::approvals::{
        ApprovalBroker, ApprovalMode, ApprovalRequest, ApprovalReviewer, Decision,
    };

    struct WebReviewer(Arc<Service>);
    impl ApprovalReviewer for WebReviewer {
        fn review<'a>(
            &'a self,
            request: &'a ApprovalRequest,
            _: &'a TurnCancellation,
        ) -> futures::future::BoxFuture<'a, Decision> {
            let scope = request.action.permission_scope().unwrap();
            assert!(scope.network && scope.readwrite.is_empty() && !scope.unrestricted);
            assert!(!request.action.additional_permissions());
            assert_eq!(self.0.fetches.load(Ordering::Relaxed), 0);
            match request.action.tool_name() {
                "web_search" => {
                    assert_eq!(request.action.arguments()["query"], "public docs");
                    assert_eq!(self.0.searches.load(Ordering::Relaxed), 0);
                }
                "web_open" => {
                    assert_eq!(request.action.arguments()["url"], URL);
                    assert_eq!(self.0.searches.load(Ordering::Relaxed), 1);
                }
                tool => panic!("unexpected auto review: {tool}"),
            }
            Box::pin(async { Decision::Approved })
        }
    }

    let fixture = Fixture::new();
    let service = Arc::new(Service::default());
    let broker = ApprovalBroker::new(ApprovalMode::Auto, 8);
    broker.set_reviewer(Some(Arc::new(WebReviewer(service.clone()))));
    let model = ScriptedModel::from_responses([
        call("web_search", json!({"query":"public docs"})),
        call("web_open", json!({"url":URL})),
        ModelResponse::final_text("Read the public sources"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        fixture
            .registry(service.clone(), NetworkPermission::Deny)
            .with_approvals(broker.session("web-auto", "session")),
        AgentLimits::new(3, 1_048_576).unwrap(),
        SessionIdentity::new("web-auto", "session").unwrap(),
    );
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        agent.run_turn("Read public documentation"),
    )
    .await
    .expect("Auto review and retrieval should not wait for manual approval")
    .unwrap();
    let (model, _, history) = agent.into_parts();
    assert_eq!(
        last_output(&model.received_requests()[1])["sources"][0]["url"],
        URL,
    );
    assert_eq!(last_output(&model.received_requests()[2])["url"], URL);
    assert_eq!(service.fetches.load(Ordering::Relaxed), 1);
    assert_eq!(service.searches.load(Ordering::Relaxed), 1);
    assert_eq!(
        history
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(out) => out.approval(),
                _ => None,
            })
            .filter(|receipt| receipt.source == clew::approvals::ApprovalSource::Automatic)
            .count(),
        2
    );
    assert!(broker.pending().is_empty());
    assert_causal(history.entries());
}

#[test]
#[ignore = "explicit real anonymous service calls; coordinate quota before running"]
fn parallel_full_page_fetch_has_no_missing_objective_advisory() {
    let page = ParallelClient::new()
        .fetch(
            "https://docs.parallel.ai/integrations/mcp/quickstart",
            &TurnCancellation::new(),
        )
        .unwrap();
    assert!(!page.text.trim().is_empty());
    assert!(
        page.text.contains("Migration from the Search MCP"),
        "full-page retrieval must still include the document tail"
    );
    assert_eq!(page.completeness, SourceCompleteness::Unknown);
    assert!(
        !page
            .warnings
            .iter()
            .any(|warning| warning.contains("Neither objective nor search_queries were provided")),
        "the adapter should supply the full-page retrieval objective: {:?}",
        page.warnings
    );
}

#[test]
#[ignore = "explicit real anonymous service calls; coordinate quota before running"]
fn parallel_public_search_long_page_and_missing_url() {
    let client = ParallelClient::new();
    let cancellation = TurnCancellation::new();
    let search = client
        .search(
            "Python 3.14 asyncio Task uncancel official documentation",
            &cancellation,
        )
        .unwrap();
    assert!(!search.sources.is_empty());
    assert!(
        search
            .sources
            .iter()
            .all(|source| source.url.starts_with("http"))
    );
    let page = client
        .fetch(
            "https://docs.python.org/3.14/library/asyncio-task.html",
            &cancellation,
        )
        .unwrap();
    assert_eq!(page.completeness, SourceCompleteness::Unknown);
    assert!(page.text.contains("uncancel"));
    assert!(
        page.text.contains("_must_cancel"),
        "the end of the source must survive retrieval"
    );
    assert!(page.text.contains("cancelling"));
    assert!(
        client
            .fetch(
                "https://docs.python.org/3.14/this-page-does-not-exist-cba.html",
                &cancellation
            )
            .is_err()
    );
}
