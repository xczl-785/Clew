//! Fixed, typed Google Workspace read and write operations. Catalog discovery never executes the CLI.
use super::McpError;
use ring::digest::{Context, SHA256};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

pub const OWNER: &str = "google-workspace";
pub const SERVER: &str = "clew_google_workspace";
const MAX_BINARY_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpGuidedCliReceipt {
    pub executable: PathBuf,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_drive_write: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_gmail_write: Option<bool>,
}

pub struct McpGuidedCliProbe {
    pub stdout: Vec<u8>,
    pub success: bool,
}

impl McpGuidedCliReceipt {
    /// A host capability enrollment check, not a subprocess. The caller separately
    /// verifies readiness and records the user's affirmative enable operation.
    pub fn inspect(path: &Path) -> Result<Self, McpError> {
        if !path.is_absolute() {
            return Err(McpError::LaunchDenied);
        }
        let executable = canonical(path).map_err(|_| McpError::Unavailable)?;
        if !expected_name(&executable) {
            return Err(McpError::LaunchDenied);
        }
        let mut file = File::open(&executable).map_err(|_| McpError::Unavailable)?;
        let meta = file.metadata().map_err(|_| McpError::Unavailable)?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_BINARY_BYTES {
            return Err(McpError::LaunchDenied);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o111 == 0 {
                return Err(McpError::LaunchDenied);
            }
        }
        let mut header = [0; 64];
        file.read_exact(&mut header)
            .map_err(|_| McpError::LaunchDenied)?;
        if !native_header(&header, &mut file) {
            return Err(McpError::LaunchDenied);
        }
        file.seek(SeekFrom::Start(0))
            .map_err(|_| McpError::Unavailable)?;
        let mut hash = Context::new(&SHA256);
        let mut file = file.take(MAX_BINARY_BYTES + 1);
        let mut bytes = [0; 65536];
        let mut total = 0;
        loop {
            let size = file.read(&mut bytes).map_err(|_| McpError::Unavailable)?;
            if size == 0 {
                break;
            }
            total += size as u64;
            hash.update(&bytes[..size]);
        }
        if total != meta.len() {
            return Err(McpError::LaunchDenied);
        }
        let sha256 = hex_digest(hash);
        Ok(Self {
            executable,
            sha256,
            auth_fingerprint: None,
            can_drive_write: None,
            can_gmail_write: None,
        })
    }

    pub(super) fn well_formed(&self) -> bool {
        self.executable.is_absolute()
            && expected_name(&self.executable)
            && is_digest(&self.sha256)
            && self.auth_fingerprint.as_deref().is_some_and(is_digest)
    }

    /// Identity of the current OS user's official local CLI authorization files.
    /// Neither file is decoded, read, or copied; only protected-path metadata enters this hash.
    pub fn local_auth_fingerprint() -> Result<String, McpError> {
        auth_fingerprint(&auth_root()?)
    }

    pub fn auth_current(&self) -> bool {
        self.auth_fingerprint.as_ref().is_some_and(|expected| {
            Self::local_auth_fingerprint().is_ok_and(|actual| &actual == expected)
        })
    }

    fn verify(&self) -> Result<(), McpError> {
        let current = Self::inspect(&self.executable)?;
        if current.executable == self.executable && current.sha256 == self.sha256 {
            Ok(())
        } else {
            Err(McpError::LaunchDenied)
        }
    }

    fn verify_auth(&self) -> Result<(), McpError> {
        if self.auth_current() {
            Ok(())
        } else {
            Err(McpError::AuthRequired)
        }
    }
}

fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn hex_digest(hash: Context) -> String {
    hash.finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn auth_root() -> Result<PathBuf, McpError> {
    #[cfg(target_os = "macos")]
    let (key, suffix) = ("HOME", "Library/Application Support/gwscli");
    #[cfg(windows)]
    let (key, suffix) = ("APPDATA", "gwscli");
    #[cfg(any(windows, target_os = "macos"))]
    {
        let home = std::env::var_os(key)
            .map(PathBuf::from)
            .ok_or(McpError::AuthRequired)?;
        if !home.is_absolute() {
            return Err(McpError::AuthRequired);
        }
        Ok(home.join(suffix))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    Err(McpError::UnsupportedPlatform)
}

fn auth_fingerprint(root: &Path) -> Result<String, McpError> {
    use std::time::UNIX_EPOCH;
    if !root.is_absolute() || canonical(root).map_err(|_| McpError::AuthRequired)? != root {
        return Err(McpError::AuthRequired);
    }
    // Reject aliases even when their final resolved destination is identical.
    for ancestor in root.ancestors() {
        let info = std::fs::symlink_metadata(ancestor).map_err(|_| McpError::AuthRequired)?;
        if !info.is_dir() || redirected(&info) {
            return Err(McpError::AuthRequired);
        }
    }
    let mut hash = Context::new(&SHA256);
    hash.update(b"clew-guided-gwscli-local-auth-v1");
    hash.update(root.as_os_str().as_encoded_bytes());
    for name in ["client_credentials.json", "token.json"] {
        let path = root.join(name);
        let info = std::fs::symlink_metadata(&path).map_err(|_| McpError::AuthRequired)?;
        if !info.is_file() || redirected(&info) || info.len() == 0 {
            return Err(McpError::AuthRequired);
        }
        let modified = info
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .ok_or(McpError::AuthRequired)?;
        hash.update(name.as_bytes());
        hash.update(&info.len().to_le_bytes());
        hash.update(&modified.as_secs().to_le_bytes());
        hash.update(&modified.subsec_nanos().to_le_bytes());
        add_file_identity(&path, &info, &mut hash)?;
    }
    Ok(hex_digest(hash))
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

#[cfg(unix)]
fn add_file_identity(
    _path: &Path,
    info: &std::fs::Metadata,
    hash: &mut Context,
) -> Result<(), McpError> {
    use std::os::unix::fs::MetadataExt;
    if info.nlink() != 1 {
        return Err(McpError::AuthRequired);
    }
    hash.update(&info.dev().to_le_bytes());
    hash.update(&info.ino().to_le_bytes());
    hash.update(&info.ctime().to_le_bytes());
    hash.update(&info.ctime_nsec().to_le_bytes());
    Ok(())
}

#[cfg(windows)]
fn add_file_identity(
    path: &Path,
    info: &std::fs::Metadata,
    hash: &mut Context,
) -> Result<(), McpError> {
    use std::{
        fs::OpenOptions,
        os::windows::{
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
        },
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
        GetFileInformationByHandle,
    };
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| McpError::AuthRequired)?;
    let mut handle_info = BY_HANDLE_FILE_INFORMATION::default();
    // The live metadata-only handle is not granted FILE_READ_DATA. The OS writes only the fixed metadata record.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut handle_info) } == 0
        || handle_info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)
            != 0
        || handle_info.nNumberOfLinks != 1
    {
        return Err(McpError::AuthRequired);
    }
    let modified = (u64::from(handle_info.ftLastWriteTime.dwHighDateTime) << 32)
        | u64::from(handle_info.ftLastWriteTime.dwLowDateTime);
    let len = (u64::from(handle_info.nFileSizeHigh) << 32) | u64::from(handle_info.nFileSizeLow);
    if modified != info.last_write_time() || len != info.file_size() {
        return Err(McpError::AuthRequired);
    }
    hash.update(&handle_info.dwVolumeSerialNumber.to_le_bytes());
    hash.update(&handle_info.nFileIndexHigh.to_le_bytes());
    hash.update(&handle_info.nFileIndexLow.to_le_bytes());
    Ok(())
}

fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    #[cfg(windows)]
    return dunce::canonicalize(path);
    #[cfg(not(windows))]
    path.canonicalize()
}

fn expected_name(path: &Path) -> bool {
    path.file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|name| {
            if cfg!(windows) {
                name.eq_ignore_ascii_case("gwscli.exe")
            } else {
                name == "gwscli"
            }
        })
}

fn native_header(header: &[u8; 64], _file: &mut File) -> bool {
    #[cfg(target_os = "macos")]
    return matches!(
        &header[..4],
        b"\xcf\xfa\xed\xfe"
            | b"\xfe\xed\xfa\xcf"
            | b"\xca\xfe\xba\xbe"
            | b"\xca\xfe\xba\xbf"
            | b"\xbe\xba\xfe\xca"
            | b"\xbf\xba\xfe\xca"
    );
    #[cfg(windows)]
    {
        if &header[..2] != b"MZ" {
            return false;
        }
        let pos = u32::from_le_bytes(header[60..64].try_into().unwrap()) as u64;
        let mut signature = [0; 4];
        return (64..=1024 * 1024).contains(&pos)
            && _file.seek(SeekFrom::Start(pos)).is_ok()
            && _file.read_exact(&mut signature).is_ok()
            && &signature == b"PE\0\0";
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = header;
        false
    }
}

