// Independent SDK-facing tests. Every ADC document and credential is synthetic.
// The standard ADC builder is exercised in a child process so the parent and
// the owner's environment are never modified.
use google_cloud_auth::{
    credentials::{self, CacheableResource},
    errors::CredentialsError,
    http_client::{RequestOptions, Transport},
};
use http::Extensions;
use reqwest::{Request, Response};
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

const ORIGIN: &str = "http://127.0.0.1:1";
const SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform";
const JWT_TYPE: &str = "urn:ietf:params:oauth:token-type:jwt";

fn user() -> Value {
    json!({
        "type": "authorized_user",
        "client_id": "synthetic-client",
        "client_secret": "synthetic-secret",
        "refresh_token": "synthetic-refresh",
        "token_uri": format!("{ORIGIN}/user?variant=captured"),
    })
}
fn external(source: Value, impersonate: bool) -> Value {
    let mut doc = json!({
        "type": "external_account",
        "audience": "synthetic-audience",
        "subject_token_type": JWT_TYPE,
        "token_url": format!("{ORIGIN}/sts?variant=external"),
        "credential_source": source,
    });
    if impersonate {
        doc["service_account_impersonation_url"] = json!(format!(
            "{ORIGIN}/v1/projects/-/serviceAccounts/synthetic-account:generateAccessToken"
        ));
    }
    doc
}
fn response(status: u16, body: Value) -> Response {
    http::Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(body.to_string())
        .unwrap()
        .into()
}
fn headers(resource: CacheableResource<http::HeaderMap>) -> http::HeaderMap {
    match resource {
        CacheableResource::New { data, .. } => data,
        CacheableResource::NotModified => panic!("no ETag was supplied"),
    }
}

#[test]
fn standard_adc_sdk_child() {
    let mode = match std::env::var("CLEW_SYNTHETIC_ADC_MODE") {
        Ok(mode) => mode,
        Err(_) => {
            let files = tempfile::tempdir().unwrap();
            let path = files.path().join("adc.json");
            let subject = files.path().join("subject-token.txt");
            let executable_output = files.path().join("executable-output.json");
            std::fs::write(&subject, "synthetic-subject").unwrap();
            std::fs::write(
                &executable_output,
                json!({"version":1,"success":true,"token_type":JWT_TYPE,"id_token":"synthetic-subject"}).to_string(),
            ).unwrap();
            let url = json!({
                "url": format!("{ORIGIN}/subject?tenant=fixture"),
                "headers": {"Metadata": "True"},
                "format": {"type":"json","subject_token_field_name":"access_token"}
            });
            let impersonation = |source: Value| {
                json!({
                    "type":"impersonated_service_account",
                    "service_account_impersonation_url": format!("{ORIGIN}/v1/projects/-/serviceAccounts/synthetic-account:generateAccessToken"),
                    "source_credentials": source,
                    "quota_project_id": "synthetic-quota"
                })
            };
            for (mode, doc) in [
                ("user", user()),
                (
                    "external-user",
                    json!({"type":"external_account_authorized_user", "client_id":"synthetic-client","client_secret":"synthetic-secret","refresh_token":"synthetic-refresh", "token_url":format!("{ORIGIN}/workforce")}),
                ),
                ("url-sts-iam", external(url.clone(), true)),
                ("nested-user", impersonation(user())),
                ("nested-external", impersonation(external(url, false))),
                ("file", external(json!({"file":subject}), false)),
                (
                    "executable-cache",
                    external(
                        json!({"executable":{"command":"never-run-synthetic-fixture","output_file":executable_output}}),
                        false,
                    ),
                ),
                ("redirect", user()),
                ("permanent-route-failure", user()),
                ("aws", Value::Null), // dynamically created fake IMDS in child
            ] {
                std::fs::write(&path, doc.to_string()).unwrap();
                let status = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "standard_adc_sdk_child", "--nocapture"])
                    .env("CLEW_SYNTHETIC_ADC_MODE", mode)
                    .env("GOOGLE_APPLICATION_CREDENTIALS", &path)
                    .env("GOOGLE_EXTERNAL_ACCOUNT_ALLOW_EXECUTABLES", "0")
                    .env_remove("GOOGLE_CLOUD_QUOTA_PROJECT")
                    .env_remove("GCE_METADATA_HOST")
                    .env_remove("AWS_REGION")
                    .env_remove("AWS_DEFAULT_REGION")
                    .env_remove("AWS_ACCESS_KEY_ID")
                    .env_remove("AWS_SECRET_ACCESS_KEY")
                    .env_remove("AWS_SESSION_TOKEN")
                    .env_remove("NO_PROXY")
                    .env_remove("no_proxy")
                    .env("HTTP_PROXY", "http://127.0.0.1:1")
                    .env("http_proxy", "http://127.0.0.1:1")
                    .env("HTTPS_PROXY", "http://127.0.0.1:1")
                    .env("https_proxy", "http://127.0.0.1:1")
                    .env("ALL_PROXY", "http://127.0.0.1:1")
                    .env("all_proxy", "http://127.0.0.1:1")
                    .status()
                    .unwrap();
                assert!(status.success(), "isolated ADC mode failed: {mode}");
            }
            return;
        }
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async move {
            tokio::time::timeout(Duration::from_secs(12), run_mode(&mode))
                .await
                .unwrap()
        });
}

