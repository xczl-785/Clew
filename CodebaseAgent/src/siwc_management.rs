//! Application-owned asynchronous account operations. Tokens stay in siwc_auth.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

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
    pub message: String,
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
    result: oneshot::Receiver<Result<(Completion, bool), String>>,
}

type ConnectionListing = (u64, oneshot::Receiver<Result<Vec<SavedConnection>, String>>);

pub(crate) struct Accounts {
    root: PathBuf,
    view: AccountView,
    revision: u64,
    job: Option<AccountJob>,
    listing: Option<ConnectionListing>,
    next_refresh: Instant,
    notice_job: Option<(String, oneshot::Receiver<Result<(), String>>)>,
    listing_failures: u64,
    listing_last_report: Option<Instant>,
}

impl Accounts {
    pub fn new(root: PathBuf) -> Self {
        let mut accounts = Self {
            root,
            view: AccountView::default(),
            revision: 0,
            job: None,
            listing: None,
            next_refresh: Instant::now(),
            notice_job: None,
            listing_failures: 0,
            listing_last_report: None,
        };
        accounts.refresh();
        accounts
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
    pub fn message(&mut self, message: impl Into<String>) {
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
    pub fn acknowledge_usage(&mut self) -> Result<(), String> {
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
                        let connection = SiwcConnection::new(root, registration)
                            .map_err(|error| error.to_string())?;
                        connection
                            .acknowledge_usage_notice()
                            .map_err(|error| error.to_string())
                    }
                })
                .await
                .unwrap_or_else(|_| Err("首次使用提示确认未保存，请重试".to_owned()));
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
        if self.listing.is_some() {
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
                            .map_err(|error| error.to_string())
                    }
                })
                .await
                .unwrap_or_else(|_| Err("连接列表读取失败".to_owned()));
                if sender.send(result).is_err() {
                    tracing::info!(
                        event = "account_result_discarded",
                        reason = "receiver_closed"
                    );
                }
            }
            .in_current_span(),
        );
        self.view.loading = true;
        self.listing = Some((self.revision, receiver));
        self.next_refresh = Instant::now() + Duration::from_secs(2);
    }

    pub fn login(&mut self, registration: Option<String>) -> Result<(), String> {
        let operation = codebase_agent::logging::new_operation_id();
        let _span = tracing::info_span!("account_job", operation_id = operation.as_str()).entered();
        if self.busy() {
            return Err("已有账号操作进行中；先取消或等待完成".to_owned());
        }
        let registration = registration
            .map(Ok)
            .unwrap_or_else(codebase_agent::siwc_auth::new_registration_id)
            .map_err(|error| error.to_string())?;
        let connection = Arc::new(
            SiwcConnection::new(self.root.clone(), registration.clone())
                .map_err(|error| error.to_string())?,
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
        self.view.message = "正在准备浏览器授权…".to_owned();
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
                    .map_err(|error| error.to_string());
                let result = match result {
                    Ok(status) => {
                        let notice_connection = connection.clone();
                        match tokio::task::spawn_blocking({
                            let span = tracing::Span::current();
                            move || {
                                let _entered = span.enter();
                                let saved = notice_connection
                                    .saved_connection()
                                    .map_err(|error| error.to_string())?;
                                let notice =
                                    notice_connection.usage_notice_pending().unwrap_or(false);
                                Ok::<_, String>((saved, notice))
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
                            Err(_) => Err("连接已授权，但本地状态未确认；请刷新连接".to_owned()),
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

    pub fn disconnect(&mut self, registration: String) -> Result<(), String> {
        let operation = codebase_agent::logging::new_operation_id();
        let _span = tracing::info_span!("account_job", operation_id = operation.as_str()).entered();
        if self.busy() {
            return Err("已有账号操作进行中；先取消或等待完成".to_owned());
        }
        let connection = Arc::new(
            SiwcConnection::new(self.root.clone(), registration.clone())
                .map_err(|error| error.to_string())?,
        );
        let (sender, result) = oneshot::channel();
        let (_, progress) = mpsc::unbounded_channel();
        self.revision = self.revision.wrapping_add(1);
        self.view.running = true;
        self.view.registration = Some(registration);
        self.view.authorization_url = None;
        self.view.message = "正在断开本机连接并尝试撤销授权…".to_owned();
        tokio::spawn(
            async move {
                let result = connection
                    .disconnect()
                    .await
                    .map(|result| (Completion::Disconnected, result.remote_revoked))
                    .map_err(|error| error.to_string());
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
            self.view.message = "已取消等待；迟到结果不会绑定配置或改变工作模型".to_owned();
        }
        self.view.running = false;
        self.view.authorization_url = None;
        self.next_refresh = Instant::now();
    }

    pub fn poll(&mut self) -> (bool, Option<Result<Completion, String>>) {
        let mut changed = false;
        let mut completion = None;
        if let Some(job) = &mut self.job {
            while let Ok(progress) = job.progress.try_recv() {
                if job.revision == self.revision {
                    self.view.authorization_url = Some(progress.url);
                    self.view.browser_opened = progress.browser_opened;
                    self.view.message = if progress.browser_opened {
                        "等待浏览器授权，可取消"
                    } else {
                        "浏览器未打开；按O重试，或复制页面授权链接"
                    }
                    .to_owned();
                    changed = true;
                }
            }
            let result = match job.result.try_recv() {
                Ok(result) => Some(result),
                Err(oneshot::error::TryRecvError::Empty) => None,
                Err(_) => Some(Err("账号操作未返回结果；请重新检查连接".to_owned())),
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
                                } => {
                                    "已连接；使用你的ChatGPT计划，可在ChatGPT设置中管理".to_owned()
                                }
                                Completion::LoggedIn { .. } => {
                                    "身份已保存，计划使用尚未授权；可重新登录授权".to_owned()
                                }
                                Completion::Disconnected if flag => {
                                    "已在本机断开，远端撤销完成；配置和历史保留".to_owned()
                                }
                                Completion::Disconnected => {
                                    "已在本机断开，远端撤销未确认；可到ChatGPT设置管理授权"
                                        .to_owned()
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
                Err(_) => Some(Err("连接列表读取失败".to_owned())),
            };
            if let Some(result) = result {
                if *revision == self.revision {
                    match result {
                        Ok(connections) => {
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
                            self.view.message = error;
                        }
                    }
                }
                self.listing = None;
                self.view.loading = false;
                changed = true;
            }
        }
        if let Some((registration, receiver)) = &mut self.notice_job {
            let result = match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(oneshot::error::TryRecvError::Empty) => None,
                Err(_) => Some(Err("首次使用提示确认未保存，请重试".to_owned())),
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
            self.refresh();
        }
        (changed, completion)
    }
}

impl Drop for Accounts {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub(crate) fn status_labels(status: &ConnectionStatus) -> (&'static str, &'static str) {
    match status {
        ConnectionStatus::Ready => ("已登录", "已授权"),
        ConnectionStatus::IdentityOnly => ("已登录", "未授权"),
        ConnectionStatus::SignedOut => ("未登录", "不可使用"),
        ConnectionStatus::NeedsLogin => ("需要重新登录", "不可使用"),
        ConnectionStatus::RefreshUncertain => ("刷新结果不确定", "需要恢复连接"),
    }
}

pub(crate) fn open_url(url: &str) -> Result<(), String> {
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
        .map_err(|_| "无法打开系统浏览器；请使用页面显示的链接".to_owned())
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
