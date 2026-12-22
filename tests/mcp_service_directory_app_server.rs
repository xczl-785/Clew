//! Default stdio session: a configured Issues selection that still needs
//! GitHub sign-in is not confused with a ready account or a disabled plugin.
#[path = "fixtures/mcp/http.rs"]
mod http;

use clew::{
    app_server_client::{
        Client,
        wire::{Command, Frame, VERSION},
    },
    local_data_root::LocalDataRoot,
    mcp::McpGitHubToolset,
    plugins::{self, PluginOptions},
};
use http::{Reply, Server};
use serde_json::{Value, json};
use std::{fs, process::Stdio, time::Duration};
use tokio::{process::Command as Process, time::timeout};

#[tokio::test]
async fn issues_account_prompt_distinguishes_sign_in_from_disabled_in_default_stdio() {
    const QUESTION: &str = "Which GitHub account is active? Fixture question.";
    for enabled in [true, false] {
        let server = Server::listen(move |request| {
            if request.body["stream"] == true && request.body.to_string().contains(QUESTION) {
                let messages = request.body["messages"].as_array().unwrap();
                let note = messages
                    .iter()
                    .filter_map(|message| message["content"].as_str())
                    .find(|text| text.contains("MCP service directory changes"));
                if enabled {
                    let note = note.expect("signed-out GitHub selection did not reach the model");
                    let data: Value = note
                        .lines()
                        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                        .find(|data| data.get("clew_github").is_some())
                        .expect("bounded per-service scope update");
                    assert_eq!(data["clew_github"]["status"], "authentication_required");
                    assert_eq!(data["clew_github"]["toolsets"], json!(["issues"]));
                    assert_eq!(data["clew_github"]["account_lookup_available"], false);
                    assert!(!note.contains("api.githubcopilot.com"));
                } else {
                    assert!(note.is_none(), "a disabled plugin entered the directory");
                }
                assert!(request.body["tools"].as_array().unwrap().iter().all(|tool| {
                    let name = tool["function"]["name"].as_str().unwrap_or_default();
                    name != "tool_search" && !name.contains("clew_github")
                }));
            }
            let chunk = json!({"id":"fixture-answer","model":"fixture-model","object":"chat.completion.chunk",
                "created":1,"choices":[{"index":0,"delta":{"role":"assistant","content":"No account was verified."},"finish_reason":"stop"}]});
            Reply::sse(format!("data: {chunk}\n\ndata: [DONE]\n\n"))
        }).await;

        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let application = LocalDataRoot::new(root.join("home/.clew"));
        for dir in ["home/.clew", "repo", "temp"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let plugin = plugins::by_id("github").unwrap();
        for (relative, text) in plugin.package() {
            let file = plugin.directory(&application).join(relative);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        let options = PluginOptions {
            toolsets: Some(vec![McpGitHubToolset::Issues]),
            ..Default::default()
        };
        let config = root.join("home/.clew/config.json");
        fs::write(&config, json!({
            "permissions":{"mode":"ask","include_temp":false},
            "plugins":{"installed":{"github":{"enabled":enabled,"options":options}}},
            // Installed without a device credential: not an executable binding.
            "mcp":{"servers":{"clew_github":{"enabled":false,"owner":"plugin:github",
                "transport":"streamable_http","url":plugin.endpoint,
                "enabled_tools":plugin.tools(&options),"plugin_headers":plugin.headers(&options)}}},
            "models":{"default_profile":"fixture","services":{"fixture":{
                "backend":"custom","base_url":server.url("/v1"),"auth":{"type":"none"}}},
                "profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":"chat_completions",
                  "context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,
                  "compact_threshold_tokens":40960}}}
        }).to_string()).unwrap();
        let mut process = Process::new(env!("CARGO_BIN_EXE_clew"));
        process
            .args(["app-server", "--stdio", "--repo"])
            .arg(root.join("repo"))
            .arg("--config")
            .arg(&config)
            .current_dir(root.join("repo"))
            .env("HOME", root.join("home"))
            .env("USERPROFILE", root.join("home"))
            .env("LOCALAPPDATA", root.join("home"))
            .env("XDG_DATA_HOME", root.join("home"))
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .env("TMPDIR", root.join("temp"))
            .env("CLEW_LANG", "en")
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut client = Client::spawn(process, 256).unwrap();
        timeout(Duration::from_secs(15), async {
            client
                .request(Command::Hello { version: VERSION })
                .await
                .unwrap();
            client
                .request(Command::Start {
                    desktop_user: false,
                    skills: vec![],
                    input_id: "account-scope".into(),
                    text: QUESTION.into(),
                })
                .await
                .unwrap();
            loop {
                if let Frame::Event { event, .. } = client.next_event().await.unwrap()
                    && event["type"] == "turn_result"
                {
                    assert_eq!(event["outcome"], "completed", "{enabled}: {event}");
                    break;
                }
            }
            client.close().await.unwrap();
        })
        .await
        .unwrap();
        assert!(server.requests().iter().any(|request| {
            request.body["stream"] == true && request.body.to_string().contains(QUESTION)
        }));
    }
}
