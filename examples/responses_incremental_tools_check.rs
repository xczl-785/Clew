//! Explicit live probe for append-only Responses function declarations.
use std::{error::Error, path::PathBuf, time::Duration};

use clew::siwc_auth::{ConnectionStatus, SiwcConnection, list_connections};
use serde_json::{Value, json};

#[path = "../src/credentials.rs"]
#[allow(dead_code, unused_imports)]
mod credentials;

const ENDPOINT: &str = "https://api.openai.com/v1/responses";
const TOOL: &str = "incremental_probe";

fn declaration(namespace: Option<&str>, name: &str, required: &str, value: &str) -> Value {
    let function = json!({
        "type": "function", "name": name,
        "description": format!("Pass {value} in {required} to validate the request."),
        "strict": true,
        "parameters": {"type": "object", "properties": {
            (required): {"type": "string", "enum": [value]}
        }, "required": [required], "additionalProperties": false}
    });
    let tool = match namespace {
        None => function,
        Some(name) => json!({"type":"namespace", "name":name,
            "description":"Read-only protocol probe", "tools":[function]}),
    };
    json!({"type":"additional_tools", "role":"developer", "tools":[tool]})
}

fn request_body(model: &str, input: &[Value], keep_top_level: bool) -> Value {
    let mut body = json!({"model": model, "input": input, "stream": true, "store": false});
    if keep_top_level {
        body["tools"] = input[0]["tools"].clone();
        body["input"] = json!(&input[1..]);
        body["prompt_cache_key"] = json!(format!("cba-probe-{}", std::process::id()));
    }
    body
}

