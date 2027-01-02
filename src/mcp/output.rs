//! Bounded temporary storage for the text already admitted by MCP projection.
//! A published path is a Session-local reference, never a filesystem grant.
use super::{McpToolSnapshot, resource};
use crate::{ToolResult, TurnCancellation};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::VecDeque,
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    sync::Mutex,
};

const MAX_RETAINED: usize = 32;
const MAX_RETAINED_BYTES: usize = 8 * 1024 * 1024;
pub(crate) const MAX_READ_BYTES: usize = 32 * 1024;
const MIN_READ_BYTES: usize = 4;

#[derive(Default)]
pub(super) struct Store {
    files: VecDeque<Entry>,
    bytes: usize,
}

struct Entry {
    path: String,
    file: File,
    size: usize,
    source: McpToolSnapshot,
}

impl Store {
    pub(super) fn clear(&mut self) {
        // tempfile() closes OS-owned temporary handles on drop, including on
        // Windows. No workspace directory, model path or durable content.
        self.files.clear();
        self.bytes = 0;
    }

    pub(super) fn capture(
        store: &Mutex<Self>,
        text: &str,
        source: McpToolSnapshot,
        cancelled: &TurnCancellation,
        stopped: &TurnCancellation,
    ) -> Option<String> {
        if text.len() > MAX_RETAINED_BYTES || cancelled.is_cancelled() || stopped.is_cancelled() {
            return None;
        }
        let id = resource::nonce("").ok()?;
        let path = format!("mcp-output/{id}.json");
        let mut file = tempfile::tempfile().ok()?;
        file.write_all(text.as_bytes()).ok()?;
        let mut retained = store.lock().ok()?;
        if cancelled.is_cancelled()
            || stopped.is_cancelled()
            || retained.files.iter().any(|entry| entry.path == path)
        {
            return None;
        }
        while retained.files.len() >= MAX_RETAINED
            || retained.bytes > MAX_RETAINED_BYTES - text.len()
        {
            retained.bytes -= retained.files.pop_front()?.size;
        }
        retained.bytes += text.len();
        retained.files.push_back(Entry {
            path: path.clone(),
            file,
            size: text.len(),
            source,
        });
        Some(path)
    }

    pub(super) fn source(&self, path: &str) -> Option<McpToolSnapshot> {
        self.files
            .iter()
            .find(|entry| entry.path == path)
            .map(|entry| entry.source.clone())
    }

    pub(super) fn read(&mut self, args: &ReadArguments) -> ToolResult {
        let Some(entry) = self.files.iter_mut().find(|entry| entry.path == args.path) else {
            return unavailable();
        };
        if args.offset_bytes > entry.size {
            return failed("McpOutputOffsetOutOfRange");
        }
        let read = read_span(
            &mut entry.file,
            entry.size,
            args.offset_bytes,
            args.limit_bytes,
        );
        let Ok((start, end, content)) = read else {
            return unavailable();
        };
        ToolResult::success(
            json!({
                "path": args.path,
                "offsetBytes": start,
                "readThroughBytes": end,
                "originalBytes": entry.size,
                "nextOffsetBytes": (end < entry.size).then_some(end),
                "content": content,
            })
            .to_string(),
        )
    }
}

