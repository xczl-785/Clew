/// Safe facts extracted by transports, without response bodies or request URLs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelFailureFacts {
    SiwcAuthorizationHttpStatus(u16),
    SiwcUsageLimitExceeded,
    SiwcUsageUnavailable,
    SiwcServiceError,
    HttpStatus(u16),
    VertexAdc(super::VertexAdcError),
    Gemini {
        status: Option<u16>,
        reason: super::GeminiFailureReason,
    },
    Transport(ModelTransportKind),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn timeout_and_invalid_requests_keep_safe_transport_facts() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let worker = std::thread::spawn(move || {
            let (connection, _) = listener.accept().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(100));
            drop(connection);
        });
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_millis(30))
            .build()
            .unwrap();
        let timeout = client
            .get(format!("http://{address}/private?key=fake-secret"))
            .send()
            .await
            .unwrap_err();
        let timeout = crate::model::chat_wire::transport_error(timeout);
        assert_eq!(timeout.kind(), crate::ModelErrorKind::DeadlineExceeded);
        assert_eq!(
            timeout.facts(),
            Some(ModelFailureFacts::Transport(ModelTransportKind::Timeout))
        );
        assert!(timeout.is_retryable());
        assert!(!format!("{timeout:?}").contains("fake-secret"));
        worker.join().unwrap();

        let invalid = client
            .get("invalid private fake-secret")
            .send()
            .await
            .unwrap_err();
        let invalid = crate::model::chat_wire::transport_error(invalid);
        assert_eq!(
            invalid.facts(),
            Some(ModelFailureFacts::Transport(ModelTransportKind::Request))
        );
        assert!(!format!("{invalid:?}").contains("fake-secret"));
    }

    #[tokio::test]
    async fn connection_errors_keep_stable_facts_without_private_urls() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let error = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(format!("http://{address}/private-key?token=fake-secret"))
            .send()
            .await
            .unwrap_err();
        let error = crate::model::chat_wire::transport_error(error);
        assert_eq!(
            error.facts(),
            Some(ModelFailureFacts::Transport(ModelTransportKind::Connection))
        );
        assert!(error.is_retryable());
        let debug = format!("{error:?}");
        assert!(!debug.contains("fake-secret"));
        assert!(!debug.contains("private-key"));
        assert!(!debug.contains(&address.to_string()));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelTransportKind {
    Timeout,
    Connection,
    Request,
    Other,
}

impl ModelTransportKind {
    pub fn from_reqwest(error: &reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::Timeout
        } else if error.is_connect() {
            Self::Connection
        } else if error.is_request() || error.is_builder() {
            Self::Request
        } else {
            Self::Other
        }
    }

    pub fn diagnostic(self) -> &'static str {
        match self {
            Self::Timeout => "model transport timed out",
            Self::Connection => "model transport connection failed",
            Self::Request => "model transport request failed",
            Self::Other => "model transport failed",
        }
    }
}
