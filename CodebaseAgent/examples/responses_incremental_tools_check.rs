//! Explicit live probe for append-only Responses function declarations.
use std::{error::Error, path::PathBuf, time::Duration};

use codebase_agent::siwc_auth::{ConnectionStatus, SiwcConnection, list_connections};
use serde_json::{Value, json};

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

fn request_body(model: &str, input: &[Value]) -> Value {
    json!({"model": model, "input": input, "stream": true, "store": false})
}

async fn sample(
    client: &reqwest::Client,
    endpoint: &str,
    token: &str,
    model: &str,
    phase: &str,
    input: &[Value],
) -> Result<Value, Box<dyn Error>> {
    let response = client
        .post(endpoint)
        .bearer_auth(token)
        .json(&request_body(model, input))
        .send()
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
    completed_response(phase, &body)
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
    let (model, token, namespace) = match args.as_slice() {
        [flag, model] if flag == "--api" => (model, std::env::var("OPENAI_API_KEY")?, None),
        [flag, path, model] if flag == "--siwc" => {
            let root = PathBuf::from(path);
            let mut ready = list_connections(&root)?.into_iter().filter(|connection| connection.status == ConnectionStatus::Ready);
            let account = ready.next().ok_or("no authorized SIWC account")?;
            if ready.next().is_some() {
                return Err("use an isolated store containing one authorized SIWC account".into());
            }
            let connection = SiwcConnection::new(root, account.registration_id)?;
            (model, connection.access_token().await?, Some("functions"))
        }
        _ => return Err("usage: responses_incremental_tools_check --api <model> | --siwc <account-root> <model>".into()),
    };

    let client = codebase_agent::http_client_builder()
        .timeout(Duration::from_secs(55))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    verify_sequence(&client, ENDPOINT, &token, model, namespace).await
}

async fn verify_sequence(
    client: &reqwest::Client,
    endpoint: &str,
    token: &str,
    model: &str,
    namespace: Option<&str>,
) -> Result<(), Box<dyn Error>> {
    let mut input = vec![
        declaration(namespace, "initial_probe", "baseline", "initial"),
        json!({"role":"user", "content":"Reply exactly READY without calling any tool."}),
    ];
    require_text(
        &sample(client, endpoint, token, model, "initial", &input).await?,
        "READY",
    )?;
    input.push(json!({"role":"assistant", "content":"READY"}));
    println!("Initial declaration accepted");

    input.push(declaration(namespace, TOOL, "label", "first"));
    input.push(json!({"role":"user", "content":"Call incremental_probe now with label first. Do not answer before the tool returns."}));
    let response = sample(client, endpoint, token, model, "append", &input).await?;
    let call = require_call(&response, namespace, json!({"label":"first"}))?;
    let result =
        json!({"type":"function_call_output", "call_id":call["call_id"], "output":"CBA-PROBE-391"});
    input.extend([
        call,
        result,
        json!({"role":"user", "content":"Reply with the exact tool output and nothing else."}),
    ]);
    require_text(
        &sample(client, endpoint, token, model, "tool output", &input).await?,
        "CBA-PROBE-391",
    )?;
    println!("Appended declaration was called and its output consumed");

    input.push(json!({"role":"assistant", "content":"CBA-PROBE-391"}));
    input.push(declaration(namespace, TOOL, "revision", "second"));
    input.push(json!({"role":"user", "content":"Call incremental_probe again, using its latest definition. Set revision to second. Do not answer before the tool returns."}));
    let response = sample(client, endpoint, token, model, "replace schema", &input).await?;
    require_call(&response, namespace, json!({"revision":"second"}))?;
    println!("Same-name declaration used the updated schema");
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
                    answer("CBA-PROBE-391"),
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
            verify_sequence(&client, &endpoint, "synthetic", "fixture", namespace)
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
