//! Anonymous Parallel MCP access; synchronous entry points belong to managed workers.

use crate::TurnCancellation;
use futures::{Stream, StreamExt, TryStreamExt};
use rmcp::transport::{
    StreamableHttpClientTransport,
    common::client_side_sse::{BoxedSseResponse, NeverRetry},
    streamable_http_client::{
        StreamableHttpClient, StreamableHttpClientTransportConfig, StreamableHttpError,
        StreamableHttpPostResponse,
    },
};
use rmcp::{
    ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ClientJsonRpcMessage,
        ServerJsonRpcMessage,
    },
};
use serde::Deserialize;
use std::sync::{
    Arc,
    atomic::{AtomicU16, Ordering},
};
use std::{collections::HashMap, time::Duration};

use super::PageInput;

#[derive(Debug, Clone)]
pub struct SearchSource {
    pub url: String,
    pub title: Option<String>,
    pub snippet: Option<String>,
    pub published_at: Option<String>,
    pub acquired_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub sources: Vec<SearchSource>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebError {
    pub code: &'static str,
    pub message: String,
}

pub trait WebRetrieval: Send + Sync {
    fn search(
        &self,
        query: &str,
        cancellation: &TurnCancellation,
    ) -> Result<SearchResult, WebError>;
    fn fetch(&self, url: &str, cancellation: &TurnCancellation) -> Result<PageInput, WebError>;
}

#[derive(Debug, Default)]
pub struct ParallelClient;

const ENDPOINT: &str = "https://mcp.parallel.ai/mcp?tools=web_search,web_fetch";
const RESPONSE_LIMIT: usize = 8 * 1024 * 1024;
const OPERATION_TIMEOUT: Duration = Duration::from_secs(115);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

impl ParallelClient {
    pub fn new() -> Self {
        Self
    }

    fn call(
        &self,
        name: &'static str,
        arguments: serde_json::Value,
        cancellation: &TurnCancellation,
    ) -> Result<CallToolResult, WebError> {
        if cancellation.is_cancelled() {
            return Err(cancelled());
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| {
                error(
                    "WebRuntimeFailed",
                    "The web request runtime could not be started.",
                )
            })?;
        runtime.block_on(async {
            let client = crate::http_client_builder()
                .no_redirects()
                .no_retries()
                .connect_timeout(Duration::from_secs(15))
                .timeout(OPERATION_TIMEOUT)
                .build()
                .map_err(|_| {
                    error(
                        "WebNetworkFailed",
                        "The web HTTP client could not be created.",
                    )
                })?;
            let http = BoundedHttp {
                client,
                failure: Arc::new(AtomicU16::new(0)),
                limit: RESPONSE_LIMIT,
            };
            run_call(
                http,
                ENDPOINT,
                name,
                arguments,
                cancellation,
                OPERATION_TIMEOUT,
            )
            .await
        })
        // Dropping this owned current-thread runtime also drops any outstanding SDK tasks.
    }
}

impl WebRetrieval for ParallelClient {
    fn search(
        &self,
        query: &str,
        cancellation: &TurnCancellation,
    ) -> Result<SearchResult, WebError> {
        let result = self.call(
            "web_search",
            serde_json::json!({"objective":query, "search_queries":[query]}),
            cancellation,
        )?;
        map_search(result)
    }

