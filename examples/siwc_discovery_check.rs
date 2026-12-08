//! Explicit, credential-free check of the public SIWC discovery transport.
use std::time::Duration;

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let client = codebase_agent::http_client_builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
        .expect("public discovery HTTP client");
    match client
        .get("https://auth.openai.com/.well-known/openid-configuration")
        .send()
        .await
    {
        Ok(response) => {
            let status = response.status();
            let json = response
                .headers()
                .get("Content-Type")
                .is_some_and(|value| value.as_bytes().starts_with(b"application/json"));
            println!("SIWC discovery: HTTP {} JSON={json}", status.as_u16());
            if status.is_success() && json {
                std::process::ExitCode::SUCCESS
            } else {
                std::process::ExitCode::FAILURE
            }
        }
        Err(error) => {
            println!(
                "SIWC discovery transport failed: timeout={} connect={}; check network and proxy settings",
                error.is_timeout(),
                error.is_connect()
            );
            std::process::ExitCode::FAILURE
        }
    }
}