async fn run_mode(mode: &str) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let requests = Arc::clone(&seen);
    let mode_owned = mode.to_owned();
    let transport = Transport::new(move |request: Request, options: RequestOptions| {
        let seen = requests.clone();
        let mode = mode_owned.clone();
        async move {
            let path = request.url().path().to_owned();
            seen.lock().unwrap().push(path.clone());
            assert_eq!(request.url().host_str(), Some("127.0.0.1"));
            let body = request
                .body()
                .and_then(|b| b.as_bytes())
                .unwrap_or_default();
            let body_text = std::str::from_utf8(body).unwrap();
            let json = match path.as_str() {
                "/user" => {
                    assert_eq!(request.method(), reqwest::Method::POST);
                    assert_eq!(request.url().query(), Some("variant=captured"));
                    assert!(body_text.contains("synthetic-refresh"));
                    if mode == "redirect" {
                        return Ok(http::Response::builder()
                            .status(307)
                            .header("location", format!("{ORIGIN}/trap"))
                            .body("")
                            .unwrap()
                            .into());
                    }
                    if mode == "permanent-route-failure" {
                        return Err(CredentialsError::from_msg(
                            false,
                            "synthetic route unavailable",
                        ));
                    }
                    json!({"access_token":"synthetic-user-token","token_type":"Bearer","expires_in":3600})
                }
                "/workforce" => {
                    assert_eq!(request.method(), reqwest::Method::POST);
                    assert_eq!(
                        request.headers()["authorization"],
                        "Basic c3ludGhldGljLWNsaWVudDpzeW50aGV0aWMtc2VjcmV0"
                    );
                    assert!(body_text.contains("refresh_token=synthetic-refresh"));
                    json!({"access_token":"synthetic-workforce-token","token_type":"Bearer","expires_in":3600,"refresh_token":"synthetic-rotated"})
                }
                "/subject" => {
                    assert_eq!(request.method(), reqwest::Method::GET);
                    assert_eq!(request.url().query(), Some("tenant=fixture"));
                    assert_eq!(request.headers()["metadata"], "True");
                    assert_eq!(options.timeout, Some(Duration::from_secs(10)));
                    assert_eq!(request.timeout(), Some(&Duration::from_secs(10)));
                    json!({"access_token":"synthetic-subject"})
                }
                "/sts" => {
                    assert_eq!(request.method(), reqwest::Method::POST);
                    assert_eq!(request.url().query(), Some("variant=external"));
                    let params: std::collections::HashMap<_, _> =
                        url::form_urlencoded::parse(body).into_owned().collect();
                    if mode == "aws" {
                        let encoded = &params["subject_token"];
                        let decoded = url::form_urlencoded::parse(encoded.as_bytes())
                            .next()
                            .unwrap()
                            .0;
                        assert!(decoded.contains("AWS4-HMAC-SHA256"));
                        assert!(decoded.contains("synthetic-aws-key"));
                        assert!(!decoded.contains("synthetic-aws-secret"));
                    } else {
                        assert_eq!(params["subject_token"], "synthetic-subject");
                    }
                    json!({"access_token":"synthetic-sts-token","issued_token_type":"urn:ietf:params:oauth:token-type:access_token","token_type":"Bearer","expires_in":3600})
                }
                "/v1/projects/-/serviceAccounts/synthetic-account:generateAccessToken" => {
                    assert_eq!(request.method(), reqwest::Method::POST);
                    let expected_source = if mode == "nested-user" {
                        "Bearer synthetic-user-token"
                    } else {
                        "Bearer synthetic-sts-token"
                    };
                    assert_eq!(request.headers()["authorization"], expected_source);
                    assert!(body_text.contains("scope"));
                    json!({"accessToken":"synthetic-iam-token","expireTime":"2099-01-01T00:00:00Z"})
                }
                other => panic!("unexpected SDK HTTP path: {other}"),
            };
            Ok(response(200, json))
        }
    });
    let aws_server = if mode == "aws" {
        Some(prepare_aws_metadata().await)
    } else {
        None
    };
    // Real official ADC discovery and builder. Host callback is injected once,
    // but nested provider construction and refresh tasks propagate it.
    let creds = credentials::Builder::default()
        .with_scopes([SCOPE])
        .with_http_transport(transport)
        .build()
        .unwrap();
    let result = creds.headers(Extensions::new()).await;
    if matches!(mode, "redirect" | "permanent-route-failure") {
        let err = result.unwrap_err();
        assert!(!err.is_transient());
        assert_eq!(*seen.lock().unwrap(), ["/user"]);
        return;
    }
    let headers_a = headers(result.unwrap());
    let headers_b = headers(creds.headers(Extensions::new()).await.unwrap());
    assert_eq!(
        headers_a, headers_b,
        "second token lookup must hit SDK cache"
    );
    let (token, paths): (&str, &[&str]) = match mode {
        "user" => ("synthetic-user-token", &["/user"]),
        "external-user" => ("synthetic-workforce-token", &["/workforce"]),
        "url-sts-iam" | "nested-external" => (
            "synthetic-iam-token",
            &[
                "/subject",
                "/sts",
                "/v1/projects/-/serviceAccounts/synthetic-account:generateAccessToken",
            ],
        ),
        "nested-user" => (
            "synthetic-iam-token",
            &[
                "/user",
                "/v1/projects/-/serviceAccounts/synthetic-account:generateAccessToken",
            ],
        ),
        "file" | "executable-cache" | "aws" => ("synthetic-sts-token", &["/sts"]),
        _ => unreachable!(),
    };
    assert_eq!(headers_a["authorization"], format!("Bearer {token}"));
    if mode.starts_with("nested-") {
        assert_eq!(headers_a["x-goog-user-project"], "synthetic-quota");
    }
    assert_eq!(seen.lock().unwrap().as_slice(), paths);
    if let Some(server) = aws_server {
        server.await.unwrap();
    }
}

