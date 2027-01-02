//! Native Google Workspace transport. Only the vault resolves a saved binding.
use super::McpError;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::Path;
pub const OWNER: &str = "google-workspace";
pub const SERVER: &str = "clew_google_workspace";
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleBinding {
    pub id: String,
    pub drive: bool,
    pub gmail: bool,
    pub can_drive_write: bool,
    pub can_gmail_write: bool,
}
impl GoogleBinding {
    pub fn allows(&self, name: &str) -> bool {
        action(name).is_ok_and(|a| match a.service {
            "drive" => {
                if a.read_only {
                    self.drive
                } else {
                    self.can_drive_write
                }
            }
            "gmail" => {
                if a.read_only {
                    self.gmail
                } else {
                    self.can_gmail_write
                }
            }
            _ => false,
        })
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
    Number,
}

impl Field {
    fn schema(self) -> Value {
        match self {
            Self::Number => json!({"type":"integer","minimum":0}),
            Self::Recipients => {
                json!({"type":"array","items":{"type":"string"},"minItems":1})
            }
            _ => json!({"type":"string"}),
        }
    }
}

#[derive(Clone, Copy)]
struct Action {
    name: &'static str,
    service: &'static str,
    fields: &'static [(&'static str, Field)],
    read_only: bool,
    irreversible: bool,
    description: &'static str,
}

const ACTIONS: [Action; 10] = [
    Action {
        name: "search_files",
        service: "drive",
        fields: &[("query", Field::Query), ("pageToken", Field::Line)],
        read_only: true,
        irreversible: false,
        description: "Search Google Drive using a Drive query; returns matching file IDs and metadata. Continue with nextPageToken as pageToken.",
    },
    Action {
        name: "read_file_content",
        service: "drive",
        fields: &[("fileId", Field::Id)],
        read_only: true,
        irreversible: false,
        description: "Read content for an exact Google Drive file ID returned by search or supplied by the user. Does not download a file.",
    },
    Action {
        name: "search_threads",
        service: "gmail",
        fields: &[("query", Field::Query), ("pageToken", Field::Line)],
        read_only: true,
        irreversible: false,
        description: "Find email threads using Gmail search syntax; returns matching thread IDs and snippets. Continue with nextPageToken as pageToken.",
    },
    Action {
        name: "get_thread",
        service: "gmail",
        fields: &[("threadId", Field::Id)],
        read_only: true,
        irreversible: false,
        description: "Read the messages in an exact Gmail thread ID returned by search or supplied by the user; does not download attachments.",
    },
    Action {
        name: "extract_attachment",
        service: "gmail",
        fields: &[
            ("messageId", Field::Id),
            ("attachmentId", Field::Id),
            ("section", Field::Number),
            ("offset", Field::Number),
            ("limit", Field::Number),
        ],
        read_only: true,
        irreversible: false,
        description: "Read one Gmail attachment from get_thread. Omit section for an outline; use a zero-based section and character offset, limit 1-50000 for text.",
    },
    Action {
        name: "create_draft",
        service: "gmail",
        fields: &[
            ("threadId", Field::Id),
            ("inReplyTo", Field::Line),
            ("references", Field::Line),
            ("to", Field::Recipients),
            ("subject", Field::Line),
            ("body", Field::Text),
        ],
        read_only: false,
        irreversible: false,
        description: "Create a plain-text Gmail draft addressed to the explicitly named recipients without sending it. For a reply supply threadId. Without read access also supply the original subject and inReplyTo. No attachments.",
    },
    Action {
        name: "send_message",
        service: "gmail",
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
        fields: &[
            ("messageId", Field::Id),
            ("threadId", Field::Id),
            ("subject", Field::Line),
            ("inReplyTo", Field::Line),
            ("references", Field::Line),
            ("to", Field::Recipients),
            ("body", Field::Text),
        ],
        read_only: false,
        irreversible: true,
        description: "Immediately reply to an exact Gmail message ID, to the explicitly named recipients only. Does not reply all or include local attachments. Without read access also supply the original threadId, subject and inReplyTo.",
    },
    Action {
        name: "create_file",
        service: "drive",
        fields: &[("title", Field::Line), ("textContent", Field::Text)],
        read_only: false,
        irreversible: false,
        description: "Create a new plain-text file in My Drive. Does not modify, share, or overwrite existing files.",
    },
    Action {
        name: "upload_file",
        service: "drive",
        fields: &[("title", Field::Line), ("filePath", Field::UploadPath)],
        read_only: false,
        irreversible: false,
        description: "Upload exactly one regular, repository-relative local file (up to 100 MiB) as a new file in My Drive. Does not modify or share any existing file.",
    },
];

fn action(name: &str) -> Result<&'static Action, McpError> {
    ACTIONS
        .iter()
        .find(|action| action.name == name)
        .ok_or(McpError::StaleTool)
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