    fn fetch(&self, url: &str, cancellation: &TurnCancellation) -> Result<PageInput, WebError> {
        let requested = canonical_url(url).map_err(|_| {
            error(
                "WebInvalidUrl",
                "A public HTTP or HTTPS URL without credentials is required.",
            )
        })?;
        let result = self.call(
            "web_fetch",
            serde_json::json!({
                "urls": [requested],
                "full_content": true,
                "objective": "Retrieve the complete page as reference material, preserving its sections, code examples, and source details."
            }),
            cancellation,
        )?;
        map_fetch(result)
    }
}

fn cancelled() -> WebError {
    error("WebCancelled", "The web request was cancelled.")
}

fn timed_out() -> WebError {
    error("WebTimeout", "The web request exceeded its time limit.")
}

async fn run_call(
    http: BoundedHttp,
    endpoint: &str,
    name: &'static str,
    arguments: serde_json::Value,
    cancellation: &TurnCancellation,
    timeout: Duration,
) -> Result<CallToolResult, WebError> {
    let deadline = tokio::time::Instant::now() + timeout;
    let mut config = StreamableHttpClientTransportConfig::with_uri(endpoint)
        .max_sse_event_size(RESPONSE_LIMIT)
        .max_concurrent_requests(1)
        .control_request_timeout(CLOSE_TIMEOUT)
        .reinit_on_expired_session(false);
    config.retry_config = Arc::new(NeverRetry::default());
    let transport = StreamableHttpClientTransport::with_client(http.clone(), config);
    let mut service = tokio::select! {
        biased;
        _ = cancellation.cancelled() => return Err(cancelled()),
        _ = tokio::time::sleep_until(deadline) => return Err(timed_out()),
        result = ().serve(transport) => result.map_err(|_| http.public_error())?,
    };
    let arguments = arguments.as_object().cloned().ok_or_else(malformed)?;
    let result = tokio::select! {
        biased;
        _ = cancellation.cancelled() => Err(cancelled()),
        _ = tokio::time::sleep_until(deadline) => Err(timed_out()),
        result = service.call_tool_once(CallToolRequestParams::new(name).with_arguments(arguments)) => {
            match result {
                Ok(CallToolResponse::Complete(result)) => Ok(result),
                Ok(_) => Err(error("WebUnsupportedResponse", "The web service requested an unsupported continuation.")),
                Err(_) => Err(http.public_error()),
            }
        },
    };
    // SDK close cancels active requests and closes its transport. The runtime owns any
    // remaining cleanup task if this wait expires; no runtime is shared with other work.
    let closed = tokio::time::timeout(CLOSE_TIMEOUT, service.close()).await;
    if result.is_ok() && !matches!(closed, Ok(Ok(_))) {
        return Err(error(
            "WebCleanupFailed",
            "The web connection could not be closed within its time limit.",
        ));
    }
    result
}

fn malformed() -> WebError {
    WebError {
        code: "WebInvalidResponse",
        message: "The web service returned an invalid response.".into(),
    }
}

fn error(code: &'static str, message: &'static str) -> WebError {
    WebError {
        code,
        message: message.into(),
    }
}

#[derive(Deserialize)]
struct Warning {
    message: String,
}

#[derive(Deserialize)]
struct Source {
    url: String,
    title: Option<String>,
    #[serde(default)]
    publish_date: Option<String>,
    #[serde(default)]
    acquired_at: Option<String>,
    excerpts: Vec<String>,
    #[serde(default)]
    full_content: Option<String>,
}

#[derive(Deserialize)]
struct SearchResponse {
    results: Vec<Source>,
    warnings: Option<Vec<Warning>>,
}

#[derive(Deserialize)]
struct FetchResponse {
    results: Vec<Source>,
    errors: Vec<FetchFailure>,
    warnings: Option<Vec<Warning>>,
}

#[derive(Deserialize)]
struct FetchFailure {
    http_status_code: Option<u16>,
}

fn structured<T: serde::de::DeserializeOwned>(result: CallToolResult) -> Result<T, WebError> {
    if result.is_error == Some(true) {
        return Err(error(
            "WebServiceFailed",
            "The web service could not complete the request.",
        ));
    }
    serde_json::from_value(result.structured_content.ok_or_else(malformed)?)
        .map_err(|_| malformed())
}

fn canonical_url(value: &str) -> Result<String, WebError> {
    let mut url = url::Url::parse(value).map_err(|_| malformed())?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(malformed());
    }
    url.set_fragment(None);
    Ok(url.into())
}

fn warning_messages(warnings: Option<Vec<Warning>>) -> Vec<String> {
    warnings
        .unwrap_or_default()
        .into_iter()
        .map(|warning| warning.message)
        .collect()
}

fn map_search(result: CallToolResult) -> Result<SearchResult, WebError> {
    let response: SearchResponse = structured(result)?;
    let sources = response
        .results
        .into_iter()
        .take(8)
        .map(|source| {
            Ok(SearchSource {
                url: canonical_url(&source.url)?,
                title: source.title,
                snippet: (!source.excerpts.is_empty()).then(|| source.excerpts.join("\n\n")),
                published_at: source.publish_date,
                acquired_at: source.acquired_at,
            })
        })
        .collect::<Result<Vec<_>, WebError>>()?;
    Ok(SearchResult {
        sources,
        warnings: warning_messages(response.warnings),
    })
}

