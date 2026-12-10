use super::*;
use clew::{
    Agent, AgentLimits, Model, ModelProtocol, ProductionModel, ProductionModelConfig, ScriptedTool,
    SessionIdentity, ToolResult,
};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

const FIXTURE_MODEL: &str = "qa-opaque-test-model";

struct NoUserVault;
impl CredentialStore for NoUserVault {
    fn read(&self, reference: &str) -> Result<Option<String>, String> {
        assert_eq!(reference, "anthropic-fixture");
        Ok(Some("never-real-test-key".to_owned()))
    }
    fn create(&self, _: &str) -> Result<String, String> {
        panic!("don't touch actual credentials");
    }
    fn delete(&self, _: &str) -> Result<(), String> {
        panic!("don't touch actual credentials");
    }
}

fn record(context: serde_json::Value) -> crate::model_catalog::CatalogModel {
    let mut entry = crate::model_catalog::parse(&json!({"data":[{
        "id":FIXTURE_MODEL,"display_name":"Fixture Claude","input_modalities":context
    }]}))
    .unwrap()
    .remove(0);
    use crate::model_facts::{AnthropicThinkingModes, Evidence, Support};
    entry.metadata.thinking = Evidence::new(Support::Supported, "fixture authenticated catalog");
    entry.metadata.anthropic_thinking_modes = Some(AnthropicThinkingModes {
        adaptive: Some(true),
        enabled: Some(false),
        disabled: Some(false),
    });
    entry.effort = Some(crate::model_facts::CapabilityMetadata {
        levels: vec!["low".to_owned(), "xhigh".to_owned()],
        default_level: None,
    });
    entry
}

fn seed_evidence(store: &ConfigStore, service: &str, model: crate::model_catalog::CatalogModel) {
    let snapshot = read(store).unwrap();
    let doc = snapshot.document.as_ref().unwrap();
    let mut memory = store
        .desktop_model_memory()
        .unwrap_or_else(|| crate::model_memory::ModelMemory::empty().unwrap());
    let mut scope =
        crate::model_catalog::CatalogScope::of(&doc.models.services[service], &NoUserVault)
            .unwrap();
    scope.protocol = doc.models.native_catalog_protocol(service);
    memory.catalogs.insert(
        service.into(),
        crate::model_memory::Catalog {
            scope: memory.catalog_scope(store.path(), service, &scope),
            updated_at_unix_seconds: Some(30),
            models: vec![model],
        },
    );
    let before_state = store.load_model_state().unwrap();
    let before_cache = store.load_model_cache().unwrap();
    store
        .save_model_state(
            &snapshot,
            before_state.as_deref(),
            &memory.encode().unwrap(),
        )
        .unwrap();
    store
        .save_model_cache(
            &snapshot,
            before_cache.as_deref(),
            &memory.encode_cache().unwrap(),
        )
        .unwrap();
}

