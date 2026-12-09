//! The real fixed Responses adapter against bounded local HTTP fixtures.
use super::super::configured::wire_tests::{mock, serve_response, sse};
use super::super::{ReasoningOptions, ReasoningPolicy, sdk_stream};
use super::*;
use crate::user_image::PreparedUserImage;
use crate::{
    Agent, AgentLimits, Compactor, HistoryEntry, JsonlThreadStore, ModelCompactor,
    RepositoryBinding, SessionIdentity, TurnCancellation, TurnInput,
};
use std::{collections::HashMap, net::TcpListener, path::PathBuf, time::Duration};

fn image() -> PreparedUserImage {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[1, 2, 3, 255, 4, 5, 6, 255])
            .unwrap();
    }
    PreparedUserImage::prepare(&bytes).unwrap()
}
fn config() -> SdkModelConfig {
    SdkModelConfig::new(
        SdkProvider::OpenAI,
        ConfiguredModelConfig::new(
            "gpt-5.4",
            "https://api.openai.com/v1",
            ModelAuth::Bearer("isolated-fixture-key".into()),
            Duration::from_secs(2),
            Duration::from_secs(3),
            512,
            json!({}),
        )
        .unwrap()
        .with_protocol(ModelProtocol::Responses)
        .with_reasoning(ReasoningOptions {
            dialect: None,
            policy: ReasoningPolicy::Off,
        })
        .unwrap(),
    )
    .unwrap()
}
pub(crate) fn fixed_responses_test_body(request: &ModelRequest) -> Value {
    let config = config();
    sdk_stream::request_body(request, &config.transport, config.provider).unwrap()
}
fn model(base: &str) -> ProductionModel {
    let url = reqwest::Url::parse(&format!("{base}/")).unwrap();
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    ProductionModel::Sdk(SdkModel::with_transport_url(config(), true, false, url))
}
fn request() -> ModelRequest {
    let image = image();
    let entry = HistoryEntry::UserMessageWithImages {
        content: "same text".into(),
        attachments: vec![image.reference().clone()],
    };
    // The same normalized blob and same text appear twice. Only the current occurrence carries bytes.
    ModelRequest::new("system".into(), vec![entry.clone(), entry], vec![])
        .with_user_images(HashMap::from([(1, vec![image])]))
}