async fn prepare_aws_metadata() -> tokio::task::JoinHandle<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let source = json!({
        "environment_id":"aws1",
        "region_url":format!("{endpoint}/region"),
        "url":format!("{endpoint}/role"),
        "imdsv2_session_token_url":format!("{endpoint}/imdsv2"),
    });
    let mut document = external(source, false);
    document["subject_token_type"] = json!("urn:ietf:params:aws:token-type:aws4_request");
    std::fs::write(
        std::env::var_os("GOOGLE_APPLICATION_CREDENTIALS").unwrap(),
        document.to_string(),
    )
    .unwrap();
    // Official AWS IMDS requests must never enter the host transport or the
    // poisoned proxy environment. The final Google STS request still does.
    tokio::spawn(async move {
        for (method, path, body) in [
            ("PUT", "/imdsv2", "synthetic-imds-token"),
            ("GET", "/region", "us-east-1d"),
            ("GET", "/role", "synthetic-role"),
            (
                "GET",
                "/role/synthetic-role",
                r#"{"AccessKeyId":"synthetic-aws-key","SecretAccessKey":"synthetic-aws-secret","Token":"synthetic-aws-session"}"#,
            ),
        ] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = Vec::new();
            let mut chunk = [0; 1024];
            loop {
                let n = socket.read(&mut chunk).await.unwrap();
                assert!(n > 0);
                buffer.extend_from_slice(&chunk[..n]);
                if buffer.windows(4).any(|x| x == b"\r\n\r\n") {
                    break;
                }
            }
            let request = String::from_utf8(buffer).unwrap().to_lowercase();
            assert!(request.starts_with(&format!("{} {} http/", method.to_lowercase(), path)));
            if method == "GET" {
                assert!(request.contains("x-aws-ec2-metadata-token: synthetic-imds-token"));
            }
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        }
    })
}
