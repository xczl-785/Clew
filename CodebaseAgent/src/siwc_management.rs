//! Application-owned asynchronous account operations. Tokens stay in siwc_auth.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use codebase_agent::i18n::{Message, Text, messages};
use codebase_agent::siwc_auth::{
    ConnectionStatus, LoginCancellation, LoginProgress, SavedConnection, SiwcConnection,
};
use tokio::sync::{mpsc, oneshot};
use tracing::Instrument;

pub(crate) fn accounts_root(config_path: &Path) -> PathBuf {
    let mut path = config_path.as_os_str().to_os_string();
    path.push(".siwc");
    PathBuf::from(path)
}

#[derive(Clone)]
pub(crate) enum AccountCommand {
    Refresh,
    Login(Option<String>),
    Cancel,
    Disconnect(String),
    Select(String),
    ManageUsage,
    OpenLoginUrl,
    AcknowledgeUsage,
}

#[derive(Clone, Default)]
pub(crate) struct AccountView {
    pub connections: Vec<SavedConnection>,
    pub loading: bool,
    pub running: bool,
    pub registration: Option<String>,
    pub authorization_url: Option<String>,
    pub browser_opened: bool,
    pub message: Text,
    pub usage_notice: bool,
    pub usage_notice_registration: Option<String>,
}

pub(crate) enum Completion {
    LoggedIn {
        registration: String,
        status: ConnectionStatus,
        saved: SavedConnection,
    },
    Disconnected,
}

struct AccountJob {
    span: tracing::Span,
    cancellation: LoginCancellation,
    revision: u64,
    progress: mpsc::UnboundedReceiver<LoginProgress>,
    result: oneshot::Receiver<Result<(Completion, bool), Text>>,
}

type ConnectionListing = (u64, oneshot::Receiver<Result<Vec<SavedConnection>, Text>>);

pub(crate) struct Accounts {
    root: PathBuf,
    view: AccountView,
    revision: u64,
    job: Option<AccountJob>,
    listing: Option<ConnectionListing>,
    next_refresh: Instant,
    notice_job: Option<(String, oneshot::Receiver<Result<(), Text>>)>,
    listing_failures: u64,
    listing_last_report: Option<Instant>,
}

impl Accounts {
    pub fn new(root: PathBuf) -> Self {
        let mut accounts = Self::new_unobserved(root);
        accounts.refresh();
        accounts
    }

    /// Desktop API-key operations must not inspect unrelated account storage.
    pub(crate) fn new_unobserved(root: PathBuf) -> Self {
        Self {
            root,
            view: AccountView::default(),
            revision: 0,
            job: None,
            listing: None,
            next_refresh: Instant::now(),
            notice_job: None,
            listing_failures: 0,
            listing_last_report: None,
        }
    }
    pub fn view(&self) -> AccountView {
        self.view.clone()
    }
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub fn status(&self, registration: &str) -> Option<&ConnectionStatus> {
        self.view
            .connections
            .iter()
            .find(|connection| connection.registration_id == registration)
            .map(|connection| &connection.status)
    }
    pub fn message(&mut self, message: impl Into<Text>) {
        self.view.message = message.into();
    }
    #[cfg(test)]
    pub fn inject_login_result(&mut self, registration: &str, status: ConnectionStatus) {
        self.listing = None;
        self.next_refresh = Instant::now() + Duration::from_secs(60);
        let (_, progress) = mpsc::unbounded_channel();
        let (sender, result) = oneshot::channel();
        self.view.running = true;
        self.view.registration = Some(registration.to_owned());
        self.job = Some(AccountJob {
            span: tracing::Span::current(),
            cancellation: LoginCancellation::new(),
            revision: self.revision,
            progress,
            result,
        });
        let saved = SavedConnection {
            registration_id: registration.to_owned(),
            email: Some("test@example.invalid".to_owned()),
            client_id: Some("fake-client".to_owned()),
            status,
            generation: 1,
            usage_notice_pending: false,
        };
        let _ = sender.send(Ok((
            Completion::LoggedIn {
                registration: registration.to_owned(),
                status,
                saved,
            },
            false,
        )));
    }
    pub fn acknowledge_usage(&mut self) -> Result<(), Text> {
        let Some(registration) = self.view.usage_notice_registration.clone() else {
            return Ok(());
        };
        if self.notice_job.is_some() {
            return Ok(());
        }
        let root = self.root.clone();
        let (sender, receiver) = oneshot::channel();
        let notice_registration = registration.clone();
        tokio::spawn(
            async move {
                let result = tokio::task::spawn_blocking({
                    let span = tracing::Span::current();
                    move || {
                        let _entered = span.enter();
                        let connection =
                            SiwcConnection::new(root, registration).map_err(auth_error_message)?;
                        connection
                            .acknowledge_usage_notice()
                            .map_err(auth_error_message)
                    }
                })
                .await
                .unwrap_or_else(|_| Err(messages::accounts_notice_unsaved().into()));
                if sender.send(result).is_err() {
                    tracing::info!(
                        event = "account_result_discarded",
                        reason = "receiver_closed"
                    );
                }
            }
            .in_current_span(),
        );
        self.notice_job = Some((notice_registration, receiver));
        Ok(())
    }