fn map_fetch(result: CallToolResult) -> Result<PageInput, WebError> {
    let mut response: FetchResponse = structured(result)?;
    if let Some(failure) = response.errors.first() {
        return Err(match failure.http_status_code {
            Some(404) => error("WebNotFound", "The requested page was not found."),
            Some(401 | 403) => error(
                "WebAccessDenied",
                "The source did not allow access to the page.",
            ),
            Some(429) => error("WebRateLimited", "The source temporarily limited requests."),
            _ => error(
                "WebFetchFailed",
                "The web service could not retrieve the requested page.",
            ),
        });
    }
    if response.results.len() != 1 {
        return Err(malformed());
    }
    let source = response.results.remove(0);
    let text = source
        .full_content
        .filter(|text| !text.trim().is_empty())
        .ok_or_else(|| {
            error(
                "WebContentUnavailable",
                "The web service did not return page body content.",
            )
        })?;
    Ok(PageInput {
        url: canonical_url(&source.url)?,
        title: source.title,
        text,
        acquired_at: source.acquired_at,
        warnings: warning_messages(response.warnings),
        completeness: super::SourceCompleteness::Unknown,
    })
}

#[derive(Debug)]
enum TransportFailure {
    Network,
    TooLarge,
    Protocol,
    Http(u16),
}

impl std::fmt::Display for TransportFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Network => "web transport failed",
            Self::TooLarge => "web response exceeded byte limit",
            Self::Protocol => "invalid web protocol response",
            Self::Http(_) => "web HTTP request failed",
        })
    }
}

impl std::error::Error for TransportFailure {}

fn record_failure(failure: &AtomicU16, kind: &TransportFailure) {
    let code = match kind {
        TransportFailure::TooLarge => 1,
        TransportFailure::Network => 2,
        TransportFailure::Protocol => 3,
        TransportFailure::Http(status) => *status,
    };
    let _ = failure.compare_exchange(0, code, Ordering::SeqCst, Ordering::SeqCst);
}

fn bounded_chunks<S, B, E>(
    stream: S,
    limit: usize,
    failure: Arc<AtomicU16>,
) -> impl Stream<Item = Result<B, TransportFailure>>
where
    S: Stream<Item = Result<B, E>>,
    B: AsRef<[u8]>,
{
    stream.scan((0_usize, false), move |(seen, failed), item| {
        if *failed {
            return futures::future::ready(None);
        }
        let result = item
            .map_err(|_| TransportFailure::Network)
            .and_then(|chunk| {
                let size = chunk.as_ref().len();
                if size > limit.saturating_sub(*seen) {
                    return Err(TransportFailure::TooLarge);
                }
                *seen += size;
                Ok(chunk)
            });
        if let Err(kind) = &result {
            *failed = true;
            record_failure(&failure, kind);
        }
        futures::future::ready(Some(result))
    })
}

#[derive(Clone)]
struct BoundedHttp {
    client: crate::HttpClient,
    failure: Arc<AtomicU16>,
    limit: usize,
}

impl BoundedHttp {
    fn public_error(&self) -> WebError {
        match self.failure.load(Ordering::SeqCst) {
            1 => error(
                "WebResponseTooLarge",
                "The web service response exceeded the 8 MiB transport limit.",
            ),
            2 => error(
                "WebNetworkFailed",
                "The web service could not be reached or its connection failed.",
            ),
            3 => malformed(),
            401 | 403 => error(
                "WebAccessDenied",
                "The web service did not allow anonymous access.",
            ),
            429 => error(
                "WebRateLimited",
                "The web service temporarily limited requests.",
            ),
            400..=599 => error(
                "WebServiceFailed",
                "The web service returned an HTTP failure.",
            ),
            _ => error(
                "WebServiceFailed",
                "The web service could not complete the request.",
            ),
        }
    }

    fn failed(&self, kind: TransportFailure) -> StreamableHttpError<TransportFailure> {
        record_failure(&self.failure, &kind);
        StreamableHttpError::Client(kind)
    }

