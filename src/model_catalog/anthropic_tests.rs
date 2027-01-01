use super::*;
use crate::app_config::Authentication;
use crate::model_catalog::fetch as fetch_catalog;
use clew::{ModelProtocol, TurnCancellation};
use serde_json::json;
use std::{
    io::{Read, Write},
    net::TcpListener,
    thread,
    time::Instant,
};

fn row(id: &str) -> Value {
    json!({"id":id,"type":"model","display_name":format!("Test {id}")})
}

fn page(data: Vec<Value>, has_more: bool, last_id: Option<&str>) -> String {
    json!({"data":data,"has_more":has_more,"last_id":last_id}).to_string()
}

fn scope(endpoint: String, protocol: Option<ModelProtocol>) -> CatalogScope {
    CatalogScope {
        backend: ServiceBackend::Custom,
        endpoint,
        protocol,
        auth_source: Authentication::BearerEnv {
            variable: "fixture".to_owned(),
        },
        auth: ModelAuth::Bearer("fixture-only-key".to_owned()),
        accounts_root: None,
        vertex: None,
    }
}

fn loopback(
    replies: Vec<(u16, String, String)>,
) -> (String, thread::JoinHandle<Vec<(String, String)>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let endpoint = format!("http://{}/team/v1/", listener.local_addr().unwrap());
    let joined = thread::spawn(move || {
        replies
            .into_iter()
            .map(|(status, extra_headers, body)| {
                let deadline = Instant::now() + Duration::from_secs(5);
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(Instant::now() < deadline, "expected a catalog request");
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(error) => panic!("{error}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut request = Vec::new();
                let mut bytes = [0; 1024];
                while !request.windows(4).any(|b| b == b"\r\n\r\n") {
                    let count = stream.read(&mut bytes).unwrap();
                    assert!(count > 0 && request.len() < 20000);
                    request.extend_from_slice(&bytes[..count]);
                }
                let request = String::from_utf8(request).unwrap();
                let head = request.lines().next().unwrap().to_owned();
                write!(
                    stream,
                    "HTTP/1.1 {status} Fixture\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
                (head, request.to_ascii_lowercase())
            })
            .collect()
    });
    (endpoint, joined)
}

#[test]
fn native_catalog_facts_keep_capacity_and_unknown_distinct_from_denial() {
    let parsed = parse_page(&json!({
        "data": [
            {"id":"actual","type":"model","display_name":"Actual","max_input_tokens":200000,
                "max_tokens":64000,"capabilities":{
                    "image_input":{"supported":true},
                    "thinking":{"supported":true, "types":{
                        "adaptive":{"supported":true},"enabled":{"supported":false}
                    }},
                    "effort":{"supported":true,"low":{"supported":true},"medium":{"supported":false},
                        "xhigh":{"supported":true},"max":null},
                    "server_tools":{"supported":true}
                }},
            {"id":"negative","type":"model","capabilities":{"image_input":{"supported":false},
                "thinking":{"supported":false,"types":{"disabled":{"supported":true}}},
                "effort":{"supported":false}}},
            {"id":"unknown","type":"model","max_input_tokens":"not-a-capacity",
                "capabilities":{"image_input":{"supported":"not-a-boolean"}}}
        ],
        "has_more":false,"last_id":"unknown"
    }))
    .unwrap();
    let actual = &parsed.models[0];
    assert_eq!((actual.context, actual.output), (Some(200000), Some(64000)));
    assert!(actual.context_source.ends_with("/max_input_tokens"));
    assert!(actual.output_source.ends_with("/max_tokens"));
    assert_eq!(
        actual.metadata.image_input,
        Some(clew::ImageInputFormats {
            png: true,
            jpeg: true
        })
    );
    assert_eq!(actual.metadata.anthropic.state, Support::Supported);
    assert_eq!(actual.metadata.tools.state, Support::Unknown);
    let modes = actual.metadata.anthropic_thinking_modes.as_ref().unwrap();
    assert_eq!(modes.adaptive, Some(true));
    assert_eq!(modes.enabled, Some(false));
    assert_eq!(modes.disabled, None);
    assert_eq!(actual.effort.as_ref().unwrap().levels, ["low", "xhigh"]);
    assert_eq!(actual.effort.as_ref().unwrap().default_level, None);
    let negative = &parsed.models[1];
    assert_eq!(negative.metadata.image_input, Some(Default::default()));
    assert_eq!(negative.metadata.thinking.state, Support::Unsupported);
    assert_eq!(
        negative
            .metadata
            .anthropic_thinking_modes
            .as_ref()
            .unwrap()
            .disabled,
        Some(true)
    );
    assert!(negative.effort.as_ref().unwrap().levels.is_empty());
    let unknown = &parsed.models[2];
    assert_eq!(unknown.metadata.image_input, None);
    assert!(unknown.metadata.anthropic_thinking_modes.is_none());
    assert!(unknown.effort.is_none());
    assert!(unknown.has_issue(CatalogField::Context));
    assert!(unknown.has_issue(CatalogField::InputModalities));
}

#[tokio::test]
async fn explicit_custom_models_uses_only_native_auth_and_opaque_same_endpoint_paging() {
    let id = "opaque?query=yes&x=2";
    let replies = vec![
        (200, String::new(), page(vec![row(id)], true, Some(id))),
        (
            200,
            String::new(),
            page(vec![row("second")], false, Some("second")),
        ),
    ];
    let (endpoint, worker) = loopback(replies);
    let result = fetch_catalog(
        scope(endpoint, Some(ModelProtocol::AnthropicMessages)),
        TurnCancellation::new(),
    )
    .await
    .unwrap();
    assert_eq!(
        result.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        [id, "second"]
    );
    let requests = worker.join().unwrap();
    for (index, (head, request)) in requests.into_iter().enumerate() {
        let request_line: Vec<_> = head.split(' ').collect();
        assert_eq!(request_line[0], "GET");
        let target =
            reqwest::Url::parse(&format!("http://fixture.invalid{}", request_line[1])).unwrap();
        assert_eq!(target.path(), "/team/v1/models");
        let query: std::collections::HashMap<_, _> = target.query_pairs().collect();
        assert_eq!(query.get("limit").unwrap(), PAGE_SIZE.to_string().as_str());
        assert_eq!(
            query.get("after_id").map(|value| value.as_ref()),
            (index == 1).then_some(id)
        );
        assert!(request.contains("\r\nx-api-key: fixture-only-key\r\n"));
        assert!(request.contains("\r\nanthropic-version: 2026-10-21\r\n"));
        assert!(!request.contains("\r\nauthorization:"));
    }
}

#[tokio::test]
async fn ordinary_custom_discovery_still_uses_the_compatible_models_contract() {
    let (endpoint, worker) = loopback(vec![(
        200,
        String::new(),
        json!({"data":[{"id":"legacy"}]}).to_string(),
    )]);
    let models = fetch_catalog(scope(endpoint, None), TurnCancellation::new())
        .await
        .unwrap();
    assert_eq!(models[0].id, "legacy");
    assert_eq!(models[0].metadata.anthropic.state, Support::Unknown);
    let (head, request) = &worker.join().unwrap()[0];
    assert_eq!(head, "GET /team/v1/models HTTP/1.1");
    assert!(request.contains("\r\nauthorization: bearer fixture-only-key\r\n"));
    assert!(!request.contains("\r\nx-api-key:"));
    assert!(!request.contains("\r\nanthropic-version:"));
}

#[tokio::test]
async fn a_bad_later_page_rejects_the_entire_snapshot() {
    for second in [
        page(vec![row("b")], true, Some("a")), // nonadvancing / wrong cursor
        page(vec![row("b")], true, None),
        page(vec![], true, None),
    ] {
        let (endpoint, worker) = loopback(vec![
            (200, String::new(), page(vec![row("a")], true, Some("a"))),
            (200, String::new(), second),
        ]);
        let result = fetch_catalog(
            scope(endpoint, Some(ModelProtocol::AnthropicMessages)),
            TurnCancellation::new(),
        )
        .await;
        assert_eq!(result.err().unwrap().code, "model_access_invalid_response");
        assert_eq!(worker.join().unwrap().len(), 2);
    }
}

#[tokio::test]
async fn native_page_never_redirects_or_surfaces_remote_response_text() {
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let (endpoint, worker) = loopback(vec![(
        307,
        format!(
            "Location: http://{}/wrong\r\n",
            target.local_addr().unwrap()
        ),
        "raw-remote-fixture-message".to_owned(),
    )]);
    let error = fetch_catalog(
        scope(endpoint, Some(ModelProtocol::AnthropicMessages)),
        TurnCancellation::new(),
    )
    .await
    .err()
    .unwrap();
    assert_eq!(error.code, "model_access_http_307");
    assert!(!format!("{error:?}").contains("raw-remote-fixture-message"));
    assert_eq!(worker.join().unwrap().len(), 1);
    assert_eq!(
        target.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[tokio::test]
async fn official_scope_rejects_an_endpoint_override_without_sending_a_key() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut scope = scope(
        format!("http://{}/v1/", listener.local_addr().unwrap()),
        None,
    );
    scope.backend = ServiceBackend::AnthropicSdk;
    assert!(fetch_catalog(scope, TurnCancellation::new()).await.is_err());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn tolerant_pages_preserve_valid_rows_and_new_effort_tokens() {
    let page = parse_page(&json!({"data":[{"id":null,"type":"model"},{"id":"meta","type":"metadata"},
        {"id":"m","type":"model","capabilities":{"effort":{"supported":true,"ultra-fast":{"supported":true}}}}],
        "first_id":"not-the-first", "last_id":"not-the-last"})).unwrap();
    assert_eq!(page.models.len(), 1);
    assert_eq!(
        page.models[0].effort.as_ref().unwrap().levels,
        ["ultra-fast"]
    );
    assert!(page.after.is_none());
    assert_eq!(
        parse_page(&json!({"data":vec![row("m");1001]}))
            .unwrap()
            .models
            .len(),
        1001
    );
}
#[tokio::test]
async fn duplicate_members_across_pages_keep_first_and_optional_has_more_finishes() {
    let (endpoint, worker) = loopback(vec![
        (
            200,
            String::new(),
            page(vec![row("a")], true, Some("cursor")),
        ),
        (
            200,
            String::new(),
            json!({"data":[row("a"),row("b")]}).to_string(),
        ),
    ]);
    let models = fetch_catalog(
        scope(endpoint, Some(ModelProtocol::AnthropicMessages)),
        TurnCancellation::new(),
    )
    .await
    .unwrap();
    assert_eq!(
        models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["a", "b"]
    );
    worker.join().unwrap();
}
