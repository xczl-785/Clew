use super::super::configured::wire_tests::{mock, sse};
use super::super::sdk_stream;
use super::*;
use crate::mcp::image::VerifiedMcpImage;
use crate::{
    CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, HistoryEntry, ProviderCallId,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::Duration;

fn transport(
    model: &str,
    base: &str,
    reasoning: super::super::ReasoningPolicy,
) -> ConfiguredModelConfig {
    ConfiguredModelConfig::new(
        model,
        base,
        ModelAuth::Bearer("fixture-secret".into()),
        Duration::from_secs(2),
        Duration::from_secs(3),
        512,
        json!({}),
    )
    .unwrap()
    .with_protocol(ModelProtocol::Responses)
    .with_reasoning(super::super::ReasoningOptions {
        dialect: None,
        policy: reasoning,
    })
    .unwrap()
}

fn fixture_model(
    model: &str,
    reasoning: super::super::ReasoningPolicy,
    base: &str,
) -> ProductionModel {
    let config = SdkModelConfig::new(
        SdkProvider::OpenAI,
        transport(model, "https://api.openai.com/v1", reasoning),
    )
    .unwrap();
    // Compile-time-only transport substitution. Eligibility still uses the exact
    // official config, and both HTTP clients use their actual production policies.
    let url = reqwest::Url::parse(&format!("{base}/")).unwrap();
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    ProductionModel::Sdk(SdkModel::with_transport_url(config, true, false, url))
}

fn png_fixture() -> VerifiedMcpImage {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[32, 64, 128]).unwrap();
    }
    VerifiedMcpImage::from_mcp("image/png", &STANDARD.encode(bytes)).unwrap()
}

fn history() -> ModelRequest {
    // Reused provider IDs must not attach this Turn's image to the earlier result.
    let mut entries = vec![HistoryEntry::UserMessage("inspect".into())];
    for (number, text) in [(1u64, "earlier text"), (2u64, "current text")] {
        let id = CallId::new(number);
        entries.push(HistoryEntry::FunctionCallBatch(FunctionCallBatch::new(
            vec![FunctionCall::new(
                id,
                ProviderCallId::new("call_reused"),
                "mcp__fixture__inspect",
                "{}",
            )],
        )));
        entries.push(HistoryEntry::FunctionCallOutput(
            FunctionCallOutput::success(id, text),
        ));
    }
    ModelRequest::new("system".into(), entries, vec![])
}

#[test]
fn model_capability_requires_responses_tool_encoding_and_model_evidence_not_official_url() {
    use super::super::ReasoningPolicy;
    let official = SdkProvider::OpenAI.endpoint();
    for (model, base, expected) in [
        ("gpt-6.2-astra", official, true),
        ("gpt-6.2-sol", official, true),
        ("gpt-5.4", "https://API.OPENAI.COM:443/v1", true),
        ("gpt-4.1", official, true),
        ("future-unknown-model", official, false),
        ("openai::gpt-5.4", official, false),
        ("gpt-5.4", "https://proxy.invalid/v1/", true),
        ("gpt-5.4", "https://api.openai.com:8443/v1/", true),
        ("gpt-5.4", "http://api.openai.com/v1/", true),
        ("gpt-5.4", "https://api.openai.com/other/v1/", true),
    ] {
        assert_eq!(
            sdk_stream::supports_mcp_images(
                &SdkModelConfig::new(
                    SdkProvider::OpenAI,
                    transport(model, base, ReasoningPolicy::ServiceDefault)
                )
                .unwrap()
                .transport,
                SdkProvider::OpenAI
            ),
            expected,
            "{model} {base}"
        );
    }
    let config = transport("gpt-5.4", official, ReasoningPolicy::Off);
    assert!(!sdk_stream::supports_mcp_images(
        &config,
        SdkProvider::OpenCodeGo
    ));
    assert!(!sdk_stream::supports_mcp_images(
        &config.clone().with_protocol(ModelProtocol::ChatCompletions),
        SdkProvider::OpenAI
    ));
    let custom = ProductionModel::new(ProductionModelConfig::Custom(config.clone()));
    assert!(!custom.supports_tool_images());
    let request = history().with_mcp_images(HashMap::from([(CallId::new(2), vec![png_fixture()])]));
    let custom_body =
        super::super::responses::configured_request_body(&request, &config, "gpt-5.4").unwrap();
    assert!(!sdk_stream::has_mcp_images(&custom_body));
    assert_eq!(
        custom_body["input"].as_array().unwrap().last().unwrap()["output"],
        "current text"
    );
    let proxy = transport(
        "gpt-5.4",
        "https://compatibility.invalid/v1/",
        ReasoningPolicy::Off,
    );
    let body = sdk_stream::request_body(&request, &proxy, SdkProvider::OpenAI).unwrap();
    assert!(!sdk_stream::has_mcp_images(&body));
    let chat_body = super::super::chat_wire::request_body(
        &request,
        "fixture",
        512,
        &json!({}),
        &super::super::ReasoningOptions::default(),
    )
    .unwrap();
    assert!(!chat_body.to_string().contains("data:image"));
    assert!(chat_body.to_string().contains("current text"));
}