    async fn send(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, StreamableHttpError<TransportFailure>> {
        let response = self
            .client
            .send(request)
            .await
            .map_err(|_| self.failed(TransportFailure::Network))?;
        if !response.status().is_success() {
            return Err(self.failed(TransportFailure::Http(response.status().as_u16())));
        }
        if response
            .content_length()
            .is_some_and(|size| size > self.limit as u64)
        {
            return Err(self.failed(TransportFailure::TooLarge));
        }
        Ok(response)
    }

    fn sse(&self, response: reqwest::Response) -> BoxedSseResponse {
        // This response-wide raw byte counter precedes the library SSE parser.
        sse_stream::SseStream::from_bytes_stream(bounded_chunks(
            response.bytes_stream(),
            self.limit,
            self.failure.clone(),
        ))
        .boxed()
    }
}

type Headers = HashMap<reqwest::header::HeaderName, reqwest::header::HeaderValue>;

impl StreamableHttpClient for BoundedHttp {
    type Error = TransportFailure;

    async fn post_message(
        &self,
        uri: Arc<str>,
        message: ClientJsonRpcMessage,
        session_id: Option<Arc<str>>,
        _auth_header: Option<String>,
        headers: Headers,
    ) -> Result<StreamableHttpPostResponse, StreamableHttpError<Self::Error>> {
        let mut request = self.client.post(uri.as_ref()).header(
            reqwest::header::ACCEPT,
            "application/json, text/event-stream",
        );
        for (name, value) in headers {
            request = request.header(name, value);
        }
        if let Some(session) = session_id {
            request = request.header("Mcp-Session-Id", session.as_ref());
        }
        let response = self.send(request.json(&message)).await?;
        if matches!(response.status().as_u16(), 202 | 204) {
            return Ok(StreamableHttpPostResponse::Accepted);
        }
        let session = response
            .headers()
            .get("Mcp-Session-Id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_owned();
        if content_type.starts_with("text/event-stream") {
            return Ok(StreamableHttpPostResponse::Sse(self.sse(response), session));
        }
        if !content_type.starts_with("application/json") {
            return Err(self.failed(TransportFailure::Protocol));
        }
        let mut stream = Box::pin(bounded_chunks(
            response.bytes_stream(),
            self.limit,
            self.failure.clone(),
        ));
        let mut bytes = Vec::new();
        while let Some(chunk) = stream
            .try_next()
            .await
            .map_err(StreamableHttpError::Client)?
        {
            bytes.extend_from_slice(&chunk);
        }
        let message: ServerJsonRpcMessage =
            serde_json::from_slice(&bytes).map_err(|_| self.failed(TransportFailure::Protocol))?;
        Ok(StreamableHttpPostResponse::Json(message, session))
    }

    async fn get_stream(
        &self,
        uri: Arc<str>,
        session_id: Option<Arc<str>>,
        last_event_id: Option<String>,
        _auth_header: Option<String>,
        headers: Headers,
    ) -> Result<BoxedSseResponse, StreamableHttpError<Self::Error>> {
        let mut request = self
            .client
            .get(uri.as_ref())
            .header(reqwest::header::ACCEPT, "text/event-stream");
        for (name, value) in headers {
            request = request.header(name, value);
        }
        if let Some(session) = session_id {
            request = request.header("Mcp-Session-Id", session.as_ref());
        }
        if let Some(id) = last_event_id {
            request = request.header("Last-Event-Id", id);
        }
        let response = self
            .client
            .send(request)
            .await
            .map_err(|_| self.failed(TransportFailure::Network))?;
        if response.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED {
            return Err(StreamableHttpError::ServerDoesNotSupportSse);
        }
        if !response.status().is_success() {
            return Err(self.failed(TransportFailure::Http(response.status().as_u16())));
        }
        Ok(self.sse(response))
    }

    async fn delete_session(
        &self,
        uri: Arc<str>,
        session_id: Arc<str>,
        _auth_header: Option<String>,
        headers: Headers,
    ) -> Result<(), StreamableHttpError<Self::Error>> {
        let mut request = self
            .client
            .delete(uri.as_ref())
            .header("Mcp-Session-Id", session_id.as_ref())
            .timeout(CLOSE_TIMEOUT);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let response = self
            .client
            .send(request)
            .await
            .map_err(|_| self.failed(TransportFailure::Network))?;
        if response.status().is_success()
            || response.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED
        {
            return Ok(());
        }
        Err(self.failed(TransportFailure::Http(response.status().as_u16())))
    }
}

#[cfg(test)]
#[path = "parallel_tests.rs"]
mod tests;