#[test]
fn official_sdk_settings_stay_fixed_and_share_scoped_capture_reasoning_and_saved_identity() {
    let temp = tempfile::tempdir().unwrap();
    let root = LocalDataRoot::new(temp.path());
    let store = config_store(&root, None).unwrap();
    let state = inspect(&root, None).unwrap();
    let offered = state["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|provider| provider["backend"] == "anthropic_sdk")
        .unwrap();
    assert_eq!(offered["protocols"], json!(["anthropic_messages"]));
    assert_eq!(offered["baseUrl"], "https://api.anthropic.com/v1/");
    assert_eq!(offered["protocolAutomatic"], false);
    let service_draft = |value| serde_json::from_value::<ServiceDraft>(value).unwrap();
    let profile_draft = |value| serde_json::from_value::<Draft>(value).unwrap();
    assert_eq!(save_service(&root, None, state["version"].as_str().unwrap(),
        service_draft(json!({"backend":"anthropic_sdk","serviceName":"Fixture","baseUrl":"https://not-anthropic.example/v1",
        "auth":{"kind":"environment","variable":"CLEW_ANTHROPIC_UNUSED_KEY"}}))).unwrap_err(), "invalid_model_setup");
    let saved = save(&root, None, state["version"].as_str().unwrap(), profile_draft(json!({
        "backend":"anthropic_sdk","serviceName":"Fixture","model":FIXTURE_MODEL,"protocol":"anthropic_messages",
        "auth":{"kind":"environment","variable":"CLEW_ANTHROPIC_UNUSED_KEY"}
    }))).unwrap();
    let profile = saved["savedProfileId"].as_str().unwrap();
    let service = saved["savedServiceId"].as_str().unwrap();
    let state = read(&store).unwrap();
    let mut doc = state.document.as_ref().unwrap().clone();
    doc.models.services.get_mut(service).unwrap().auth = Authentication::LocalCredential {
        reference: "anthropic-fixture".into(),
    };
    store.save(&state, &doc).unwrap();
    let active = |policy| {
        let app = AppConfig::from_document_text(&read(&store).unwrap().document.unwrap()).unwrap();
        ModelSnapshot::prepare_with_credentials(
            app.resolve_model_with_reasoning(profile, &policy)
                .unwrap()
                .with_config_source(store.path()),
            &NoUserVault,
        )
    };
    let unknown = active(ReasoningPolicy::ServiceDefault).unwrap();
    assert!(!unknown.config.supports_user_images() && !unknown.config.supports_tool_images());
    assert!(
        crate::model_management::desktop_working_model(&unknown.model)
            .get("userImages")
            .is_none()
    );
    seed_evidence(&store, service, record(json!(["text", "image"])));
    let selected = active(ReasoningPolicy::Enabled {
        effort: Some("xhigh".into()),
    })
    .unwrap();
    assert!(selected.config.supports_user_images() && selected.config.supports_tool_images());
    assert_eq!(
        crate::model_management::desktop_working_model(&selected.model)["userImages"],
        true
    );
    assert!(!selected.config.capabilities().incremental_tool_declarations);
    assert!(!selected.config.capabilities().mcp_tool_dispatch);
    assert!(
        matches!(&selected.config, ProductionModelConfig::Anthropic(cfg) if cfg.base_url() == "https://api.anthropic.com/v1/")
    );
    assert!(
        active(ReasoningPolicy::Enabled {
            effort: Some("high".into())
        })
        .is_err()
    );
    assert!(active(ReasoningPolicy::Off).is_err());
    let saved_identity = serde_json::to_value(selected.saved_identity()).unwrap();
    assert_eq!(saved_identity["protocol"], "anthropic_messages");
    let restored: clew::subagent_catalog::SavedModelIdentity =
        serde_json::from_value(saved_identity).unwrap();
    assert_eq!(restored.protocol, ModelProtocol::AnthropicMessages);
    assert_eq!(restored.profile_name, profile);
    assert_eq!(restored.service_id, service);
    assert_eq!(restored.reasoning, selected.model.reasoning);
    let mut no_thinking = record(json!(["text"]));
    no_thinking.metadata.thinking.state = crate::model_facts::Support::Unsupported;
    no_thinking
        .metadata
        .anthropic_thinking_modes
        .as_mut()
        .unwrap()
        .disabled = Some(true);
    seed_evidence(&store, service, no_thinking);
    assert!(active(ReasoningPolicy::Off).is_ok());
    assert!(active(ReasoningPolicy::Enabled { effort: None }).is_err());
    let disabled = active(ReasoningPolicy::ServiceDefault).unwrap();
    assert!(!disabled.config.supports_user_images() && !disabled.config.supports_tool_images());
    assert!(
        crate::model_management::desktop_working_model(&disabled.model)
            .get("userImages")
            .is_none()
    );
}

fn serve_request(socket: TcpStream, content_type: &str, payload: &str) -> (Vec<String>, String) {
    // Do not inherit a nonblocking listener's mode on macOS.
    socket.set_nonblocking(false).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut peer = BufReader::new(socket);
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        assert_ne!(peer.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        headers.push(line.trim_end().to_owned());
    }
    let n: usize = headers
        .iter()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().unwrap())
        })
        .unwrap_or(0);
    let mut body = vec![0; n];
    peer.read_exact(&mut body).unwrap();
    write!(
        peer.get_mut(),
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        content_type,
        payload.len(),
        payload
    )
    .unwrap();
    (headers, String::from_utf8(body).unwrap())
}