#[tokio::test]
async fn verified_transport_posts_typed_mcp_images_on_original_call_and_reads_sse() {
    use super::super::ReasoningPolicy;
    for (name, reasoning) in [
        ("gpt-5.4", ReasoningPolicy::Off),
        ("gpt-6.2-astra", ReasoningPolicy::ServiceDefault),
    ] {
        let terminal = json!({"type":"response.completed","response":{"status":"completed","id":"fixture-reply","output":[{"type":"message","id":"msg","role":"assistant","content":[{"type":"output_text","text":"fixture answer","annotations":[]}]}],"usage":{"input_tokens":271,"output_tokens":12}}});
        let (base, worker) = mock(sse(terminal), 200);
        let mut model = fixture_model(name, reasoning, &base);
        let text_only = history();
        let image = png_fixture();
        let url = image.data_url();
        let request = text_only
            .clone()
            .with_mcp_images(HashMap::from([(CallId::new(2), vec![image])]));
        assert!(model.supports_tool_images());
        assert!(request.encoded_size_bytes() >= text_only.encoded_size_bytes() + url.len());
        assert_eq!(
            model.estimate_request_tokens(&request).unwrap()
                - model.estimate_request_tokens(&text_only).unwrap(),
            8192
        );
        assert!(!format!("{request:?}").contains("data:image"));
        assert!(!format!("{request:?}").contains("iVBORw0KGgo"));
        let sample = model.sample_with_usage(request).await.unwrap();
        assert_eq!(sample.into_parts().1.unwrap().input_tokens(), 271);
        let (headers, body) = worker.join().unwrap();
        assert!(headers.starts_with("POST /custom/v1/responses "));
        assert_eq!(body["model"], name);
        assert_eq!(body["store"], false);
        let input = body["input"].as_array().unwrap();
        assert_eq!(input.len(), 5);
        assert_eq!(input[1]["call_id"], input[2]["call_id"]);
        assert_eq!(input[2]["output"], "earlier text");
        assert_eq!(input[3]["call_id"], input[4]["call_id"]);
        assert_ne!(input[2]["call_id"], input[4]["call_id"]);
        assert_eq!(
            input[4]["output"],
            json!([
                {"type":"input_text","text":"current text"},
                {"type":"input_image","image_url":url,"detail":"high"},
            ])
        );
    }
}

#[tokio::test]
async fn redirect_cannot_forward_mcp_image_body() {
    assert_refuses_image_redirect(|base| {
        fixture_model("gpt-5.4", super::super::ReasoningPolicy::Off, base)
    })
    .await;
}

#[tokio::test]
async fn custom_tool_opt_in_cannot_forward_png_to_a_redirect() {
    assert_refuses_image_redirect(|base| {
        ProductionModel::new_fixed_target(ProductionModelConfig::Custom(
            transport("customer-model", base, super::super::ReasoningPolicy::Off)
                .with_tool_image_input(true),
        ))
    })
    .await;
}

async fn assert_refuses_image_redirect(target: impl FnOnce(&str) -> ProductionModel) {
    let redirected = TcpListener::bind("127.0.0.1:0").unwrap();
    redirected.set_nonblocking(true).unwrap();
    let location = format!("http://{}/unapproved", redirected.local_addr().unwrap());
    let first = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", first.local_addr().unwrap());
    let mut model = target(&base);
    let worker = std::thread::spawn(move || {
        let (stream, _) = first.accept().unwrap();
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
    let request = history().with_mcp_images(HashMap::from([(CallId::new(2), vec![png_fixture()])]));
    let error = model.sample(request).await.unwrap_err();
    assert!(sdk_stream::has_mcp_images(&worker.join().unwrap()));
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

#[tokio::test]
async fn custom_responses_tool_images_are_opt_in_without_user_images() {
    use super::super::ReasoningPolicy;
    let terminal = json!({"type":"response.completed","response":{"status":"completed","id":"fixture-reply","output":[{"type":"message","id":"msg","role":"assistant","content":[{"type":"output_text","text":"fixture answer","annotations":[]}]}],"usage":{"input_tokens":271,"output_tokens":12}}});
    let (base, worker) = mock(sse(terminal), 200);
    let config = transport("customer-model", &base, ReasoningPolicy::Off)
        .with_image_input(Some(super::super::ImageInputFormats::default()));
    let mut model = ProductionModel::new_fixed_target(ProductionModelConfig::Custom(
        config.clone().with_tool_image_input(true),
    ));
    assert!(model.supports_tool_images());
    assert!(!model.supports_user_images());
    let image = png_fixture();
    let original = image.data_url();
    let request = history().with_mcp_images(HashMap::from([(CallId::new(2), vec![image])]));
    let plain = history();
    assert_eq!(
        model.estimate_request_tokens(&request).unwrap()
            - model.estimate_request_tokens(&plain).unwrap(),
        8192
    );
    model.sample_with_usage(request.clone()).await.unwrap();
    let (_, body) = worker.join().unwrap();
    let inputs = body["input"].as_array().unwrap();
    assert_eq!(inputs[2]["output"], "earlier text");
    assert_eq!(inputs[4]["call_id"], inputs[3]["call_id"]);
    assert_eq!(
        inputs[4]["output"],
        json!([
            {"type":"input_text","text":"current text"},
            {"type":"input_image","image_url":original,"detail":"high"}
        ])
    );
    let user_only = ProductionModel::new_fixed_target(ProductionModelConfig::Custom(
        config
            .clone()
            .with_image_input(Some(super::super::ImageInputFormats {
                png: true,
                jpeg: true,
            })),
    ));
    assert!(user_only.supports_user_images());
    assert!(!user_only.supports_tool_images());
    let chat = ProductionModel::new_fixed_target(ProductionModelConfig::Custom(
        config
            .with_protocol(ModelProtocol::ChatCompletions)
            .with_tool_image_input(true),
    ));
    assert!(!chat.supports_tool_images());
}
