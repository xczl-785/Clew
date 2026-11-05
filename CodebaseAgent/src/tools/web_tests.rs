use super::*;
use crate::web::{PageInput, SearchResult, SearchSource, WebError};
use std::sync::atomic::{AtomicUsize, Ordering};

struct FakeWeb {
    calls: AtomicUsize,
    text: String,
    cancel_on_fetch: bool,
}
impl WebRetrieval for FakeWeb {
    fn search(&self, _: &str, _: &TurnCancellation) -> Result<SearchResult, WebError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(SearchResult {
            sources: vec![SearchSource {
                url: "https://example.com/docs".into(),
                title: Some("Documentation".into()),
                snippet: Some("A lead, not the original document".into()),
                published_at: None,
                acquired_at: None,
            }],
            warnings: vec![],
        })
    }
    fn fetch(&self, url: &str, cancellation: &TurnCancellation) -> Result<PageInput, WebError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.cancel_on_fetch {
            cancellation.cancel();
        }
        Ok(PageInput {
            url: url.into(),
            title: Some("Public documentation".into()),
            text: self.text.clone(),
            acquired_at: Some("2026-11-05T00:00:00Z".into()),
            warnings: vec![],
            completeness: SourceCompleteness::Unknown,
        })
    }
}
fn fixture(text: String, cancel_on_fetch: bool) -> (WebTools, Arc<FakeWeb>) {
    let service = Arc::new(FakeWeb {
        calls: AtomicUsize::new(0),
        text,
        cancel_on_fetch,
    });
    (
        WebTools::new("test-session".into(), service.clone()),
        service,
    )
}
fn call(tools: &WebTools, name: &str, args: Value, network: NetworkPermission) -> ToolResult {
    tools.prepare(name, &args.to_string(), network).unwrap()(TurnCancellation::new())
}
fn value(result: ToolResult) -> Value {
    serde_json::from_str(result.content()).unwrap()
}

#[test]
fn denied_network_never_calls_service_and_invalid_urls_do_not_fall_back() {
    let (tools, service) = fixture("body".into(), false);
    for (name, args) in [
        ("web_search", json!({"query":"official docs"})),
        ("web_open", json!({"url":"https://example.com/docs"})),
    ] {
        let result = call(&tools, name, args, NetworkPermission::Deny);
        assert!(result.is_error());
        assert_eq!(value(result)["error"]["code"], "NetworkAccessDenied");
    }
    for url in ["file:///secret", "https://user:password@example.com/"] {
        assert!(
            call(
                &tools,
                "web_open",
                json!({"url":url}),
                NetworkPermission::Allow
            )
            .is_error()
        );
    }
    assert_eq!(service.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn acquired_unicode_document_can_be_reassembled_without_further_network() {
    let text = format!("代码🙂\r\n{}END_MARKER", "界e\u{301}𐐷".repeat(5000));
    let (tools, service) = fixture(text.clone(), false);
    let first = value(call(
        &tools,
        "web_open",
        json!({"url":"https://example.com/docs","limit":19}),
        NetworkPermission::Allow,
    ));
    let reference = first["doc_ref"].as_str().unwrap();
    let mut combined = first["text"].as_str().unwrap().to_owned();
    let mut next = first["next_offset"].as_u64();
    while let Some(offset) = next {
        let result = call(
            &tools,
            "web_open",
            json!({"doc_ref":reference,"offset":offset,"limit":6000}),
            NetworkPermission::Deny,
        );
        assert!(!result.is_error(), "{}", result.content());
        assert!(result.content().len() <= OUTPUT_BYTES);
        let output = value(result);
        combined.push_str(output["text"].as_str().unwrap());
        next = output["next_offset"].as_u64();
    }
    assert_eq!(combined, text);
    assert_eq!(service.calls.load(Ordering::SeqCst), 1);
    assert_eq!(first["source_completeness"], "unknown");
    let found = value(call(
        &tools,
        "web_find",
        json!({"doc_ref":reference,"pattern":"END_MARKER"}),
        NetworkPermission::Deny,
    ));
    let offset = found["matches"][0]["offset"].as_u64().unwrap();
    let tail = value(call(
        &tools,
        "web_open",
        json!({"doc_ref":reference,"offset":offset}),
        NetworkPermission::Deny,
    ));
    assert_eq!(tail["text"], "END_MARKER");
}

#[test]
fn escaped_control_characters_obey_serialized_output_limit_and_advance() {
    let (tools, _) = fixture("\u{0001}".repeat(12000), false);
    let first = call(
        &tools,
        "web_open",
        json!({"url":"https://example.com/docs"}),
        NetworkPermission::Allow,
    );
    assert!(first.content().len() <= OUTPUT_BYTES);
    let first = value(first);
    assert!(first["next_offset"].as_u64().is_some_and(|n| n > 0));
}

#[test]
fn cancelled_late_fetch_does_not_publish_document_and_new_session_cannot_read_old_ref() {
    let (tools, service) = fixture("body".into(), true);
    let cancelled = call(
        &tools,
        "web_open",
        json!({"url":"https://example.com/docs"}),
        NetworkPermission::Allow,
    );
    assert!(cancelled.is_error());
    assert!(value(cancelled).get("doc_ref").is_none());
    assert_eq!(service.calls.load(Ordering::SeqCst), 1);
    let (first, _) = fixture("body".into(), false);
    let page = value(call(
        &first,
        "web_open",
        json!({"url":"https://example.com/docs"}),
        NetworkPermission::Allow,
    ));
    let (second, _) = fixture("body".into(), false);
    let missing = value(call(
        &second,
        "web_open",
        json!({"doc_ref":page["doc_ref"]}),
        NetworkPermission::Allow,
    ));
    assert_eq!(missing["error"]["code"], "WebReferenceExpired");
}

#[test]
fn search_retains_source_urls_and_malformed_open_is_rejected_without_network() {
    let (tools, service) = fixture("body".into(), false);
    let search = value(call(
        &tools,
        "web_search",
        json!({"query":"official docs"}),
        NetworkPermission::Allow,
    ));
    assert_eq!(search["sources"][0]["url"], "https://example.com/docs");
    for args in [
        json!({}),
        json!({"url":"https://example.com/","doc_ref":"old"}),
        json!({"url":"https://example.com/","limit":0}),
        json!({"doc_ref":"old","extra":true}),
    ] {
        assert!(call(&tools, "web_open", args, NetworkPermission::Allow).is_error());
    }
    assert_eq!(service.calls.load(Ordering::SeqCst), 1);
}