#[derive(Clone, Copy)]
enum Field {
    Query,
    Id,
    Line,
    Text,
    Recipients,
    UploadPath,
}

impl Field {
    fn schema(self) -> Value {
        match self {
            Self::Recipients => {
                json!({"type":"array","items":{"type":"string"},"minItems":1,"maxItems":8})
            }
            _ => json!({"type":"string"}),
        }
    }
}

#[derive(Clone, Copy)]
struct Action {
    name: &'static str,
    service: &'static str,
    command: &'static str,
    fields: &'static [(&'static str, Field)],
    read_only: bool,
    irreversible: bool,
    description: &'static str,
}

const ACTIONS: [Action; 9] = [
    Action {
        name: "search_files",
        service: "drive",
        command: "search_files",
        fields: &[("query", Field::Query)],
        read_only: true,
        irreversible: false,
        description: "Search Google Drive using a Drive query; returns matching file IDs and metadata.",
    },
    Action {
        name: "read_file_content",
        service: "drive",
        command: "read_file_content",
        fields: &[("fileId", Field::Id)],
        read_only: true,
        irreversible: false,
        description: "Read content for an exact Google Drive file ID returned by search or supplied by the user. Does not download a file.",
    },
    Action {
        name: "search_threads",
        service: "gmail",
        command: "search_threads",
        fields: &[("query", Field::Query)],
        read_only: true,
        irreversible: false,
        description: "Find email threads using Gmail search syntax; returns matching thread IDs and snippets.",
    },
    Action {
        name: "get_thread",
        service: "gmail",
        command: "get_thread",
        fields: &[("threadId", Field::Id)],
        read_only: true,
        irreversible: false,
        description: "Read the messages in an exact Gmail thread ID returned by search or supplied by the user; does not download attachments.",
    },
    Action {
        name: "create_draft",
        service: "gmail",
        command: "create_draft",
        fields: &[
            ("to", Field::Recipients),
            ("subject", Field::Line),
            ("body", Field::Text),
        ],
        read_only: false,
        irreversible: false,
        description: "Create a plain-text Gmail draft addressed to the explicitly named recipients without sending it. No attachments.",
    },
    Action {
        name: "send_message",
        service: "gmail",
        command: "send_message",
        fields: &[
            ("to", Field::Recipients),
            ("subject", Field::Line),
            ("body", Field::Text),
        ],
        read_only: false,
        irreversible: true,
        description: "Send this plain-text Gmail message immediately to the explicitly named recipients. Delivery cannot be undone. No attachments or sending previously saved drafts.",
    },
    Action {
        name: "reply",
        service: "gmail",
        command: "reply",
        fields: &[
            ("messageId", Field::Id),
            ("to", Field::Recipients),
            ("body", Field::Text),
        ],
        read_only: false,
        irreversible: true,
        description: "Immediately reply to an exact Gmail message ID, to the explicitly named recipients only. Does not reply all or include local attachments.",
    },
    Action {
        name: "create_file",
        service: "drive",
        command: "create_file",
        fields: &[("title", Field::Line), ("textContent", Field::Text)],
        read_only: false,
        irreversible: false,
        description: "Create a new plain-text file in My Drive. Does not modify, share, or overwrite existing files.",
    },
    Action {
        name: "upload_file",
        service: "drive",
        command: "create_file",
        fields: &[("title", Field::Line), ("filePath", Field::UploadPath)],
        read_only: false,
        irreversible: false,
        description: "Upload exactly one regular, repository-relative local file (up to 4 MiB) as a new file in My Drive. Does not modify or share any existing file.",
    },
];

fn action(name: &str) -> Result<&'static Action, McpError> {
    ACTIONS
        .iter()
        .find(|action| action.name == name)
        .ok_or(McpError::StaleTool)
}

pub(super) fn allowed_tool(receipt: &McpGuidedCliReceipt, name: &str) -> bool {
    action(name).is_ok_and(|a| {
        a.read_only
            || match a.service {
                "drive" => receipt.can_drive_write == Some(true),
                "gmail" => receipt.can_gmail_write == Some(true),
                _ => false,
            }
    })
}

fn line(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}