#[test]
fn chat_user_images_encode_pixels_and_estimate_without_base64_tokens() {
    let mut config = config()
        .transport
        .with_protocol(ModelProtocol::ChatCompletions);
    config.image_input = Some(super::super::ImageInputFormats {
        png: true,
        jpeg: true,
    });
    let config = SdkModelConfig::new(SdkProvider::DeepSeek, config).unwrap();
    let request = request();
    let body = sdk_stream::request_body(&request, &config.transport, config.provider).unwrap();
    let message = body["messages"].as_array().unwrap().last().unwrap();
    assert!(
        body["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("pixels are not included")
    );
    assert_eq!(
        message["content"][1],
        json!({"type":"image_url","image_url":{"url":image().data_url()}})
    );
    assert!(sdk_stream::has_images(&body));
    assert!(!sdk_stream::has_mcp_images(&body));
    assert!(!config.transport.image_capabilities.tool());
    let plain = request.clone().with_user_images(HashMap::new());
    assert_eq!(
        sdk_stream::estimate_request_tokens(&request, &config.transport, config.provider).unwrap()
            - sdk_stream::estimate_request_tokens(&plain, &config.transport, config.provider)
                .unwrap(),
        8192
    );
}

#[tokio::test]
async fn custom_user_images_reach_chat_and_responses_without_enabling_mcp_images() {
    for protocol in [ModelProtocol::ChatCompletions, ModelProtocol::Responses] {
        let reply = if protocol == ModelProtocol::ChatCompletions {
            sse(
                json!({"choices":[{"index":0,"delta":{"role":"assistant","content":"answer"},"finish_reason":"stop"}]}),
            ) + "data: [DONE]\n\n"
        } else {
            terminal("answer")
        };
        let (base, worker) = mock(reply, 200);
        let cfg = ConfiguredModelConfig::new(
            "custom-vision",
            base,
            ModelAuth::None,
            Duration::from_secs(2),
            Duration::from_secs(3),
            512,
            json!({}),
        )
        .unwrap()
        .with_protocol(protocol)
        .with_image_input(Some(super::super::ImageInputFormats {
            png: true,
            jpeg: true,
        }))
        .with_reasoning(ReasoningOptions {
            dialect: None,
            policy: ReasoningPolicy::Off,
        })
        .unwrap();
        let mut model = ProductionModel::new(ProductionModelConfig::Custom(cfg));
        assert!(model.supports_user_images());
        assert!(!model.supports_tool_images());
        let request = request();
        let plain = request.clone().with_user_images(HashMap::new());
        assert_eq!(
            model.estimate_request_tokens(&request).unwrap()
                - model.estimate_request_tokens(&plain).unwrap(),
            8192
        );
        model.sample(request).await.unwrap();
        let (_, body) = worker.join().unwrap();
        assert!(sdk_stream::has_images(&body));
        assert!(!sdk_stream::has_mcp_images(&body));
        assert!(body.to_string().contains(&image().data_url()));
    }
}
fn terminal(text: &str) -> String {
    sse(
        json!({"type":"response.completed","response":{"status":"completed","id":format!("r-{text}"),"output":[{"type":"message","id":format!("m-{text}"),"role":"assistant","content":[{"type":"output_text","text":text,"annotations":[]}]}],"usage":{"input_tokens":127,"output_tokens":4}}}),
    )
}
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "cba-user-image-wire-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(root.join("repo")).unwrap();
        Self(root)
    }
    fn store(&self) -> JsonlThreadStore {
        JsonlThreadStore::create(
            self.0.join("thread.jsonl"),
            "visual-thread",
            &RepositoryBinding::new(self.0.join("repo")).unwrap(),
        )
        .unwrap()
    }
    fn reopen(&self) -> JsonlThreadStore {
        JsonlThreadStore::open(self.0.join("thread.jsonl")).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn user_image_capability_is_exact_but_not_an_official_url_or_mcp_alias() {
    assert!(ProductionModelConfig::Sdk(config()).supports_user_images());
    assert!(ProductionModelConfig::Custom(config().transport.clone()).supports_user_images());
    for (endpoint, name, expected) in [
        ("https://api.openai.com/v1", "gpt-5.4", true),
        ("https://API.OPENAI.COM:443/v1/", "gpt-6.2-astra", true),
        ("https://api.openai.com/v1", "gpt-5.4-unknown", false),
        ("https://api.openai.com/v1?x=1", "gpt-5.4", false),
        ("https://key@api.openai.com/v1", "gpt-5.4", false),
        ("https://proxy.invalid/v1", "gpt-5.4", true),
    ] {
        assert_eq!(
            ProductionModelConfig::supports_user_image_route(
                SdkProvider::OpenAI,
                ModelProtocol::Responses,
                endpoint,
                name
            ),
            expected
        );
    }
    assert!(!ProductionModelConfig::supports_user_image_route(
        SdkProvider::OpenCodeGo,
        ModelProtocol::Responses,
        "https://api.openai.com/v1",
        "gpt-5.4"
    ));
    assert!(ProductionModelConfig::supports_user_image_route(
        SdkProvider::OpenAI,
        ModelProtocol::ChatCompletions,
        "https://api.openai.com/v1",
        "gpt-5.4"
    ));
}

#[tokio::test]
async fn user_image_real_wire_binds_occurrence_and_next_request_is_portable() {
    let (base, worker) = mock(terminal("first"), 200);
    let mut model = model(&base);
    assert!(model.supports_user_images());
    let request = request();
    let text_only = request.clone().with_user_images(HashMap::new());
    assert_eq!(
        model.estimate_request_tokens(&request).unwrap()
            - model.estimate_request_tokens(&text_only).unwrap(),
        8192
    );
    assert!(
        request.encoded_size_bytes() > text_only.encoded_size_bytes() + image().data_url().len()
    );
    assert!(!format!("{request:?}").contains("base64"));
    model.sample(request).await.unwrap();
    let (_, body) = worker.join().unwrap();
    assert!(
        body["input"][0]["content"]
            .as_str()
            .unwrap()
            .contains("pixels are not included")
    );
    assert_eq!(
        body["input"][1]["content"][0],
        json!({"type":"input_text","text":"same text"})
    );
    assert_eq!(
        body["input"][1]["content"][1]["image_url"],
        image().data_url()
    );
    assert!(sdk_stream::has_images(&body));
    assert!(!sdk_stream::has_mcp_images(&body));
    let body =
        sdk_stream::request_body(&text_only, &config().transport, SdkProvider::OpenAI).unwrap();
    assert!(!sdk_stream::has_images(&body));
    assert!(!body.to_string().contains("data:image"));
}

#[tokio::test]
async fn unsupported_user_images_fail_instead_of_silent_text_submission() {
    let mut custom = ProductionModel::new(ProductionModelConfig::Custom(
        config()
            .transport
            .with_image_input(Some(super::super::ImageInputFormats::default())),
    ));
    assert!(
        matches!(custom.sample(request()).await,Err(error) if error.kind()==super::super::ModelErrorKind::RequestRejected)
    );
}

#[tokio::test]
async fn compactor_real_wire_never_uploads_user_pixels() {
    let (base, worker) = mock(terminal("summary"), 200);
    let mut compactor = ModelCompactor::new(model(&base));
    assert_eq!(compactor.compact(&request()).await.unwrap(), "summary");
    let (_, body) = worker.join().unwrap();
    assert!(!sdk_stream::has_images(&body));
    assert!(body.to_string().contains("pixels are not included"));
    assert!(!body.to_string().contains("data:image"));
}

#[tokio::test]
async fn real_413_then_text_and_cold_restore_do_not_reupload_old_images() {
    let fixture = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/custom/v1", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        vec![
            serve_response(&listener, "too large".into(), 413, "text/plain"),
            serve_response(&listener, terminal("next"), 200, "text/event-stream"),
            serve_response(&listener, terminal("reopened"), 200, "text/event-stream"),
        ]
    });
    let limits = AgentLimits::new(1, 16 * 1024 * 1024).unwrap();
    let identity = |session| SessionIdentity::new("visual-thread", session).unwrap();
    let mut agent = Agent::new(model(&base), limits, identity("first"))
        .with_thread_store(fixture.store())
        .unwrap();
    let input = TurnInput::with_attachments("image-input", "", vec![image()]).unwrap();
    assert!(
        agent
            .run_turn_with_steering(input, &TurnCancellation::new())
            .await
            .is_err()
    );
    assert_eq!(
        agent
            .run_turn("continue with text")
            .await
            .unwrap()
            .content(),
        "next"
    );
    drop(agent);
    let mut reopened = Agent::new(model(&base), limits, identity("reopened"))
        .with_thread_store(fixture.reopen())
        .unwrap();
    assert_eq!(
        reopened
            .run_turn("ordinary text after restart")
            .await
            .unwrap()
            .content(),
        "reopened"
    );
    drop(reopened);
    let captures = worker.join().unwrap();
    assert_eq!(captures.len(), 3);
    assert!(sdk_stream::has_images(&captures[0].1));
    for (_, body) in &captures[1..] {
        assert!(!sdk_stream::has_images(body));
        assert!(!body.to_string().contains("data:image"));
    }
    let durable = std::fs::read_to_string(fixture.0.join("thread.jsonl")).unwrap();
    assert!(!durable.contains("data:image"));
    assert!(!durable.contains("iVBORw0KGgo"));
    assert!(durable.contains("image_user_message_submitted"));
}