async fn sample(
    client: &clew::HttpClient,
    endpoint: &str,
    token: &str,
    model: &str,
    phase: &str,
    input: &[Value],
    keep_top_level: bool,
) -> Result<Value, Box<dyn Error>> {
    let response = client
        .send(client.post(endpoint).bearer_auth(token).json(&request_body(
            model,
            input,
            keep_top_level,
        )))
        .await?;
    let status = response.status();
    let body = response.text().await?;
    if !status.is_success() {
        let details = serde_json::from_str::<Value>(&body).unwrap_or(Value::Null);
        let code = details["error"]["code"]
            .as_str()
            .filter(|code| {
                code.len() <= 64 && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
            .unwrap_or("unknown");
        let param = details["error"]["param"]
            .as_str()
            .filter(|param| {
                param.len() <= 64
                    && param
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_[].".contains(&b))
            })
            .unwrap_or("unknown");
        return Err(format!("{phase}: HTTP {status}, code={code}, param={param}").into());
    }
    let completed = completed_response(phase, &body)?;
    if keep_top_level {
        let usage = &completed["usage"];
        println!(
            "{phase}: cached {}, input {}",
            usage["input_tokens_details"]["cached_tokens"], usage["input_tokens"]
        );
    }
    Ok(completed)
}

fn completed_response(phase: &str, body: &str) -> Result<Value, Box<dyn Error>> {
    for line in body.lines().filter_map(|line| line.strip_prefix("data: ")) {
        let Ok(frame) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match frame["type"].as_str() {
            Some("response.completed") => return Ok(frame["response"].clone()),
            Some("response.failed" | "response.incomplete" | "error") => {
                return Err(format!("{phase}: inference did not complete").into());
            }
            _ => {}
        }
    }
    Err(format!("{phase}: no completion event").into())
}

fn require_call(
    response: &Value,
    namespace: Option<&str>,
    expected: Value,
) -> Result<Value, Box<dyn Error>> {
    let call = response["output"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|item| {
            item["type"] == "function_call"
                && item["name"] == TOOL
                && item["namespace"].as_str() == namespace
        })
        .ok_or("model did not use the appended tool")?;
    let call_id = call["call_id"].as_str().ok_or("missing call id")?;
    let arguments = call["arguments"].as_str().ok_or("missing arguments")?;
    if serde_json::from_str::<Value>(arguments)? != expected {
        return Err("model did not use the expected schema".into());
    }
    let mut item = json!({"type": "function_call", "name": TOOL,
        "call_id": call_id, "arguments": arguments});
    if let Some(namespace) = namespace {
        item["namespace"] = json!(namespace);
    }
    Ok(item)
}

fn require_text(response: &Value, expected: &str) -> Result<(), Box<dyn Error>> {
    let found = response["output"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"] == "message")
        .flat_map(|item| item["content"].as_array().into_iter().flatten())
        .any(|part| {
            part["type"] == "output_text"
                && part["text"]
                    .as_str()
                    .is_some_and(|text| text.trim() == expected)
        });
    if !found {
        return Err("model did not return the expected text".into());
    }
    Ok(())
}

async fn run() -> Result<(), Box<dyn Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let (model, token, namespace, keep_top_level) = match args.as_slice() {
        [flag, model] if flag == "--api" => (model, std::env::var("OPENAI_API_KEY")?, None, false),
        [flag, model] if flag == "--api-replace-top-level" => {
            let token = std::env::var("OPENAI_API_KEY")?;
            let client = probe_client()?;
            return verify_top_level_replacement(&client, ENDPOINT, &token, model).await;
        }
        [flag, path, model] if flag == "--stored-api-replace-top-level" => {
            let token = stored_openai_key(path, model)?;
            let client = probe_client()?;
            return verify_top_level_replacement(&client, ENDPOINT, &token, model).await;
        }
        [flag, path, model] if flag == "--stored-api-legacy" => (model, stored_openai_key(path, model)?, None, true),
        [flag, path, model] if flag == "--siwc" => {
            let root = PathBuf::from(path);
            let mut ready = list_connections(&root)?.into_iter().filter(|connection| connection.status == ConnectionStatus::Ready);
            let account = ready.next().ok_or("no authorized SIWC account")?;
            if ready.next().is_some() {
                return Err("use an isolated store containing one authorized SIWC account".into());
            }
            let connection = SiwcConnection::new(root, account.registration_id)?;
            (model, connection.access_token().await?, Some("functions"), false)
        }
        _ => return Err("usage: responses_incremental_tools_check --api <model> | --api-replace-top-level <model> | --stored-api-legacy <config> <model> | --stored-api-replace-top-level <config> <model> | --siwc <account-root> <model>".into()),
    };

    let client = probe_client()?;
    verify_sequence(&client, ENDPOINT, &token, model, namespace, keep_top_level).await
}

fn probe_client() -> Result<clew::HttpClient, reqwest::Error> {
    clew::http_client_builder()
        .timeout(Duration::from_secs(55))
        .no_redirects()
        .build()
}

fn stored_openai_key(path: &str, model: &str) -> Result<String, Box<dyn Error>> {
    use credentials::{CredentialStore, SystemCredentials};
    let document: Value = serde_json::from_reader(std::fs::File::open(path)?)?;
    let profiles = document["models"]["profiles"]
        .as_object()
        .ok_or("profiles unavailable")?;
    let mut references = profiles
        .values()
        .filter(|profile| profile["model"] == model && profile["protocol"] == "responses")
        .filter_map(|profile| {
            let service = &document["models"]["services"][profile["service"].as_str()?];
            (service["backend"] == "openai_sdk"
                && matches!(
                    service["base_url"]
                        .as_str()
                        .map(|url| url.trim_end_matches('/')),
                    None | Some("") | Some("https://api.openai.com/v1")
                )
                && service["auth"]["type"] == "local_credential")
                .then(|| service["auth"]["reference"].as_str())
                .flatten()
        })
        .collect::<std::collections::BTreeSet<_>>();
    if references.len() != 1 {
        return Err("expected one stored official OpenAI SDK credential for this model".into());
    }
    SystemCredentials
        .read(references.pop_first().unwrap())?
        .ok_or_else(|| "stored OpenAI API credential unavailable".into())
}

async fn verify_sequence(
    client: &clew::HttpClient,
    endpoint: &str,
    token: &str,
    model: &str,
    namespace: Option<&str>,
    keep_top_level: bool,
) -> Result<(), Box<dyn Error>> {
    let mut input = vec![declaration(
        namespace,
        "initial_probe",
        "baseline",
        "initial",
    )];
    if keep_top_level {
        let reference = (0..180)
            .map(|i| format!("Fixture record {i} uses test label {i:03}.\n"))
            .collect::<String>();
        input.push(json!({"role":"developer", "content":reference}));
    }
    input.push(json!({"role":"user", "content":"Reply exactly READY without calling any tool."}));
    require_text(
        &sample(
            client,
            endpoint,
            token,
            model,
            "initial",
            &input,
            keep_top_level,
        )
        .await?,
        "READY",
    )?;
    input.push(json!({"role":"assistant", "content":"READY"}));
    println!("Initial declaration accepted");

    input.push(declaration(namespace, TOOL, "label", "first"));
    input.push(json!({"role":"user", "content":"Call incremental_probe now with label first. Do not answer before the tool returns."}));
    let response = sample(
        client,
        endpoint,
        token,
        model,
        "append",
        &input,
        keep_top_level,
    )
    .await?;
    let call = require_call(&response, namespace, json!({"label":"first"}))?;
    let result = json!({"type":"function_call_output", "call_id":call["call_id"], "output":"Clew-PROBE-391"});
    input.extend([
        call,
        result,
        json!({"role":"user", "content":"Reply with the exact tool output and nothing else."}),
    ]);
    require_text(
        &sample(
            client,
            endpoint,
            token,
            model,
            "tool output",
            &input,
            keep_top_level,
        )
        .await?,
        "Clew-PROBE-391",
    )?;
    println!("Appended declaration was called and its output consumed");

    input.push(json!({"role":"assistant", "content":"Clew-PROBE-391"}));
    input.push(declaration(namespace, TOOL, "revision", "second"));
    input.push(json!({"role":"user", "content":"Call incremental_probe again, using its latest definition. Set revision to second. Do not answer before the tool returns."}));
    let response = sample(
        client,
        endpoint,
        token,
        model,
        "replace schema",
        &input,
        keep_top_level,
    )
    .await?;
    require_call(&response, namespace, json!({"revision":"second"}))?;
    println!("A tool originally introduced via additional_tools used its updated schema");
    Ok(())
}

async fn verify_top_level_replacement(
    client: &clew::HttpClient,
    endpoint: &str,
    token: &str,
    model: &str,
) -> Result<(), Box<dyn Error>> {
    let mut input = vec![
        declaration(None, TOOL, "label", "first"),
        json!({"role":"user","content":"Call incremental_probe with label first."}),
    ];
    let baseline = sample(
        client,
        endpoint,
        token,
        model,
        "top-level baseline",
        &input,
        true,
    )
    .await?;
    let call = require_call(&baseline, None, json!({"label":"first"}))?;
    let result =
        json!({"type":"function_call_output","call_id":call["call_id"],"output":"Clew-PROBE-391"});
    input.extend([
        call,
        result,
        declaration(None, TOOL, "revision", "second"),
        json!({"role":"user","content":"Call incremental_probe using the latest schema, with revision second."}),
    ]);
    let replaced = sample(
        client,
        endpoint,
        token,
        model,
        "replace top-level schema",
        &input,
        true,
    )
    .await?;
    if require_call(&replaced, None, json!({"label":"first"})).is_ok() {
        return Err("the model used the original top-level schema and value".into());
    }
    require_call(&replaced, None, json!({"revision":"second"}))?;
    println!("A tool originally declared at top level used its updated schema");
    Ok(())
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    match run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    fn answer(text: &str) -> Value {
        json!({"type":"message", "content":[{"type":"output_text", "text":text}]})
    }

    fn call(namespace: Option<&str>, id: &str, arguments: Value) -> Value {
        let mut result = json!({"type":"function_call", "name":TOOL,
            "call_id":id, "arguments":arguments.to_string()});
        if let Some(namespace) = namespace {
            result["namespace"] = json!(namespace);
        }
        result
    }

    #[tokio::test]
    async fn actual_http_bodies_preserve_prefix_and_match_call_output() {
        for namespace in [None, Some("functions")] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = format!("http://{}/v1/responses", listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                let mut requests = Vec::<Value>::new();
                for output in [
                    answer("READY"),
                    call(namespace, "call_first", json!({"label":"first"})),
                    answer("Clew-PROBE-391"),
                    call(namespace, "call_second", json!({"revision":"second"})),
                ] {
                    let (stream, _) = listener.accept().await.unwrap();
                    let mut stream = BufReader::new(stream);
                    let mut length = None;
                    loop {
                        let mut header = String::new();
                        assert_ne!(stream.read_line(&mut header).await.unwrap(), 0);
                        if header == "\r\n" {
                            break;
                        }
                        if let Some(value) =
                            header.to_ascii_lowercase().strip_prefix("content-length:")
                        {
                            length = Some(value.trim().parse().unwrap());
                        }
                    }
                    let mut body = vec![0; length.unwrap()];
                    stream.read_exact(&mut body).await.unwrap();
                    requests.push(serde_json::from_slice(&body).unwrap());
                    let event =
                        json!({"type":"response.completed", "response":{"output":[output]}});
                    let body = format!("data: {event}\n\n");
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    stream.get_mut().write_all(reply.as_bytes()).await.unwrap();
                }
                requests
            });
            let client = reqwest::Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(5))
                .build()
                .unwrap();
            verify_sequence(
                &client.into(),
                &endpoint,
                "synthetic",
                "fixture",
                namespace,
                false,
            )
            .await
            .unwrap();
            let requests = server.await.unwrap();
            for request in &requests {
                assert_eq!(request["store"], false);
                assert_eq!(request["stream"], true);
                assert!(request.get("tools").is_none());
            }
            let items: Vec<_> = requests
                .iter()
                .map(|request| request["input"].as_array().unwrap())
                .collect();
            for pair in items.windows(2) {
                assert!(pair[1].starts_with(pair[0]));
            }
            assert_eq!(items[1][3], declaration(namespace, TOOL, "label", "first"));
            assert_eq!(
                items[2][5],
                call(namespace, "call_first", json!({"label":"first"}))
            );
            assert_eq!(items[2][6]["call_id"], "call_first");
            assert_eq!(
                items[3][9],
                declaration(namespace, TOOL, "revision", "second")
            );
        }
    }
}