fn address(value: &str) -> bool {
    line(value, 254)
        && value.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && local.len() <= 64
                && local.split('.').all(|part| !part.is_empty())
                && local
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".!#$%&'*+-/=?^_`{|}~".contains(&b))
                && domain.contains('.')
                && domain.split('.').all(|part| {
                    !part.is_empty()
                        && part.len() <= 63
                        && !part.starts_with('-')
                        && !part.ends_with('-')
                        && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
        })
}

fn is_upload_path(value: &str) -> bool {
    // The product contract is a literal path relative to the attached
    // repository. Slash spelling is portable; no device/stream/root paths.
    line(value, 1024)
        && !value.contains(['\\', ':'])
        && value
            .split('/')
            .all(|part| !matches!(part, "" | "." | "..") && !part.ends_with(['.', ' ']))
        && Path::new(value)
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
}

fn argv(name: &str, args: &Map<String, Value>) -> Result<Vec<String>, McpError> {
    let action = action(name)?;
    if args.len() != action.fields.len() {
        return Err(McpError::InvalidArguments);
    }
    let mut out = vec![action.service.into(), action.command.into()];
    for (key, field) in action.fields {
        let value = args.get(*key).ok_or(McpError::InvalidArguments)?;
        if matches!(field, Field::Recipients) {
            let list = value
                .as_array()
                .filter(|a| (1..=8).contains(&a.len()))
                .ok_or(McpError::InvalidArguments)?;
            let mut seen = std::collections::BTreeSet::new();
            for recipient in list {
                let recipient = recipient
                    .as_str()
                    .filter(|r| address(r))
                    .ok_or(McpError::InvalidArguments)?;
                if !seen.insert(recipient.to_ascii_lowercase()) {
                    return Err(McpError::InvalidArguments);
                }
                out.push(format!("--{key}={recipient}"));
            }
            continue;
        }
        let value = value
            .as_str()
            .filter(|value| match field {
                Field::Query => line(value, 1024),
                Field::Line => line(value, 240),
                Field::Id => {
                    line(value, 128)
                        && value
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                }
                Field::Text => {
                    !value.trim().is_empty()
                        && value.len() <= 8 * 1024
                        && !value
                            .chars()
                            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
                }
                Field::UploadPath => is_upload_path(value),
                Field::Recipients => false,
            })
            .ok_or(McpError::InvalidArguments)?;
        out.push(format!("--{key}={value}"));
    }
    match name {
        "reply" => out.push("--replyAll=false".into()),
        "create_file" => out.extend([
            "--contentMimeType=text/plain".into(),
            "--disableConversionToGoogleType".into(),
        ]),
        "upload_file" => out.push("--disableConversionToGoogleType".into()),
        _ => {}
    }
    Ok(out)
}

fn tool_definition(action: &Action) -> Value {
    let properties: Map<_, _> = action
        .fields
        .iter()
        .map(|(name, field)| ((*name).into(), field.schema()))
        .collect();
    let required: Vec<_> = action.fields.iter().map(|(name, _)| *name).collect();
    json!({
        "name":action.name, "description":action.description,
        "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false},
        "annotations":{
            "readOnlyHint":action.read_only,
            "destructiveHint":action.irreversible,
            "idempotentHint":action.read_only,
            "openWorldHint":true,
        }
    })
}

#[cfg(any(windows, target_os = "macos"))]
pub(super) use native::Connection;