    pub fn refresh(&mut self) {
        self.start_refresh(true);
    }

    fn start_refresh(&mut self, show_loading: bool) {
        if self.listing.is_some() {
            self.view.loading |= show_loading;
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let root = self.root.clone();
        let (sender, receiver) = oneshot::channel();
        runtime.spawn(
            async move {
                let result = tokio::task::spawn_blocking({
                    let span = tracing::Span::current();
                    move || {
                        let _entered = span.enter();
                        codebase_agent::siwc_auth::list_connections(&root)
                            .map_err(auth_error_message)
                    }
                })
                .await
                .unwrap_or_else(|_| Err(messages::accounts_list_failed().into()));
                if sender.send(result).is_err() {
                    tracing::info!(
                        event = "account_result_discarded",
                        reason = "receiver_closed"
                    );
                }
            }
            .in_current_span(),
        );
        self.view.loading = show_loading;
        self.listing = Some((self.revision, receiver));
        self.next_refresh = Instant::now() + Duration::from_secs(2);
    }

    pub fn login(&mut self, registration: Option<String>) -> Result<(), Text> {
        let operation = codebase_agent::logging::new_operation_id();
        let _span = tracing::info_span!("account_job", operation_id = operation.as_str()).entered();
        if self.busy() {
            return Err(messages::accounts_busy().into());
        }
        let registration = registration
            .map(Ok)
            .unwrap_or_else(codebase_agent::siwc_auth::new_registration_id)
            .map_err(auth_error_message)?;
        let connection = Arc::new(
            SiwcConnection::new(self.root.clone(), registration.clone())
                .map_err(auth_error_message)?,
        );
        let cancellation = LoginCancellation::new();
        let token = cancellation.clone();
        let (progress_sender, progress) = mpsc::unbounded_channel();
        let (sender, result) = oneshot::channel();
        self.revision = self.revision.wrapping_add(1);
        self.view.running = true;
        self.view.registration = Some(registration.clone());
        self.view.authorization_url = None;
        self.view.browser_opened = false;
        self.view.message = messages::accounts_preparing().into();
        tokio::spawn(
            async move {
                let result = connection
                    .begin_login(
                        move |progress| {
                            let _ = progress_sender.send(progress);
                        },
                        token,
                    )
                    .await
                    .map_err(auth_error_message);
                let result = match result {
                    Ok(status) => {
                        let notice_connection = connection.clone();
                        match tokio::task::spawn_blocking({
                            let span = tracing::Span::current();
                            move || {
                                let _entered = span.enter();
                                let saved = notice_connection
                                    .saved_connection()
                                    .map_err(auth_error_message)?;
                                let notice =
                                    notice_connection.usage_notice_pending().unwrap_or(false);
                                Ok::<_, Text>((saved, notice))
                            }
                        })
                        .await
                        {
                            Ok(Ok((saved, notice))) => Ok((
                                Completion::LoggedIn {
                                    registration,
                                    status,
                                    saved,
                                },
                                notice,
                            )),
                            Ok(Err(error)) => Err(error),
                            Err(_) => Err(messages::accounts_local_uncertain().into()),
                        }
                    }
                    Err(error) => Err(error),
                };
                if sender.send(result).is_err() {
                    tracing::info!(
                        event = "account_result_discarded",
                        reason = "receiver_closed"
                    );
                }
            }
            .in_current_span(),
        );
        self.job = Some(AccountJob {
            span: tracing::Span::current(),
            cancellation,
            revision: self.revision,
            progress,
            result,
        });
        Ok(())
    }

    pub fn disconnect(&mut self, registration: String) -> Result<(), Text> {
        let operation = codebase_agent::logging::new_operation_id();
        let _span = tracing::info_span!("account_job", operation_id = operation.as_str()).entered();
        if self.busy() {
            return Err(messages::accounts_busy().into());
        }
        let connection = Arc::new(
            SiwcConnection::new(self.root.clone(), registration.clone())
                .map_err(auth_error_message)?,
        );
        let (sender, result) = oneshot::channel();
        let (_, progress) = mpsc::unbounded_channel();
        self.revision = self.revision.wrapping_add(1);
        self.view.running = true;
        self.view.registration = Some(registration);
        self.view.authorization_url = None;
        self.view.message = messages::accounts_disconnecting().into();
        tokio::spawn(
            async move {
                let result = connection
                    .disconnect()
                    .await
                    .map(|result| (Completion::Disconnected, result.remote_revoked))
                    .map_err(auth_error_message);
                if sender.send(result).is_err() {
                    tracing::info!(
                        event = "account_result_discarded",
                        reason = "receiver_closed"
                    );
                }
            }
            .in_current_span(),
        );
        self.job = Some(AccountJob {
            span: tracing::Span::current(),
            cancellation: LoginCancellation::new(),
            revision: self.revision,
            progress,
            result,
        });
        Ok(())
    }

    pub fn cancel(&mut self) {
        if let Some(job) = self.job.take() {
            let _span = job.span.clone().entered();
            tracing::info!(event = "account_cancel_requested");
            job.cancellation.cancel();
            self.revision = self.revision.wrapping_add(1);
            self.view.message = messages::accounts_cancelled().into();
        }
        self.view.running = false;
        self.view.authorization_url = None;
        self.next_refresh = Instant::now();
    }

    pub fn poll(&mut self) -> (bool, Option<Result<Completion, Text>>) {
        let mut changed = false;
        let mut completion = None;
        if let Some(job) = &mut self.job {
            while let Ok(progress) = job.progress.try_recv() {
                if job.revision == self.revision {
                    self.view.authorization_url = Some(progress.url);
                    self.view.browser_opened = progress.browser_opened;
                    self.view.message = if progress.browser_opened {
                        messages::accounts_waiting()
                    } else {
                        messages::accounts_browser_closed()
                    }
                    .into();
                    changed = true;
                }
            }
            let result = match job.result.try_recv() {
                Ok(result) => Some(result),
                Err(oneshot::error::TryRecvError::Empty) => None,
                Err(_) => Some(Err(messages::accounts_no_result().into())),
            };
            if let Some(result) = result {
                let _span = job.span.clone().entered();
                tracing::info!(
                    event = "account_result_collected",
                    result = if job.revision == self.revision {
                        "current"
                    } else {
                        "discarded"
                    }
                );
                if job.revision == self.revision {
                    completion = Some(match result {
                        Ok((finished, flag)) => {
                            if let Completion::LoggedIn { saved, .. } = &finished {
                                self.view.connections.retain(|connection| {
                                    connection.registration_id != saved.registration_id
                                });
                                self.view.connections.push(saved.clone());
                            }
                            self.view.message = match &finished {
                                Completion::LoggedIn {
                                    status: ConnectionStatus::Ready,
                                    ..
                                } => messages::accounts_connected().into(),
                                Completion::LoggedIn { .. } => messages::accounts_identity().into(),
                                Completion::Disconnected if flag => {
                                    messages::accounts_disconnected().into()
                                }
                                Completion::Disconnected => {
                                    messages::accounts_revocation_uncertain().into()
                                }
                            };
                            if let Completion::LoggedIn { registration, .. } = &finished {
                                self.view.usage_notice = flag;
                                self.view.usage_notice_registration =
                                    flag.then(|| registration.clone());
                            }
                            Ok(finished)
                        }
                        Err(error) => {
                            self.view.message = error.clone();
                            Err(error)
                        }
                    });
                }
                self.job = None;
                self.revision = self.revision.wrapping_add(1);
                self.view.running = false;
                self.view.authorization_url = None;
                self.next_refresh = Instant::now();
                changed = true;
            }
        }
        if let Some((revision, receiver)) = &mut self.listing {
            let result = match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(oneshot::error::TryRecvError::Empty) => None,
                Err(_) => Some(Err(messages::accounts_list_failed().into())),
            };
            if let Some(result) = result {
                if *revision == self.revision {
                    match result {
                        Ok(connections) => {
                            changed |= self.view.connections != connections;
                            if self.listing_last_report.take().is_some() {
                                let operation = codebase_agent::logging::new_operation_id();
                                tracing::info!(
                                    event = "account_listing_recovered",
                                    operation_id = operation.as_str(),
                                    count = self.listing_failures
                                );
                            }
                            self.listing_failures = 0;
                            let pending = connections
                                .iter()
                                .find(|connection| connection.usage_notice_pending);
                            changed |= self.view.usage_notice != pending.is_some()
                                || self.view.usage_notice_registration.as_deref()
                                    != pending
                                        .map(|connection| connection.registration_id.as_str());
                            self.view.usage_notice = pending.is_some();
                            self.view.usage_notice_registration =
                                pending.map(|connection| connection.registration_id.clone());
                            self.view.connections = connections;
                        }
                        Err(error) => {
                            self.listing_failures = self.listing_failures.saturating_add(1);
                            if self
                                .listing_last_report
                                .is_none_or(|last| last.elapsed() >= Duration::from_secs(30))
                            {
                                let operation = codebase_agent::logging::new_operation_id();
                                tracing::warn!(
                                    event = "account_listing_failed",
                                    operation_id = operation.as_str(),
                                    reason = "local_account_storage",
                                    count = self.listing_failures
                                );
                                self.listing_failures = 0;
                                self.listing_last_report = Some(Instant::now());
                            }
                            changed |= self.view.message != error;
                            self.view.message = error;
                        }
                    }
                }
                self.listing = None;
                changed |= self.view.loading;
                self.view.loading = false;
            }
        }
        if let Some((registration, receiver)) = &mut self.notice_job {
            let result = match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(oneshot::error::TryRecvError::Empty) => None,
                Err(_) => Some(Err(messages::accounts_notice_unsaved().into())),
            };
            if let Some(result) = result {
                match result {
                    Ok(()) => {
                        if self.view.usage_notice_registration.as_ref() == Some(registration) {
                            self.view.usage_notice = false;
                            self.view.usage_notice_registration = None;
                        }
                        self.listing = None;
                        self.view.loading = false;
                        self.next_refresh = Instant::now();
                    }
                    Err(error) => self.view.message = error,
                }
                self.notice_job = None;
                changed = true;
            }
        }
        if self.listing.is_none() && Instant::now() >= self.next_refresh {
            // Periodic reads do not publish a loading transition. Only new
            // account facts should refresh the rest of the TUI.
            self.start_refresh(false);
        }
        (changed, completion)
    }
}

