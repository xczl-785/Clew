//! The matching desktop may give this short-lived helper one image from an
//! explicit user action. This process never takes a path or contacts a model.
use codebase_agent::user_image::{MAX_SOURCE_BYTES, PreparedUserImage};
use std::{
    io::{Read, Write},
    process::ExitCode,
};

pub(crate) fn run() -> ExitCode {
    let mut raw = Vec::new();
    let result = match std::io::stdin()
        .take((MAX_SOURCE_BYTES + 1) as u64)
        .read_to_end(&mut raw)
    {
        Ok(_) if raw.len() > MAX_SOURCE_BYTES => {
            serde_json::json!({"error":{"code":"image_source_too_large"}})
        }
        Ok(_) => match PreparedUserImage::prepare(&raw) {
            Ok(image) => serde_json::json!({
                "ref": image.reference(),
                "preview": image.data_url(),
            }),
            Err(error) => serde_json::json!({"error":{"code":error.code()}}),
        },
        Err(_) => serde_json::json!({"error":{"code":"image_read_failed"}}),
    };
    let mut out = std::io::stdout().lock();
    if serde_json::to_writer(&mut out, &result).is_err() || out.flush().is_err() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
