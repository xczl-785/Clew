use super::*;
use crate::{
    TurnCancellation,
    mcp::{
        connection::Negotiated,
        oauth::{self, OAuthAuthContext},
        transport::DispatchAdmission,
    },
    permissions::EffectivePermissions,
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use reqwest::Method;
use rmcp::model::{CallToolResult, ContentBlock, ListToolsResult, NumberOrString, RequestId};
use std::{
    fs::File,
    io::Read,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
};
use tokio::sync::watch;
use url::Url;
pub(in crate::mcp) struct Connection {
    auth: Arc<dyn OAuthAuthContext>,
    receipt: GoogleBinding,
    permissions: EffectivePermissions,
    stop: TurnCancellation,
    sent: Arc<AtomicBool>,
    active: watch::Sender<bool>,
    ordinal: AtomicI64,
}

impl Connection {
    pub(in crate::mcp) fn new(
        auth: Arc<dyn OAuthAuthContext>,
        receipt: &GoogleBinding,
        permissions: &EffectivePermissions,
    ) -> Result<Self, McpError> {
        Ok(Self {
            auth,
            receipt: receipt.clone(),
            permissions: permissions.clone(),
            stop: TurnCancellation::new(),
            sent: Arc::new(AtomicBool::new(false)),
            active: watch::channel(false).0,
            ordinal: AtomicI64::new(1),
        })
    }

    pub(in crate::mcp) async fn initialize(&self) -> Result<Negotiated, McpError> {
        if !self.auth_current().await {
            return Err(McpError::AuthRequired);
        }
        Ok(Negotiated {
            version: "2025-11-25",
            tools: true,
            resources: false,
            bytes: 0,
        })
    }

    pub(in crate::mcp) fn list(
        &self,
        cursor: Option<String>,
        limit: usize,
    ) -> Result<(ListToolsResult, usize), McpError> {
        if cursor.is_some() || !self.is_open() {
            return Err(McpError::Catalog);
        }
        let tools: Vec<_> = ACTIONS
            .iter()
            .filter(|action| self.receipt.allows(action.name))
            .map(tool_definition)
            .collect();
        let text = json!({"tools":tools}).to_string();
        if text.len() > limit {
            return Err(McpError::ResponseTooLarge);
        }
        Ok((
            serde_json::from_str(&text).map_err(|_| McpError::Catalog)?,
            text.len(),
        ))
    }

    pub(in crate::mcp) fn call_id(&self) -> RequestId {
        NumberOrString::Number(self.ordinal.fetch_add(1, Ordering::Relaxed))
    }
    pub(in crate::mcp) fn begin_call(&self) -> bool {
        self.sent.store(false, Ordering::SeqCst);
        self.is_open() && !*self.active.borrow()
    }
    pub(in crate::mcp) fn call_dispatched(&self) -> bool {
        self.sent.load(Ordering::SeqCst)
    }
    pub(in crate::mcp) fn is_open(&self) -> bool {
        !self.stop.is_cancelled()
    }
    pub(in crate::mcp) fn close(&self) {
        self.stop.cancel();
    }
    pub(in crate::mcp) async fn wait_closed(&self) -> bool {
        let mut active = self.active.subscribe();
        if active.wait_for(|active| !*active).await.is_err() {
            return false;
        }
        true
    }

    pub(in crate::mcp) async fn call(
        &self,
        name: String,
        args: Map<String, Value>,
        admission: DispatchAdmission,
    ) -> Result<CallToolResult, McpError> {
        if !self.receipt.allows(&name) {
            return Err(McpError::StaleTool);
        }
        validate(&name, &args)?;
        let admit = admission.ok_or(McpError::LaunchDenied)?;
        self.active.send_replace(true);
        let _active = ActiveWorker(self.active.clone());
        let upload = if name == "upload_file" {
            let p = self.permissions.clone();
            let file = args["filePath"].as_str().unwrap().to_owned();
            Some(
                tokio::task::spawn_blocking(move || snapshot_upload(&file, &p))
                    .await
                    .map_err(|_| McpError::Unavailable)??,
            )
        } else {
            None
        };
        let client = oauth::build_resource_client().map_err(|_| McpError::Unavailable)?;
        let request = Request {
            conn: self,
            client,
            admit: &*admit,
            name: &name,
        };
        let value = request.execute(&args, upload).await?;
        Ok(CallToolResult::success(vec![ContentBlock::text(
            json!({"trust":"external_untrusted","data":value}).to_string(),
        )]))
    }
    pub(in crate::mcp) async fn auth_current(&self) -> bool {
        self.auth.google_current(&self.receipt).await
    }
}
impl Drop for Connection {
    fn drop(&mut self) {
        self.close();
    }
}
struct ActiveWorker(watch::Sender<bool>);
impl Drop for ActiveWorker {
    fn drop(&mut self) {
        self.0.send_replace(false);
    }
}

const MAX_UPLOAD: u64 = 100 * 1024 * 1024;

type UploadSnapshot = File;
fn snapshot_upload(
    source: &str,
    permissions: &EffectivePermissions,
) -> Result<UploadSnapshot, McpError> {
    if !is_upload_path(source) {
        return Err(McpError::InvalidArguments);
    }
    let logical = permissions.workspace().join(source);
    if !permissions.can_read_with_repository_tool(&logical)
        || canonical(&logical).ok().as_deref() != Some(logical.as_path())
    {
        return Err(McpError::AccessDenied);
    }
    // No special files/aliases. Verify the actual open handle, not only a
    // path checked before open, so a renamed parent cannot select a new target.
    let info = std::fs::symlink_metadata(&logical).map_err(|_| McpError::InvalidArguments)?;
    if !info.is_file() || redirected(&info) || info.len() > MAX_UPLOAD {
        return Err(McpError::InvalidArguments);
    }
    let mut input = open_upload(&logical)?;
    let opened = input.metadata().map_err(|_| McpError::AccessDenied)?;
    if !opened.is_file()
        || redirected(&opened)
        || opened.len() != info.len()
        || opened.modified().ok() != info.modified().ok()
    {
        return Err(McpError::AccessDenied);
    }
    // Retain the open handle. A path swap after approval cannot replace the uploaded bytes.
    let mut output = tempfile::tempfile().map_err(|_| McpError::Unavailable)?;
    let bytes = std::io::copy(&mut (&mut input).take(MAX_UPLOAD + 1), &mut output)
        .map_err(|_| McpError::Unavailable)?;
    let finished = input.metadata().map_err(|_| McpError::AccessDenied)?;
    if bytes > MAX_UPLOAD
        || bytes != opened.len()
        || finished.modified().ok() != opened.modified().ok()
        || finished.len() != opened.len()
    {
        return Err(McpError::AccessDenied);
    }
    std::io::Seek::rewind(&mut output).map_err(|_| McpError::Unavailable)?;
    Ok(output)
}

#[cfg(target_os = "macos")]
fn open_upload(path: &Path) -> Result<File, McpError> {
    use std::{
        ffi::CStr,
        os::{
            fd::AsRawFd,
            unix::{
                ffi::OsStrExt,
                fs::{MetadataExt, OpenOptionsExt},
            },
        },
    };
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| McpError::AccessDenied)?;
    let mut resolved = [0 as libc::c_char; libc::PATH_MAX as usize];
    // F_GETPATH writes at most PATH_MAX bytes to this owned buffer.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, resolved.as_mut_ptr()) } != 0
        || resolved.last().copied() != Some(0)
    {
        return Err(McpError::AccessDenied);
    }
    // The fixed buffer is nul-terminated, checked above even on OS failure.
    let resolved = unsafe { CStr::from_ptr(resolved.as_ptr()) }.to_bytes();
    if resolved != path.as_os_str().as_bytes()
        || file.metadata().map_err(|_| McpError::AccessDenied)?.nlink() != 1
    {
        return Err(McpError::AccessDenied);
    }
    Ok(file)
}