#[cfg(any(windows, target_os = "macos"))]
mod native {
    use super::*;
    use crate::mcp::{
        connection::Negotiated,
        transport::{DispatchAdmission, MAX_OUTPUT_BYTES},
    };
    use crate::{
        TurnCancellation,
        permissions::EffectivePermissions,
        restricted_execution::{Environment, NetworkMode},
    };
    use backend::{
        execution::{Execution, StartError, StopReason},
        protocol::ExecutionFact,
    };
    #[cfg(windows)]
    use restricted_execution_mxc as backend;
    #[cfg(target_os = "macos")]
    use restricted_execution_seatbelt as backend;
    use rmcp::model::{CallToolResult, ContentBlock, ListToolsResult, NumberOrString, RequestId};
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicI64, Ordering},
        },
        time::{Duration, Instant},
    };
    use tokio::sync::watch;

    pub(in crate::mcp) struct Connection {
        receipt: McpGuidedCliReceipt,
        permissions: EffectivePermissions,
        stop: TurnCancellation,
        sent: Arc<AtomicBool>,
        reclaimed: Arc<AtomicBool>,
        active: watch::Sender<bool>,
        ordinal: AtomicI64,
    }

    impl Connection {
        pub(in crate::mcp) fn new(
            receipt: &McpGuidedCliReceipt,
            permissions: &EffectivePermissions,
        ) -> Result<Self, McpError> {
            if permissions.is_unrestricted()
                || !permissions.can_read(&receipt.executable)
                || permissions.can_write_declared(&receipt.executable)
                || receipt.executable.starts_with(permissions.workspace())
            {
                return Err(McpError::LaunchDenied);
            }
            Ok(Self {
                receipt: receipt.clone(),
                permissions: permissions.clone(),
                stop: TurnCancellation::new(),
                sent: Arc::new(AtomicBool::new(false)),
                reclaimed: Arc::new(AtomicBool::new(true)),
                active: watch::channel(false).0,
                ordinal: AtomicI64::new(1),
            })
        }

        pub(in crate::mcp) async fn initialize(&self) -> Result<Negotiated, McpError> {
            let receipt = self.receipt.clone();
            tokio::task::spawn_blocking(move || {
                receipt.verify()?;
                receipt.verify_auth()
            })
            .await
            .map_err(|_| McpError::Unavailable)??;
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
                .filter(|action| allowed_tool(&self.receipt, action.name))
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
            self.reclaimed.load(Ordering::SeqCst)
        }

        pub(in crate::mcp) async fn call(
            &self,
            name: String,
            args: Map<String, Value>,
            admission: DispatchAdmission,
        ) -> Result<CallToolResult, McpError> {
            if !allowed_tool(&self.receipt, &name) {
                return Err(McpError::StaleTool);
            }
            let expect_provider_confirmation = !action(&name)?.read_only;
            let args = argv(&name, &args)?;
            let admit = admission.ok_or(McpError::LaunchDenied)?;
            if !self.is_open() {
                return Err(McpError::Stopped);
            }
            let stop = self.stop.clone();
            let sent = self.sent.clone();
            let reclaimed = self.reclaimed.clone();
            let receipt = self.receipt.clone();
            let permissions = self.permissions.clone();
            let active = ActiveWorker(self.active.clone());
            self.active.send_replace(true);
            let output = tokio::task::spawn_blocking(move || {
                let _worker = active;
                receipt.verify()?;
                let mut args = args;
                let upload = if name == "upload_file" {
                    // Bind authorization before the host reads even one file.
                    admit()?;
                    receipt.verify_auth()?;
                    let arg = args
                        .iter_mut()
                        .find(|a| a.starts_with("--filePath="))
                        .ok_or(McpError::InvalidArguments)?;
                    let source = arg
                        .strip_prefix("--filePath=")
                        .ok_or(McpError::InvalidArguments)?;
                    let snapshot = snapshot_upload(source, &permissions)?;
                    *arg = format!(
                        "--filePath={}",
                        snapshot.file.to_str().ok_or(McpError::InvalidArguments)?
                    );
                    Some(snapshot)
                } else {
                    None
                };
                let mut request = request(&receipt, args, &permissions, NetworkMode::Allow)?;
                if let Some(upload) = &upload {
                    request.filesystem.readonly.push(
                        upload
                            .file
                            .to_str()
                            .ok_or(McpError::InvalidArguments)?
                            .into(),
                    );
                    request.filesystem.readonly.sort();
                    request.filesystem.readonly.dedup();
                }
                // Recheck after snapshot I/O, immediately prior to starting.
                admit()?;
                receipt.verify_auth()?;
                let result = execute(
                    request,
                    &stop,
                    &sent,
                    &reclaimed,
                    expect_provider_confirmation,
                );
                drop(upload);
                result
            })
            .await
            .map_err(|_| McpError::CleanupUnconfirmed)??;
            if !output.success {
                return Err(McpError::Unavailable);
            }
            let value: Value =
                serde_json::from_slice(&output.stdout).map_err(|_| McpError::Protocol)?;
            // Preserve only successful bounded JSON data, never vendor stderr,
            // process diagnostics, launch details, or arbitrary CLI text.
            if !value.is_object() && !value.is_array() {
                return Err(McpError::Protocol);
            }
            if value.get("isError").and_then(Value::as_bool) == Some(true)
                || value.pointer("/result/isError").and_then(Value::as_bool) == Some(true)
                || value.get("error").is_some_and(|error| !error.is_null())
            {
                return Err(McpError::RemoteError);
            }
            Ok(CallToolResult::success(vec![ContentBlock::text(
                value.to_string(),
            )]))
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

    const MAX_UPLOAD: u64 = 4 * 1024 * 1024;

    struct UploadSnapshot {
        _dir: tempfile::TempDir,
        file: PathBuf,
    }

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
        let tmp = canonical(&std::env::temp_dir()).map_err(|_| McpError::Unavailable)?;
        let dir = tempfile::Builder::new()
            .prefix("clew-gws-upload-")
            .tempdir_in(&tmp)
            .map_err(|_| McpError::Unavailable)?;
        let file = dir
            .path()
            .join(logical.file_name().ok_or(McpError::InvalidArguments)?);
        if !permissions.can_read(&file) {
            return Err(McpError::AccessDenied);
        }
        let mut output = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&file)
            .map_err(|_| McpError::Unavailable)?;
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
        Ok(UploadSnapshot { _dir: dir, file })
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
            || info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)
                != 0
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

    fn request(
        receipt: &McpGuidedCliReceipt,
        args: Vec<String>,
        permissions: &EffectivePermissions,
        network: NetworkMode,
    ) -> Result<crate::restricted_execution::ExecutionRequest, McpError> {
        let config = crate::mcp::McpStdioConfig {
            managed: None,
            command: receipt
                .executable
                .to_str()
                .ok_or(McpError::LaunchDenied)?
                .into(),
            args,
            cwd: None,
            env_vars: vec![],
            env_literals: Default::default(),
        };
        let mut request = super::super::stdio::prepare_start(&config, permissions, network, false)?;
        if request
            .argv
            .first()
            .is_none_or(|argv0| Path::new(argv0) != receipt.executable)
        {
            return Err(McpError::LaunchDenied);
        }
        // This bridge never needs project writes. Temporary scratch, when already
        // permitted by the project, is managed by the execution backend.
        request
            .filesystem
            .readonly
            .append(&mut request.filesystem.readwrite);
        let Environment::Explicit(environment) = &mut request.environment else {
            return Err(McpError::LaunchDenied);
        };
        let home_key = if cfg!(windows) { "APPDATA" } else { "HOME" };
        let home = std::env::var(home_key).map_err(|_| McpError::EnvironmentUnavailable)?;
        if home.len() > 4096
            || home.chars().any(char::is_control)
            || !Path::new(&home).is_absolute()
        {
            return Err(McpError::EnvironmentUnavailable);
        }
        environment.push(format!("{home_key}={home}"));
        environment.push("GWSCLI_TELEMETRY_ENABLED=0".into());
        Ok(request)
    }

    pub(super) async fn probe(
        receipt: &McpGuidedCliReceipt,
        permissions: &EffectivePermissions,
        args: &[&str],
        cancellation: &TurnCancellation,
    ) -> Result<McpGuidedCliProbe, McpError> {
        if !matches!(args, ["version"] | ["auth", "status"])
            || permissions.is_unrestricted()
            || !permissions.can_read(&receipt.executable)
            || permissions.can_write_declared(&receipt.executable)
            || receipt.executable.starts_with(permissions.workspace())
        {
            return Err(McpError::LaunchDenied);
        }
        let receipt = receipt.clone();
        let permissions = permissions.clone();
        let args = args.iter().map(|s| s.to_string()).collect();
        let cancellation = cancellation.clone();
        tokio::task::spawn_blocking(move || {
            receipt.verify()?;
            // The local readiness probe verifies installed files and auth
            // state, not provider connectivity.
            let request = request(&receipt, args, &permissions, NetworkMode::Deny)?;
            execute(
                request,
                &cancellation,
                &AtomicBool::new(false),
                &AtomicBool::new(true),
                false,
            )
        })
        .await
        .map_err(|_| McpError::CleanupUnconfirmed)?
    }

    fn helper() -> Result<PathBuf, McpError> {
        #[cfg(target_os = "macos")]
        return Ok(PathBuf::from("/usr/bin/sandbox-exec"));
        #[cfg(windows)]
        return std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join("mxc/0.1.0/mxc-helper.exe")))
            .ok_or(McpError::UnsupportedPlatform);
    }

    // Official CLI form elicitation is written to stderr. Never pass its raw
    // text or supply stdin. Recognize only the documented, bounded prompt shape.
    fn provider_confirmation_observed(stderr: &[u8]) -> bool {
        std::str::from_utf8(stderr).is_ok_and(|text| {
            let mut lines = text.lines().map(str::trim);
            while let Some(line) = lines.next() {
                if line == "approval_choice"
                    && lines.next().is_some_and(|options| {
                        options.starts_with("(Options:")
                            && options.contains("Allow once")
                            && options.contains("Don't allow")
                            && options.ends_with("):")
                    })
                {
                    return true;
                }
            }
            false
        })
    }

    fn execute(
        request: crate::restricted_execution::ExecutionRequest,
        stop: &TurnCancellation,
        sent: &AtomicBool,
        reclaimed: &AtomicBool,
        expect_provider_confirmation: bool,
    ) -> Result<McpGuidedCliProbe, McpError> {
        if stop.is_cancelled() {
            return Err(McpError::Cancelled);
        }
        let helper = helper()?;
        let mut process = match Execution::start(&helper, &request, MAX_OUTPUT_BYTES) {
            Ok(process) => process,
            Err(StartError::InvalidRequest) => return Err(McpError::LaunchDenied),
            Err(StartError::HelperUnavailable) => return Err(McpError::UnsupportedPlatform),
            Err(StartError::NotStarted) => return Err(McpError::Unavailable),
            Err(StartError::Unconfirmed) => {
                sent.store(true, Ordering::SeqCst);
                reclaimed.store(false, Ordering::SeqCst);
                return Err(McpError::CleanupUnconfirmed);
            }
        };
        sent.store(true, Ordering::SeqCst);
        reclaimed.store(false, Ordering::SeqCst);
        let started = Instant::now();
        let mut stopping = None;
        loop {
            if stopping.is_none() {
                if stop.is_cancelled() {
                    let _ = process.cancel();
                    stopping = Some((Instant::now(), McpError::Cancelled));
                } else if started.elapsed() >= Duration::from_secs(5) {
                    let _ = process.timeout();
                    stopping = Some((Instant::now(), McpError::Timeout));
                }
            }
            let snapshot = process
                .observe(Duration::from_millis(25))
                .map_err(|_| McpError::CleanupUnconfirmed)?;
            if snapshot.resources_reclaimed {
                reclaimed.store(true, Ordering::SeqCst);
                let provider_prompt = expect_provider_confirmation
                    && !snapshot.stderr.truncated
                    && !snapshot.stderr.read_failed
                    && provider_confirmation_observed(&snapshot.stderr.bytes);
                if let Some((_, reason)) = stopping {
                    return Err(if reason == McpError::Timeout && provider_prompt {
                        McpError::ProviderConfirmationRequired
                    } else {
                        reason
                    });
                }
                let ExecutionFact::RootExited(code) = snapshot.fact else {
                    return Err(McpError::Unavailable);
                };
                if code != 0 && provider_prompt {
                    return Err(McpError::ProviderConfirmationRequired);
                }
                if snapshot.stop_reason != Some(StopReason::Completed) {
                    return Err(McpError::Unavailable);
                }
                if snapshot.stdout.read_failed {
                    return Err(McpError::Unavailable);
                }
                if snapshot.stdout.truncated {
                    return Err(McpError::OutputTooLarge);
                }
                return Ok(McpGuidedCliProbe {
                    stdout: snapshot.stdout.bytes,
                    success: code == 0,
                });
            }
            if stopping.is_some_and(|(at, _)| at.elapsed() >= Duration::from_secs(2)) {
                return Err(McpError::CleanupUnconfirmed);
            }
        }
    }
}