#[tokio::test]
async fn custom_messages_saved_picker_and_reasoning_reach_real_anthropic_wire() {
    let temp = tempfile::tempdir().unwrap();
    let root = LocalDataRoot::new(temp.path());
    let store = config_store(&root, None).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let initial = inspect(&root, None).unwrap();
    let save_body = json!({
        "backend":"custom","serviceName":"Fixture relay","baseUrl":format!("http://{addr}/qa/v1"),
        "model":FIXTURE_MODEL,"protocol":"anthropic_messages","auth":{"kind":"none"},
        "imageInput":"disabled","toolImageInput":true
    });
    let result = save(
        &root,
        None,
        initial["version"].as_str().unwrap(),
        serde_json::from_value(save_body).unwrap(),
    )
    .unwrap();
    let profile = result["savedProfileId"].as_str().unwrap();
    let service = result["savedServiceId"].as_str().unwrap();
    let snapshot = read(&store).unwrap();
    let document = snapshot.document.unwrap();
    let settings = AppConfig::from_document_text(&document).unwrap();
    let configured = settings
        .resolve_model_text(Some(profile))
        .unwrap()
        .with_config_source(store.path());
    let before = ModelSnapshot::prepare_with_credentials(configured, &NoUserVault).unwrap();
    assert!(!before.config.supports_user_images() && before.config.supports_tool_images());
    let catalog = json!({"data":[{
        "type":"model","id":FIXTURE_MODEL,"display_name":"Fixture Claude",
        "capabilities":{"image_input":{"supported":true}, "thinking":{"supported":true,"types":{"adaptive":{"supported":true},"enabled":{"supported":false},"disabled":{"supported":false}}},
        "effort":{"supported":true,"low":{"supported":true},"xhigh":{"supported":true}}}
    }], "has_more": false }).to_string();
    let final_text = [
        json!({"type":"message_start","message":{"id":"msg_synthetic","type":"message","role":"assistant","content":[],"stop_reason":null,"usage":{"input_tokens":2,"output_tokens":0}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":"validated configured Messages"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":3}}),
        json!({"type":"message_stop"})
    ].into_iter().map(|value| format!("data: {value}\n\n")).collect::<String>();
    listener.set_nonblocking(true).unwrap();
    let peer = std::thread::spawn(move || {
        let take = || {
            let until = std::time::Instant::now() + Duration::from_secs(12);
            loop {
                match listener.accept() {
                    Ok((socket, _)) => return socket,
                    Err(err)
                        if err.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < until =>
                    {
                        std::thread::sleep(Duration::from_millis(10))
                    }
                    Err(err) => panic!("expected configured loopback request: {err}"),
                }
            }
        };
        let discovery = serve_request(take(), "application/json", &catalog);
        let generation = serve_request(take(), "text/event-stream", &final_text);
        (discovery, generation)
    });
    let mut manager = ModelManagement::new_desktop(store.clone(), read(&store).unwrap());
    manager
        .execute(Command::DiscoverService(service.to_owned()))
        .unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(8);
    loop {
        manager.poll();
        if manager.accepted_catalog_models(service).is_some() {
            break;
        }
        assert!(
            std::time::Instant::now() < until,
            "Custom Messages discovery must publish"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let page = inspect(&root, None).unwrap();
    let observed = &page["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == profile)
        .unwrap();
    assert_eq!(observed["protocol"], "anthropic_messages");
    assert_eq!(observed["reasoningLevels"], json!(["low", "xhigh"]));
    let mut auto_doc = document.clone();
    auto_doc
        .models
        .profiles
        .get_mut(profile)
        .unwrap()
        .image_input = ImageInputPolicy::Auto;
    let cold = |doc: &crate::app_config::ConfigFile| {
        AppConfig::from_document_text(doc)
            .unwrap()
            .resolve_model_text(Some(profile))
            .unwrap()
            .with_config_source(store.path())
    };
    let initial = crate::model_management::desktop_working_model(&cold(&auto_doc));
    assert_eq!(initial["userImagesPending"], true);
    assert!(initial.get("userImages").is_none());
    // A mixed Custom service no longer consumes that old native-only cache
    // even though the particular selected profile still speaks Messages.
    let mut chat = auto_doc.models.profiles[profile].clone();
    chat.protocol = "chat_completions".into();
    chat.reasoning = ReasoningPolicy::Off;
    auto_doc.models.profiles.insert("fixture-chat".into(), chat);
    let mixed = cold(&auto_doc);
    assert!(
        crate::model_management::desktop_working_model(&mixed)
            .get("userImagesPending")
            .is_none()
    );
    let mixed = ModelSnapshot::prepare_with_credentials(mixed, &NoUserVault).unwrap();
    assert!(!mixed.config.supports_user_images());

    let chosen = settings
        .resolve_model_with_reasoning(
            profile,
            &ReasoningPolicy::Enabled {
                effort: Some("xhigh".into()),
            },
        )
        .unwrap()
        .with_config_source(store.path());
    let selected = ModelSnapshot::prepare_with_credentials(chosen, &NoUserVault).unwrap();
    assert!(!selected.config.supports_user_images() && selected.config.supports_tool_images());
    let model = ProductionModel::new(selected.config);
    assert!(!model.supports_incremental_tool_declarations());
    let mut agent = Agent::with_tool_executor(
        model,
        ScriptedTool::from_results(Vec::<ToolResult>::new()),
        AgentLimits::new(3, 1024 * 1024).unwrap(),
        SessionIdentity::new("qa-anthropic-thread", "qa-anthropic-session").unwrap(),
    );
    assert_eq!(
        agent.run_turn("Read the fixture").await.unwrap().content(),
        "validated configured Messages"
    );
    let ((catalog_headers, catalog_body), (generation_headers, payload)) = peer.join().unwrap();
    assert!(catalog_headers[0].starts_with("GET /qa/v1/models?") && catalog_body.is_empty());
    assert!(generation_headers[0].starts_with("POST /qa/v1/messages "));
    for headers in [&catalog_headers, &generation_headers] {
        assert!(
            headers
                .iter()
                .any(|line| line == "anthropic-version: 2026-10-21")
        );
        assert!(
            !headers
                .iter()
                .any(|line| line.starts_with("x-api-key:") || line.starts_with("authorization:"))
        );
    }
    let wire: Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(wire["model"], FIXTURE_MODEL);
    assert_eq!(wire["thinking"], json!({"type":"adaptive"}));
    assert_eq!(wire["output_config"]["effort"], "xhigh");
    assert!(wire.get("additional_tools").is_none());
    let reopened = inspect(&root, None).unwrap();
    save_service(
        &root,
        None,
        reopened["version"].as_str().unwrap(),
        serde_json::from_value(json!({
            "serviceId": service, "baseUrl":"http://127.0.0.1:1/other/v1",
            "auth":{"kind":"none"}, "confirmShared":true
        }))
        .unwrap(),
    )
    .unwrap();
    let document = read(&store).unwrap().document.unwrap();
    assert!(!document.models.profiles[profile].tool_image_input);
    let changed = AppConfig::from_document_text(&document)
        .unwrap()
        .resolve_model_text(Some(profile))
        .unwrap()
        .with_config_source(store.path());
    let changed = ModelSnapshot::prepare_with_credentials(changed, &NoUserVault).unwrap();
    assert!(!changed.config.supports_tool_images());
}