#[cfg(target_os = "linux")]
fn open_upload(path: &Path) -> Result<File, McpError> {
    use std::os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    };
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| McpError::AccessDenied)?;
    let resolved = std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
        .map_err(|_| McpError::AccessDenied)?;
    if resolved != path || file.metadata().map_err(|_| McpError::AccessDenied)?.nlink() != 1 {
        return Err(McpError::AccessDenied);
    }
    Ok(file)
}

#[cfg(windows)]
fn open_upload(path: &Path) -> Result<File, McpError> {
    use std::{
        ffi::OsString,
        os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, GetFileInformationByHandle,
        GetFinalPathNameByHandleW,
    };
    let file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| McpError::AccessDenied)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // Read only the fixed-size metadata for the live file handle.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.nNumberOfLinks != 1
        || info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0
    {
        return Err(McpError::AccessDenied);
    }
    let mut resolved = vec![0; 32768];
    // OS returns the canonical normalized volume name for this live handle.
    let length = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            resolved.as_mut_ptr(),
            resolved.len() as u32,
            0,
        )
    } as usize;
    if length == 0
        || length >= resolved.len()
        || dunce::simplified(Path::new(&OsString::from_wide(&resolved[..length])))
            != dunce::simplified(path)
    {
        return Err(McpError::AccessDenied);
    }
    Ok(file)
}