impl Drop for Accounts {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub(crate) fn auth_error_message(error: codebase_agent::siwc_auth::SiwcAuthError) -> Text {
    use codebase_agent::siwc_auth::AuthErrorKind;
    match error.kind {
        AuthErrorKind::Cancelled => messages::accounts_auth_cancelled(),
        AuthErrorKind::Busy => messages::accounts_auth_busy(),
        AuthErrorKind::Storage => messages::accounts_auth_storage(),
        AuthErrorKind::Network => messages::accounts_auth_network(),
        AuthErrorKind::Oidc => messages::accounts_auth_oidc(),
        AuthErrorKind::AccountMismatch => messages::accounts_auth_account(),
        AuthErrorKind::Callback => messages::accounts_auth_callback(),
        AuthErrorKind::SignedOut => messages::accounts_auth_signed_out(),
        AuthErrorKind::PlanNotEnabled => messages::accounts_auth_plan(),
        AuthErrorKind::NeedsLogin => messages::accounts_auth_needs_login(),
        AuthErrorKind::RefreshUncertain => messages::accounts_auth_refresh(),
        AuthErrorKind::Superseded => messages::accounts_auth_superseded(),
        AuthErrorKind::Protocol => messages::accounts_auth_protocol(),
        AuthErrorKind::UnsupportedPlatform => messages::accounts_auth_platform(),
        AuthErrorKind::HttpStatus(status) => messages::accounts_auth_http(u64::from(status)),
    }
    .into()
}

pub(crate) fn status_messages(status: &ConnectionStatus) -> (Message, Message) {
    match status {
        ConnectionStatus::Ready => (
            messages::accounts_signed_in(),
            messages::accounts_authorized(),
        ),
        ConnectionStatus::IdentityOnly => (
            messages::accounts_signed_in(),
            messages::accounts_unauthorized(),
        ),
        ConnectionStatus::SignedOut => (
            messages::accounts_signed_out(),
            messages::accounts_unavailable(),
        ),
        ConnectionStatus::NeedsLogin => (
            messages::accounts_needs_login(),
            messages::accounts_unavailable(),
        ),
        ConnectionStatus::RefreshUncertain => (
            messages::accounts_refresh_uncertain(),
            messages::accounts_recover(),
        ),
    }
}

#[cfg(test)]
pub(crate) fn status_labels(status: &ConnectionStatus) -> (&'static str, &'static str) {
    match status {
        ConnectionStatus::Ready => ("已登录", "已授权"),
        ConnectionStatus::IdentityOnly => ("已登录", "未授权"),
        ConnectionStatus::SignedOut => ("未登录", "不可使用"),
        ConnectionStatus::NeedsLogin => ("需要重新登录", "不可使用"),
        ConnectionStatus::RefreshUncertain => ("刷新结果不确定", "需要恢复连接"),
    }
}

pub(crate) fn open_url(url: &str) -> Result<(), Text> {
    #[cfg(windows)]
    let mut command = {
        let mut command = std::process::Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler");
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    command
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|_| messages::accounts_browser_failed().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn accounts() -> Accounts {
        let root = std::env::temp_dir().join(format!(
            "siwc-ui-no-credentials-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut accounts = Accounts::new(root);
        accounts.next_refresh = Instant::now() + Duration::from_secs(60);
        accounts.listing = None;
        accounts
    }
    fn saved() -> SavedConnection {
        SavedConnection {
            registration_id: "test-registration".to_owned(),
            email: Some("test@example.invalid".to_owned()),
            client_id: Some("test-client".to_owned()),
            status: ConnectionStatus::Ready,
            generation: 1,
            usage_notice_pending: false,
        }
    }
    fn listing_result(accounts: &mut Accounts, result: Result<Vec<SavedConnection>, Text>) -> bool {
        let (sender, receiver) = oneshot::channel();
        accounts.listing = Some((accounts.revision, receiver));
        assert!(sender.send(result).is_ok());
        accounts.poll().0
    }
    #[test]
    fn unchanged_periodic_account_listing_does_not_refresh_tui_but_changes_do() {
        let mut accounts = accounts();
        assert!(!listing_result(&mut accounts, Ok(Vec::new())));
        assert!(listing_result(&mut accounts, Ok(vec![saved()])));
        assert!(!listing_result(&mut accounts, Ok(vec![saved()])));
        let mut changed = saved();
        changed.status = ConnectionStatus::NeedsLogin;
        assert!(listing_result(&mut accounts, Ok(vec![changed.clone()])));
        assert!(!listing_result(&mut accounts, Ok(vec![changed])));
        let mut changed = saved();
        changed.usage_notice_pending = true;
        assert!(listing_result(&mut accounts, Ok(vec![changed.clone()])));
        assert!(accounts.view.usage_notice);
        assert!(!listing_result(&mut accounts, Ok(vec![changed])));
        assert!(listing_result(&mut accounts, Ok(Vec::new())));
        assert!(!listing_result(&mut accounts, Ok(Vec::new())));
    }
    #[test]
    fn periodic_listing_errors_are_change_based_and_explicit_loading_still_finishes() {
        let mut accounts = accounts();
        let failure: Text = messages::accounts_list_failed().into();
        assert!(listing_result(&mut accounts, Err(failure.clone())));
        assert!(!listing_result(&mut accounts, Err(failure)));
        accounts.view.loading = true;
        assert!(listing_result(&mut accounts, Ok(Vec::new())));
        assert!(!accounts.view.loading);
        assert!(!listing_result(&mut accounts, Ok(Vec::new())));
    }
    #[tokio::test]
    async fn periodic_refresh_is_silent_and_explicit_refresh_shows_loading() {
        let mut accounts = accounts();
        accounts.view.loading = false;
        accounts.next_refresh = Instant::now();
        assert!(!accounts.poll().0);
        assert!(accounts.listing.is_some());
        assert!(!accounts.view.loading);
        // An explicit refresh also publishes loading when it reuses an in-flight periodic read.
        accounts.refresh();
        assert!(accounts.view.loading);
        assert!(listing_result(&mut accounts, Ok(Vec::new())));
        assert!(!accounts.view.loading);
    }
    #[tokio::test]
    async fn cancel_discards_late_login_and_progress_before_any_config_binding() {
        let mut accounts = accounts();
        let cancellation = LoginCancellation::new();
        let (progress_sender, progress) = mpsc::unbounded_channel();
        let (sender, result) = oneshot::channel();
        accounts.job = Some(AccountJob {
            span: tracing::Span::current(),
            cancellation: cancellation.clone(),
            revision: accounts.revision,
            progress,
            result,
        });
        accounts.view.running = true;
        progress_sender
            .send(LoginProgress {
                url: "https://auth.openai.com/fake-authorization".to_owned(),
                browser_opened: false,
            })
            .unwrap();
        accounts.cancel();
        assert!(cancellation.is_cancelled());
        assert!(
            sender
                .send(Ok((
                    Completion::LoggedIn {
                        registration: "test-registration".to_owned(),
                        status: ConnectionStatus::Ready,
                        saved: saved()
                    },
                    true
                )))
                .is_err()
        );
        assert!(accounts.poll().1.is_none());
        assert!(!accounts.view.running);
        assert!(accounts.view.connections.is_empty());
        assert!(accounts.view.authorization_url.is_none());
    }
    #[tokio::test]
    async fn old_listing_cannot_publish_ready_after_account_operation_changes_revision() {
        let mut accounts = accounts();
        let (sender, receiver) = oneshot::channel();
        accounts.listing = Some((0, receiver));
        accounts.revision = 1;
        sender.send(Ok(vec![saved()])).unwrap();
        accounts.poll();
        assert!(accounts.view.connections.is_empty());
    }
    #[test]
    fn root_scope_and_identity_plan_projection_are_separate() {
        assert_eq!(
            accounts_root(Path::new("config.json")),
            PathBuf::from("config.json.siwc")
        );
        assert_eq!(
            status_labels(&ConnectionStatus::IdentityOnly),
            ("已登录", "未授权")
        );
        assert_eq!(
            status_labels(&ConnectionStatus::Ready),
            ("已登录", "已授权")
        );
    }
}