#[test]
fn actual_serialized_user_image_request_has_a_wire_byte_cap() {
    let image = image();
    let request = ModelRequest::new(
        "x".repeat(16 * 1024 * 1024),
        vec![HistoryEntry::UserMessageWithImages {
            content: "".into(),
            attachments: vec![image.reference().clone()],
        }],
        vec![],
    )
    .with_user_images(HashMap::from([(0, vec![image])]));
    assert!(
        matches!(sdk_stream::request_body(&request, &config().transport, SdkProvider::OpenAI),Err(error) if error.kind()==super::super::ModelErrorKind::RequestRejected)
    );
}

#[test]
fn format_evidence_is_shared_but_user_and_tool_roles_are_distinct() {
    let mut transport = config().transport;
    transport.base_url = "https://API.OPENAI.COM:443/v1".into();
    transport = transport.with_image_input(Some(super::super::ImageInputFormats {
        png: true,
        jpeg: false,
    }));
    let cfg = SdkModelConfig::new(SdkProvider::OpenAI, transport).unwrap();
    assert!(!ProductionModelConfig::Sdk(cfg.clone()).supports_user_images());
    assert!(sdk_stream::supports_mcp_images(
        &cfg.transport,
        cfg.provider
    ));
    let model = ProductionModel::Sdk(SdkModel::with_transport_url(
        cfg,
        true,
        false,
        reqwest::Url::parse("http://127.0.0.1:1/").unwrap(),
    ));
    assert!(!model.supports_user_images());
    assert!(model.supports_tool_images());
}