/// Bounded local readiness probe. Neither caller parameters nor a configured
/// token can widen the two exact, noninteractive, network-denied operations.
pub async fn guided_cli_probe(
    receipt: &McpGuidedCliReceipt,
    permissions: &crate::permissions::EffectivePermissions,
    args: &[&str],
    cancellation: &crate::TurnCancellation,
) -> Result<McpGuidedCliProbe, McpError> {
    #[cfg(any(windows, target_os = "macos"))]
    return native::probe(receipt, permissions, args, cancellation).await;
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (receipt, permissions, args, cancellation);
        Err(McpError::UnsupportedPlatform)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn auth_metadata_rejects_missing_and_linked_paths() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let client = root.join("client_credentials.json");
        let token = root.join("token.json");
        let moved = root.join("previous-fixture");
        std::fs::write(client, b"synthetic only").unwrap();
        assert_eq!(auth_fingerprint(&root), Err(McpError::AuthRequired));
        std::fs::write(&token, b"synthetic only").unwrap();
        let first = auth_fingerprint(&root).unwrap();
        std::fs::rename(&token, &moved).unwrap();
        assert_eq!(auth_fingerprint(&root), Err(McpError::AuthRequired));
        std::os::unix::fs::symlink(&moved, &token).unwrap();
        assert_eq!(auth_fingerprint(&root), Err(McpError::AuthRequired));
        std::fs::remove_file(&token).unwrap();
        std::fs::hard_link(&moved, &token).unwrap();
        assert_eq!(auth_fingerprint(&root), Err(McpError::AuthRequired));
        std::fs::remove_file(&token).unwrap();
        std::fs::write(&token, b"synthetic only").unwrap();
        assert_ne!(auth_fingerprint(&root).unwrap(), first);
    }

    #[test]
    fn guided_arguments_admit_four_operations_and_never_add_flags() {
        for (name, key, value, service) in [
            (
                "search_files",
                "query",
                "--oauth_token=synthetic x y",
                "drive",
            ),
            ("read_file_content", "fileId", "z_123-ab", "drive"),
            (
                "search_threads",
                "query",
                "from:fixture@example.invalid",
                "gmail",
            ),
            ("get_thread", "threadId", "18ab", "gmail"),
        ] {
            let raw = json!({(key):value});
            assert_eq!(
                argv(name, raw.as_object().unwrap()).unwrap(),
                [service.into(), name.into(), format!("--{key}={value}")]
            );
        }
        for (name, args) in [
            ("download_file_content", json!({"fileId":"id"})),
            ("send_email", json!({"threadId":"id"})),
            ("get_thread", json!({"threadId":"https://fixture.invalid/"})),
            ("get_thread", json!({"threadId":"abc","format":"full"})),
            ("search_files", json!({"query":"\n--oauth_token=synthetic"})),
            ("search_threads", json!({"query":"x".repeat(1025)})),
        ] {
            assert!(argv(name, args.as_object().unwrap()).is_err());
        }
    }

    #[test]
    fn guided_writes_bind_fixed_arguments_and_do_not_inherit_other_actions() {
        let draft = json!({"to":["a@example.test","b@example.test"],"subject":"line","body":"line 1\nline 2"});
        assert_eq!(
            argv("create_draft", draft.as_object().unwrap()).unwrap(),
            [
                "gmail",
                "create_draft",
                "--to=a@example.test",
                "--to=b@example.test",
                "--subject=line",
                "--body=line 1\nline 2"
            ]
        );
        let reply = json!({"messageId":"a1f", "to":["a@example.test"],"body":"reply"});
        assert_eq!(
            argv("reply", reply.as_object().unwrap()).unwrap(),
            [
                "gmail",
                "reply",
                "--messageId=a1f",
                "--to=a@example.test",
                "--body=reply",
                "--replyAll=false"
            ]
        );
        for (name, args) in [
            (
                "send_message",
                json!({"draftId":"hidden-recipients","to":["a@example.test"],"body":"x"}),
            ),
            (
                "send_message",
                json!({"to":["a@example.test,another@example.test"],"subject":"x","body":"y"}),
            ),
            (
                "send_message",
                json!({"to":["a@example.test","A@example.test"],"subject":"x","body":"y"}),
            ),
            (
                "send_message",
                json!({"to":["a@example.test"],"subject":"x\ny","body":"z"}),
            ),
            (
                "reply",
                json!({"messageId":"abc","body":"implicit recipients"}),
            ),
            (
                "upload_file",
                json!({"title":"x","filePath":"../secret.txt"}),
            ),
            (
                "upload_file",
                json!({"title":"x","filePath":"C:/private.txt"}),
            ),
            (
                "upload_file",
                json!({"title":"x","filePath":"/private.txt"}),
            ),
            (
                "upload_file",
                json!({"title":"x","filePath":"src/data.txt:alternate"}),
            ),
            (
                "create_file",
                json!({"title":"x","textContent":"too long".repeat(2048)}),
            ),
            (
                "forward",
                json!({"messageId":"abc","to":["a@example.test"]}),
            ),
        ] {
            assert_eq!(
                argv(name, args.as_object().unwrap()).is_err(),
                true,
                "{name}: {args}"
            );
        }
    }
}