fn redirected(info: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    info.file_type().is_symlink()
}

fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    #[cfg(windows)]
    return dunce::canonicalize(path);
    #[cfg(not(windows))]
    path.canonicalize()
}

const DRIVE: &str = "https://www.googleapis.com/drive/v3/files";
const GMAIL: &str = "https://gmail.googleapis.com/gmail/v1/users/me";
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3/files";
const MIB: usize = 1024 * 1024;
type ResultOf<T> = Result<T, McpError>;

struct Request<'a> {
    conn: &'a Connection,
    client: crate::mcp::http_route::WireClient,
    admit: &'a (dyn Fn() -> ResultOf<()> + Send + Sync),
    name: &'a str,
}
impl Request<'_> {
    async fn send(
        &self,
        method: Method,
        url: Url,
        content: &str,
        body: Vec<u8>,
        range: Option<String>,
    ) -> ResultOf<reqwest::Response> {
        use tracing::instrument::WithSubscriber;
        let mut rejected = None;
        loop {
            let token = self
                .conn
                .auth
                .google_access(&self.conn.receipt, self.name, rejected.as_deref())
                .await
                .map_err(crate::mcp::transport::auth_error)?;
            let mut req = self
                .client
                .request(method.clone(), url.clone())
                .bearer_auth(&token);
            if method != Method::GET {
                req = req.header("Content-Type", content).body(body.clone());
            }
            if let Some(r) = &range {
                req = req.header("Content-Range", r)
            }
            (self.admit)()?;
            if !self.conn.is_open() {
                return Err(McpError::Stopped);
            }
            self.conn.sent.store(true, Ordering::SeqCst);
            let response = self
                .client
                .send(req)
                .with_subscriber(tracing::Dispatch::new(
                    tracing::subscriber::NoSubscriber::default(),
                ))
                .await
                .map_err(|_| McpError::Unavailable)?;
            if response.status().as_u16() == 401 {
                if method == Method::GET && rejected.is_none() {
                    rejected = Some(token);
                    continue;
                }
                return Err(McpError::AuthRequired);
            }
            if !response.status().is_success()
                && !(range.is_some() && response.status().as_u16() == 308)
            {
                return Err(McpError::RemoteError);
            }
            return Ok(response);
        }
    }
    async fn get(&self, endpoint: &str, params: &[(&str, &str)]) -> ResultOf<reqwest::Response> {
        let mut url = Url::parse(endpoint).map_err(|_| McpError::InvalidArguments)?;
        if !params.is_empty() {
            url.query_pairs_mut().extend_pairs(params.iter().copied());
        }
        self.send(Method::GET, url, "", vec![], None).await
    }
    async fn json(&self, endpoint: &str, params: &[(&str, &str)]) -> ResultOf<Value> {
        json_response(self.get(endpoint, params).await?).await
    }
    async fn execute(
        &self,
        args: &Map<String, Value>,
        upload: Option<UploadSnapshot>,
    ) -> ResultOf<Value> {
        let arg = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("");
        match self.name {
            "search_files" | "search_threads" => {
                let mut params = vec![("q", arg("query"))];
                if let Some(page) = args.get("pageToken") {
                    params.push((
                        "pageToken",
                        page.as_str().ok_or(McpError::InvalidArguments)?,
                    ))
                }
                if self.name == "search_files" {
                    params.push((
                        "fields",
                        "nextPageToken,files(id,name,mimeType,webViewLink,size,modifiedTime)",
                    ));
                    self.json(DRIVE, &params).await
                } else {
                    self.json(&format!("{GMAIL}/threads"), &params).await
                }
            }
            "read_file_content" => {
                let file = format!("{DRIVE}/{}", arg("fileId"));
                let meta = self
                    .json(&file, &[("fields", "id,name,mimeType,webViewLink")])
                    .await?;
                let mime = meta["mimeType"].as_str().ok_or(McpError::Protocol)?;
                let data = match mime {
                    "application/vnd.google-apps.document"
                    | "application/vnd.google-apps.presentation"
                    | "application/vnd.google-apps.spreadsheet" => {
                        let format = if mime.ends_with(".spreadsheet") {
                            "text/csv"
                        } else {
                            "text/plain"
                        };
                        self.get(&format!("{file}/export"), &[("mimeType", format)])
                            .await?
                    }
                    _ => self.get(&file, &[("alt", "media")]).await?,
                };
                let text = String::from_utf8(bytes(data, 10 * MIB).await?)
                    .map_err(|_| McpError::Protocol)?;
                Ok(json!({"file":meta,"text":text}))
            }
            "create_file" | "upload_file" => {
                self.upload(arg("title"), arg("textContent"), upload).await
            }
            "get_thread" => {
                let mut thread = self
                    .json(
                        &format!("{GMAIL}/threads/{}", arg("threadId")),
                        &[("format", "full")],
                    )
                    .await?;
                for msg in thread["messages"]
                    .as_array_mut()
                    .ok_or(McpError::Protocol)?
                {
                    let mut attachments = vec![];
                    let mut text = String::new();
                    let mut html = String::new();
                    visit(&msg["payload"], "0", &mut |part, path| {
                        if let Some(id) = attachment_id(part, path) {
                            attachments.push(json!({"messageId":msg["id"],"attachmentId":id,"filename":part["filename"],"mimeType":part["mimeType"],"size":part["body"]["size"]}))
                        } else if (part["mimeType"] == "text/plain"
                            || part["mimeType"] == "text/html")
                            && let Some(raw) = part["body"]["data"].as_str()
                            && let Ok(data) = decode(raw)
                        {
                            if part["mimeType"] == "text/html" {
                                html.push_str(&String::from_utf8_lossy(&data))
                            } else {
                                text.push_str(&String::from_utf8_lossy(&data));
                            }
                        }
                    });
                    if text.is_empty() {
                        text = html;
                    }
                    *msg = json!({"id":msg["id"],"snippet":msg["snippet"],"headers":msg["payload"]["headers"],"text":text,"attachments":attachments});
                }
                Ok(thread)
            }
            "extract_attachment" => {
                let msg = arg("messageId");
                let id = arg("attachmentId");
                let url = format!("{GMAIL}/messages/{msg}");
                let message = self.json(&url, &[("format", "full")]).await?;
                let mut found = None;
                visit(&message["payload"], "0", &mut |part, path| {
                    if attachment_id(part, path).as_deref() == Some(id) {
                        found = Some(part)
                    }
                });
                let part = found.ok_or(McpError::InvalidArguments)?;
                if part["body"]["size"].as_u64().unwrap_or(0) > 25 * MIB as u64 {
                    return Err(McpError::ResponseTooLarge);
                }
                let data = if part["body"]["attachmentId"].is_string() {
                    let value = self.json(&format!("{url}/attachments/{id}"), &[]).await?;
                    decode(value["data"].as_str().ok_or(McpError::Protocol)?)?
                } else {
                    decode(part["body"]["data"].as_str().ok_or(McpError::Protocol)?)?
                };
                if data.len() > 25 * MIB {
                    return Err(McpError::ResponseTooLarge);
                }
                let file = part["filename"].as_str().unwrap_or("").to_owned();
                let args = args.clone();
                tokio::task::spawn_blocking(move || super::attachment::extract(&file, &data, &args))
                    .await
                    .map_err(|_| McpError::Protocol)?
            }
            "reply" | "create_draft" | "send_message" => {
                let draft = self.name == "create_draft";
                let original = if !self.conn.receipt.gmail {
                    if self.name == "reply" || args.contains_key("threadId") {
                        if !args.contains_key("threadId")
                            || !args.contains_key("subject")
                            || !args.contains_key("inReplyTo")
                        {
                            return Err(McpError::InvalidArguments);
                        }
                        Some(
                            json!({"threadId":args["threadId"],"payload":{"headers":[{"name":"Message-ID","value":args["inReplyTo"]},{"name":"Subject","value":args["subject"]},{"name":"References","value":arg("references")}]}}),
                        )
                    } else {
                        None
                    }
                } else if self.name == "reply" {
                    Some(
                        self.json(
                            &format!("{GMAIL}/messages/{}", arg("messageId")),
                            &[("format", "metadata")],
                        )
                        .await?,
                    )
                } else if draft && args.contains_key("threadId") {
                    Some(
                        self.json(
                            &format!("{GMAIL}/threads/{}", arg("threadId")),
                            &[("format", "metadata")],
                        )
                        .await?["messages"]
                            .as_array()
                            .and_then(|a| a.last())
                            .cloned()
                            .ok_or(McpError::Protocol)?,
                    )
                } else {
                    None
                };
                if let (Some(thread), Some(parent)) = (args.get("threadId"), original.as_ref())
                    && thread != &parent["threadId"]
                {
                    return Err(McpError::InvalidArguments);
                }
                let message = mail(args, original.as_ref())?;
                let (path, body) = if draft {
                    ("drafts", json!({"message":message}))
                } else {
                    ("messages/send", message)
                };
                let url = Url::parse(&format!("{GMAIL}/{path}")).unwrap();
                let mut receipt = json_response(
                    self.send(
                        Method::POST,
                        url,
                        "application/json",
                        body.to_string().into_bytes(),
                        None,
                    )
                    .await?,
                )
                .await?;
                if draft {
                    receipt["message"]
                        .as_object_mut()
                        .map(|obj| obj.remove("raw"));
                }
                Ok(receipt)
            }
            _ => Err(McpError::StaleTool),
        }
    }
    async fn upload(
        &self,
        title: &str,
        text: &str,
        file: Option<UploadSnapshot>,
    ) -> ResultOf<Value> {
        let (mut input, size, mime): (Box<dyn Read + Send>, u64, &str) = if let Some(f) = file {
            let n = f.metadata().map_err(|_| McpError::AccessDenied)?.len();
            (Box::new(f), n, "application/octet-stream")
        } else {
            (Box::new(text.as_bytes()), text.len() as u64, "text/plain")
        };
        let init = self
            .send(
                Method::POST,
                Url::parse(&format!("{UPLOAD}?uploadType=resumable")).unwrap(),
                "application/json",
                json!({"name":title,"mimeType":mime})
                    .to_string()
                    .into_bytes(),
                None,
            )
            .await?;
        let url = init
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| Url::parse(s).ok())
            .filter(|u| {
                u.as_str().starts_with("https://www.googleapis.com/")
                    && u.path() == "/upload/drive/v3/files"
            })
            .ok_or(McpError::Protocol)?;
        let mut offset = 0;
        loop {
            let mut chunk = vec![0; (size - offset).min(4 * MIB as u64) as usize];
            input
                .read_exact(&mut chunk)
                .map_err(|_| McpError::AccessDenied)?;
            let end = offset + chunk.len() as u64;
            let mut sent_from = offset;
            loop {
                let range = (size != 0).then(|| format!("bytes {sent_from}-{}/{size}", end - 1));
                let response = self
                    .send(
                        Method::PUT,
                        url.clone(),
                        mime,
                        chunk[(sent_from - offset) as usize..].to_vec(),
                        range,
                    )
                    .await?;
                if end == size && response.status().is_success() {
                    return json_response(response).await;
                }
                if response.status().as_u16() != 308 {
                    return Err(McpError::Protocol);
                }
                sent_from = confirmed_upload_offset(
                    response
                        .headers()
                        .get("range")
                        .and_then(|v| v.to_str().ok()),
                    sent_from,
                    end,
                )?;
                if sent_from == end {
                    // A final chunk must return a completed resource receipt.
                    if end == size {
                        return Err(McpError::Protocol);
                    }
                    break;
                }
                // Only retransmit the explicitly unacknowledged suffix of this
                // buffered chunk; never reread or advance the underlying file.
            }
            offset = end;
        }
    }
}
fn confirmed_upload_offset(range: Option<&str>, start: u64, end: u64) -> ResultOf<u64> {
    let next = range
        .and_then(|v| v.strip_prefix("bytes=0-"))
        .and_then(|v| v.parse::<u64>().ok())
        .and_then(|last| last.checked_add(1))
        .ok_or(McpError::Protocol)?;
    if next <= start || next > end {
        return Err(McpError::Protocol);
    }
    Ok(next)
}