fn read_span(
    file: &mut File,
    size: usize,
    offset: usize,
    limit: usize,
) -> io::Result<(usize, usize, String)> {
    file.seek(SeekFrom::Start(offset as u64))?;
    let mut bytes = vec![0; (limit + 3).min(size - offset)];
    file.read_exact(&mut bytes)?;
    // If the caller gives an arbitrary byte instead of a continuation offset,
    // advance past UTF-8 continuation bytes and report the actual start.
    let skip = bytes
        .iter()
        .take_while(|byte| **byte & 0b1100_0000 == 0b1000_0000)
        .count();
    let selected = &bytes[skip..bytes.len().min(skip + limit)];
    let visible = match std::str::from_utf8(selected) {
        Ok(text) => text,
        Err(error) if error.error_len().is_none() => {
            std::str::from_utf8(&selected[..error.valid_up_to()]).map_err(io::Error::other)?
        }
        Err(error) => return Err(io::Error::other(error)),
    };
    let start = offset + skip;
    Ok((start, start + visible.len(), visible.to_owned()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReadArguments {
    pub(super) path: String,
    #[serde(default)]
    offset_bytes: usize,
    #[serde(default = "default_read_bytes")]
    limit_bytes: usize,
}

fn default_read_bytes() -> usize {
    MAX_READ_BYTES
}

pub(super) fn parse(raw: &str) -> Result<ReadArguments, ToolResult> {
    let args: ReadArguments =
        serde_json::from_str(raw).map_err(|_| failed("InvalidMcpOutputReadArguments"))?;
    let valid_path = args
        .path
        .strip_prefix("mcp-output/")
        .and_then(|value| value.strip_suffix(".json"))
        .is_some_and(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()));
    if !valid_path || !(MIN_READ_BYTES..=MAX_READ_BYTES).contains(&args.limit_bytes) {
        return Err(failed("InvalidMcpOutputReadArguments"));
    }
    Ok(args)
}

pub(super) fn unavailable() -> ToolResult {
    ToolResult::failure(
        json!({
            "error":"McpOutputUnavailable",
            "hint":"This output is no longer retained or readable in this session. Use the preview; for read-only queries, request a smaller page if needed. Do not repeat side effects to recover a result."
        })
        .to_string(),
    )
}

fn failed(code: &str) -> ToolResult {
    ToolResult::failure(json!({"error":code}).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_is_bounded_session_local_and_cleared_on_stop() {
        use crate::ToolSpec;
        use std::sync::Arc;
        let schema = json!({"type":"object"});
        let source = McpToolSnapshot(Arc::new(super::super::ToolDefinition {
            google: false,
            server_id: "fixture".into(),
            tool_name: "lookup".into(),
            original_description: None,
            uses_network: true,
            spec: ToolSpec::new("mcp__fixture__lookup", "Fixture only", schema.clone()),
            descriptor_revision: [0; 32],
            approval_tag: "fixture".into(),
            requires_approval: true,
            arguments_schema: super::super::schema::compile(&schema).unwrap(),
        }));
        let owner = Mutex::new(Store::default());
        let sibling = Mutex::new(Store::default());
        let cancellation = TurnCancellation::new();
        let stopped = TurnCancellation::new();
        let path =
            |data: &str| Store::capture(&owner, data, source.clone(), &cancellation, &stopped);
        let first = path("first").unwrap();
        for _ in 0..MAX_RETAINED {
            path("small").unwrap();
        }
        assert!(owner.lock().unwrap().source(&first).is_none());
        assert_eq!(owner.lock().unwrap().files.len(), MAX_RETAINED);

        let page = "x".repeat(512 * 1024);
        let mut recent = String::new();
        for _ in 0..17 {
            recent = path(&page).unwrap();
        }
        let args = ReadArguments {
            path: recent,
            offset_bytes: 12,
            limit_bytes: 4,
        };
        assert_eq!(owner.lock().unwrap().bytes, MAX_RETAINED_BYTES);
        assert!(sibling.lock().unwrap().read(&args).is_error());
        assert!(!owner.lock().unwrap().read(&args).is_error());
        stopped.cancel();
        assert!(path("late").is_none());
        owner.lock().unwrap().clear();
        assert!(owner.lock().unwrap().read(&args).is_error());
        assert_eq!(owner.lock().unwrap().bytes, 0);
    }

    #[test]
    fn offsets_obey_utf8_and_allow_paging_to_eof() {
        let text = "a中🫧\nABC";
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(text.as_bytes()).unwrap();
        assert_eq!(
            read_span(&mut file, text.len(), 0, 5).unwrap(),
            (0, 4, "a中".into())
        );
        assert_eq!(
            read_span(&mut file, text.len(), 2, 4).unwrap(),
            (4, 8, "🫧".into())
        );
        assert_eq!(
            read_span(&mut file, text.len(), 8, 4).unwrap(),
            (8, text.len(), "\nABC".into())
        );
        assert_eq!(
            read_span(&mut file, text.len(), text.len(), 4).unwrap(),
            (text.len(), text.len(), String::new())
        );
        assert!(parse(r#"{"path":"/tmp/secret"}"#).is_err());
        assert!(parse(r#"{"path":"mcp-output/.."}"#).is_err());
    }
}