fn optional(name: &str, key: &str) -> bool {
    matches!(
        (name, key),
        ("search_files" | "search_threads", "pageToken")
            | (
                "create_draft" | "reply",
                "threadId" | "subject" | "inReplyTo" | "references"
            )
            | ("extract_attachment", "section" | "offset" | "limit")
    )
}
fn validate(name: &str, args: &Map<String, Value>) -> Result<(), McpError> {
    let action = action(name)?;
    for (key, field) in action.fields {
        if optional(name, key) && !args.contains_key(*key) {
            continue;
        }
        if matches!(field, Field::Number) {
            if !args.get(*key).and_then(Value::as_u64).is_some_and(|n| {
                n <= u32::MAX as u64 && (*key != "limit" || (1..=50000).contains(&n))
            }) {
                return Err(McpError::InvalidArguments);
            }
            continue;
        }
        let value = args.get(*key).ok_or(McpError::InvalidArguments)?;
        if matches!(field, Field::Recipients) {
            let list = value
                .as_array()
                .filter(|a| !a.is_empty())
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
            }
            continue;
        }
        let _ = value
            .as_str()
            .filter(|value| match field {
                Field::Query => line(value, 1024),
                Field::Line => line(
                    value,
                    if matches!(*key, "pageToken" | "references" | "inReplyTo") {
                        8192
                    } else if *key == "subject" {
                        8192
                    } else {
                        240
                    },
                ),
                Field::Id => {
                    line(value, if *key == "attachmentId" { 8192 } else { 256 })
                        && value
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                }
                Field::Text => {
                    !value.trim().is_empty()
                        && value.len() <= 8 * 1024 * 1024
                        && !value
                            .chars()
                            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
                }
                Field::UploadPath => is_upload_path(value),
                Field::Number | Field::Recipients => false,
            })
            .ok_or(McpError::InvalidArguments)?;
    }
    if name == "create_draft" && !args.contains_key("threadId") && !args.contains_key("subject") {
        return Err(McpError::InvalidArguments);
    }
    for key in ["inReplyTo", "references"] {
        if let Some(value) = args.get(key).and_then(Value::as_str)
            && (!args.contains_key("threadId")
                || !value.split(' ').all(valid_message_id)
                || key == "inReplyTo" && value.contains(' '))
        {
            return Err(McpError::InvalidArguments);
        }
    }
    Ok(())
}
fn valid_message_id(value: &str) -> bool {
    value
        .strip_prefix('<')
        .and_then(|v| v.strip_suffix('>'))
        .and_then(|v| v.split_once('@'))
        .is_some_and(|(user, host)| {
            !user.is_empty()
                && !host.is_empty()
                && !user.contains(['<', '>'])
                && !host.contains(['<', '>', '@'])
        })
}
fn tool_definition(action: &Action) -> Value {
    let properties: Map<_, _> = action
        .fields
        .iter()
        .map(|(name, field)| ((*name).into(), field.schema()))
        .collect();
    let required: Vec<_> = action
        .fields
        .iter()
        .filter(|(key, _)| !optional(action.name, key))
        .map(|(name, _)| *name)
        .collect();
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

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod native;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub(super) use native::Connection;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod attachment;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_recipients_allow_more_than_eight_valid_unique_addresses() {
        let recipients: Vec<_> = (0..9).map(|i| format!("user{i}@example.invalid")).collect();
        for name in ["create_draft", "send_message", "reply"] {
            let schema = tool_definition(action(name).unwrap());
            let to = &schema["inputSchema"]["properties"]["to"];
            assert_eq!(to["minItems"], 1);
            assert!(to.get("maxItems").is_none());
            let mut args = json!({"subject":"Subject","body":"Body","to":recipients});
            if name == "reply" {
                args["messageId"] = json!("message");
            }
            validate(name, args.as_object().unwrap()).unwrap();
            for invalid in ["invalid", "USER0@example.invalid"] {
                args["to"][8] = json!(invalid);
                assert!(validate(name, args.as_object().unwrap()).is_err());
            }
            args["to"] = json!([]);
            assert!(validate(name, args.as_object().unwrap()).is_err());
        }
    }

    #[test]
    fn google_attachment_id_allows_8192_characters_only_for_attachments() {
        let check = |message: &str, attachment: &str| {
            let args = json!({"messageId":message,"attachmentId":attachment});
            validate("extract_attachment", args.as_object().unwrap())
        };
        check(&"m".repeat(256), &"a".repeat(8192)).unwrap();
        check("message", "inline_0_1").unwrap();
        assert!(check("message", &"a".repeat(8193)).is_err());
        assert!(check(&"m".repeat(257), "opaque").is_err());
        assert!(check("message", "bad/id").is_err());
    }
}

#[cfg(test)]
#[test]
fn optional_numeric_arguments_and_oversized_subject_are_checked_without_panics() {
    let mut args = json!({"messageId":"message", "attachmentId":"attachment"});
    assert!(validate("extract_attachment", args.as_object().unwrap()).is_ok());
    args["limit"] = Value::Null;
    assert!(validate("extract_attachment", args.as_object().unwrap()).is_err());
    let message = json!({"to":["fixture@example.test"], "subject":"x".repeat(8193), "body":"text"});
    assert!(validate("send_message", message.as_object().unwrap()).is_err());
}