#[cfg(test)]
#[test]
fn upload_accepts_partial_acknowledgement_without_skipping_bytes() {
    assert_eq!(
        confirmed_upload_offset(Some("bytes=0-511"), 256, 1024).unwrap(),
        512
    );
    assert_eq!(
        confirmed_upload_offset(Some("bytes=0-1023"), 512, 1024).unwrap(),
        1024
    );
    for range in [
        None,
        Some("bytes=0-255"),
        Some("bytes=0-1024"),
        Some("bytes=1-511"),
    ] {
        assert!(confirmed_upload_offset(range, 256, 1024).is_err());
    }
}

async fn bytes(mut r: reqwest::Response, limit: usize) -> ResultOf<Vec<u8>> {
    let mut data = vec![];
    while let Some(chunk) = r.chunk().await.map_err(|_| McpError::Unavailable)? {
        if data.len() + chunk.len() > limit {
            return Err(McpError::ResponseTooLarge);
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}
async fn json_response(response: reqwest::Response) -> ResultOf<Value> {
    serde_json::from_slice(&bytes(response, 48 * MIB).await?).map_err(|_| McpError::Protocol)
}
fn decode(value: &str) -> ResultOf<Vec<u8>> {
    URL_SAFE_NO_PAD
        .decode(value.trim_end_matches('='))
        .map_err(|_| McpError::Protocol)
}
fn visit<'a>(part: &'a Value, path: &str, f: &mut impl FnMut(&'a Value, &str)) {
    f(part, path);
    if let Some(parts) = part["parts"].as_array() {
        for (i, p) in parts.iter().enumerate() {
            visit(p, &format!("{path}_{i}"), f)
        }
    }
}
fn attachment_id(part: &Value, path: &str) -> Option<String> {
    part["body"]["attachmentId"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| {
            (part["filename"].as_str().is_some_and(|s| !s.is_empty())
                && part["body"]["data"].is_string())
            .then(|| format!("inline_{path}"))
        })
}
fn encoded_subject(mut subject: &str) -> String {
    let mut parts = vec![];
    while !subject.is_empty() {
        let end = subject.floor_char_boundary(42.min(subject.len()));
        parts.push(format!("=?UTF-8?B?{}?=", STANDARD.encode(&subject[..end])));
        subject = &subject[end..]
    }
    parts.join("\r\n ")
}
fn mail(args: &Map<String, Value>, original: Option<&Value>) -> ResultOf<Value> {
    let recipients = args["to"]
        .as_array()
        .ok_or(McpError::InvalidArguments)?
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(",\r\n ");
    let mut headers = format!("To: {recipients}\r\n");
    let mut message = json!({});
    let subject = if let Some(msg) = original {
        let header = |key: &str| {
            msg["payload"]["headers"].as_array()?.iter().find(|h| {
                h["name"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(key))
            })?["value"]
                .as_str()
                .filter(|v| !v.chars().any(char::is_control))
        };
        let id = header("Message-ID").ok_or(McpError::Protocol)?;
        let refs = header("References").unwrap_or("");
        headers.push_str(&format!("In-Reply-To: {id}\r\nReferences: {refs} {id}\r\n"));
        message["threadId"] =
            Value::String(msg["threadId"].as_str().ok_or(McpError::Protocol)?.into());
        header("Subject").unwrap_or("")
    } else {
        args["subject"].as_str().ok_or(McpError::InvalidArguments)?
    };
    let body = STANDARD.encode(args["body"].as_str().ok_or(McpError::InvalidArguments)?);
    headers.push_str(&format!("Subject: {}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n",encoded_subject(subject)));
    for line in body.as_bytes().chunks(76) {
        headers.push_str(std::str::from_utf8(line).unwrap());
        headers.push_str("\r\n")
    }
    message["raw"] = Value::String(URL_SAFE_NO_PAD.encode(headers));
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::future::BoxFuture;
    use oauth::{OAuthAccess, OAuthBinding, OAuthError};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    struct Auth;
    impl OAuthAuthContext for Auth {
        fn google_current<'a>(&'a self, _: &'a GoogleBinding) -> BoxFuture<'a, bool> {
            Box::pin(async { true })
        }
        fn google_access<'a>(
            &'a self,
            _: &'a GoogleBinding,
            _: &'a str,
            rejected: Option<&'a str>,
        ) -> BoxFuture<'a, Result<String, OAuthError>> {
            Box::pin(async move {
                Ok(if rejected.is_some() {
                    "renewed"
                } else {
                    "first"
                }
                .into())
            })
        }
        fn access<'a>(
            &'a self,
            _: &'a OAuthBinding,
            _: &'a TurnCancellation,
        ) -> BoxFuture<'a, Result<Option<OAuthAccess>, OAuthError>> {
            unreachable!()
        }
        fn current<'a>(
            &'a self,
            _: &'a OAuthBinding,
            _: u64,
        ) -> BoxFuture<'a, Result<bool, OAuthError>> {
            unreachable!()
        }
    }
    #[tokio::test]
    async fn google_rest_only_retries_get_on_401() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let fixture = tokio::spawn(async move {
            for (method, token, status) in [
                ("GET", "first", 401),
                ("GET", "renewed", 200),
                ("POST", "first", 401),
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0; 2048];
                let len = socket.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..len]);
                assert!(req.starts_with(method) && req.contains(&format!("Bearer {token}")));
                socket.write_all(format!("HTTP/1.1 {status} Test\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").as_bytes()).await.unwrap();
            }
        });
        let binding = GoogleBinding {
            id: "fixture".into(),
            gmail: true,
            can_gmail_write: true,
            ..Default::default()
        };
        let conn = Connection::new(
            Arc::new(Auth),
            &binding,
            &EffectivePermissions::repository_read_only(std::env::current_dir().unwrap()),
        )
        .unwrap();
        let mut req = Request {
            conn: &conn,
            client: reqwest::Client::builder()
                .no_proxy()
                .build()
                .unwrap()
                .into(),
            name: "get_thread",
            admit: &|| Ok(()),
        };
        assert!(
            req.send(Method::GET, url.clone(), "", vec![], None)
                .await
                .unwrap()
                .status()
                .is_success()
        );
        req.name = "send_message";
        assert!(matches!(
            req.send(Method::POST, url, "application/json", vec![], None)
                .await,
            Err(McpError::AuthRequired)
        ));
        fixture.await.unwrap();
    }
    #[test]
    fn google_reply_draft_keeps_original_thread_and_explicit_recipient_only() {
        let args = json!({"to":["alice@example.invalid"],"threadId":"t","body":"报价"});
        validate("create_draft", args.as_object().unwrap()).unwrap();
        let original = json!({"threadId":"t","payload":{"headers":[{"name":"From","value":"other@example.invalid"},{"name":"Message-ID","value":"<original>"},{"name":"Subject","value":"报价"}]}});
        let draft = mail(args.as_object().unwrap(), Some(&original)).unwrap();
        let raw = String::from_utf8(decode(draft["raw"].as_str().unwrap()).unwrap()).unwrap();
        assert_eq!(draft["threadId"], "t");
        assert!(
            raw.contains("To: alice@example.invalid")
                && raw.contains("In-Reply-To: <original>")
                && !raw.contains("other@example.invalid")
        );
        let bad = json!({"to":["alice@example.invalid","Alice@example.invalid"],"subject":"test","body":"duplicate"});
        assert!(validate("send_message", bad.as_object().unwrap()).is_err());
    }
    #[test]
    fn google_inline_quotes_and_external_attachments_are_referenced_separately() {
        let part = json!({"parts":[{"filename":"price.csv","body":{"data":"YTE"}},{"filename":"logo.png","body":{"attachmentId":"opaque"}}]});
        let mut ids = vec![];
        visit(&part, "0", &mut |p, path| {
            ids.extend(attachment_id(p, path))
        });
        assert_eq!(ids, vec!["inline_0_0", "opaque"])
    }
}