#[tokio::test]
async fn redirect_cannot_forward_user_image_body() {
    use std::io::{BufRead, BufReader, Read, Write};
    for protocol in [
        None,
        Some(ModelProtocol::ChatCompletions),
        Some(ModelProtocol::Responses),
    ] {
        let redirected = TcpListener::bind("127.0.0.1:0").unwrap();
        redirected.set_nonblocking(true).unwrap();
        let location = format!(
            "http://{}/never-receive-image",
            redirected.local_addr().unwrap()
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let mut model = if let Some(protocol) = protocol {
            let mut transport = config().transport;
            transport.base_url = format!("{base}/");
            ProductionModel::new(ProductionModelConfig::Custom(
                transport.with_protocol(protocol).with_image_input(Some(
                    super::super::ImageInputFormats {
                        png: true,
                        jpeg: true,
                    },
                )),
            ))
        } else {
            model(&base)
        };
        let worker = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut stream = BufReader::new(stream);
            let mut length = None;
            loop {
                let mut line = String::new();
                assert!(stream.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    length = Some(value.trim().parse::<usize>().unwrap());
                }
            }
            let mut body = vec![0; length.unwrap()];
            stream.read_exact(&mut body).unwrap();
            write!(stream.get_mut(), "HTTP/1.1 307 Temporary Redirect\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            serde_json::from_slice::<Value>(&body).unwrap()
        });
        let error = model.sample(request()).await.unwrap_err();
        assert!(sdk_stream::has_images(&worker.join().unwrap()));
        assert_eq!(
            redirected.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert_eq!(error.kind(), super::super::ModelErrorKind::RequestRejected);
        assert_eq!(
            error.facts(),
            Some(super::super::ModelFailureFacts::HttpStatus(307))
        );
        assert!(!error.is_retryable());
        assert!(!format!("{error:?}").contains("data:image"));
    }
}

#[test]
fn image_capability_comes_from_exact_provider_metadata_not_three_model_names() {
    assert!(ProductionModelConfig::supports_user_image_route(
        SdkProvider::OpenAI,
        ModelProtocol::Responses,
        "https://api.openai.com/v1",
        "gpt-4.1"
    ));
    for model in ["not-in-catalog", "gpt-3.5-turbo", "gpt-4.1-proxy"] {
        assert!(!ProductionModelConfig::supports_user_image_route(
            SdkProvider::OpenAI,
            ModelProtocol::Responses,
            "https://api.openai.com/v1",
            model
        ));
    }
}

#[tokio::test]
async fn steered_images_real_http_appear_once_at_next_request_not_initial_or_next_turn() {
    use super::super::configured::wire_tests::serve_response_using;
    let fixture = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/custom/v1", listener.local_addr().unwrap());
    let mut agent = Agent::new(
        model(&base),
        AgentLimits::new(1, 16 * 1024 * 1024).unwrap(),
        SessionIdentity::new("visual-thread", "session").unwrap(),
    )
    .with_thread_store(fixture.store())
    .unwrap();
    let steer = agent.turn_input_handle();
    let worker = std::thread::spawn(move || {
        let first = serve_response_using(&listener, 200, "text/event-stream", |request| {
            assert!(!sdk_stream::has_images(request));
            let turn = steer.active_turn_id().unwrap();
            steer
                .steer(
                    turn,
                    TurnInput::with_attachments("image-only", "", vec![image()]).unwrap(),
                )
                .unwrap();
            steer
                .steer(
                    turn,
                    TurnInput::with_attachments(
                        "image-text",
                        "same image, new occurrence",
                        vec![image()],
                    )
                    .unwrap(),
                )
                .unwrap();
            terminal("first")
        });
        vec![
            first,
            serve_response(
                &listener,
                terminal("after-images"),
                200,
                "text/event-stream",
            ),
            serve_response(&listener, terminal("new-turn"), 200, "text/event-stream"),
        ]
    });
    let result = agent
        .run_turn_with_steering(
            TurnInput::new("first", "work first").unwrap(),
            &TurnCancellation::new(),
        )
        .await
        .unwrap();
    assert_eq!(result.content(), "after-images");
    agent.run_turn("ordinary later text").await.unwrap();
    drop(agent);
    let captures = worker.join().unwrap();
    assert_eq!(captures.len(), 3);
    assert!(!sdk_stream::has_images(&captures[0].1));
    let body = &captures[1].1;
    let image_rows = body["input"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| {
            row["content"].is_array()
                && row["content"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|part| part["type"] == "input_image")
        })
        .collect::<Vec<_>>();
    assert_eq!(image_rows.len(), 2);
    for row in &image_rows {
        let images = row["content"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|part| part["type"] == "input_image")
            .collect::<Vec<_>>();
        assert_eq!(images.len(), 1);
        assert_eq!(images[0]["image_url"], image().data_url());
    }
    assert!(!sdk_stream::has_images(&captures[2].1));
    let log = std::fs::read_to_string(fixture.0.join("thread.jsonl")).unwrap();
    assert_eq!(log.matches("image_user_message_submitted").count(), 2);
    assert!(!log.contains("base64"));
    assert_eq!(
        fixture
            .reopen()
            .restored_history()
            .entries()
            .iter()
            .filter(|e| matches!(e, HistoryEntry::UserMessageWithImages { .. }))
            .count(),
        2
    );
}
