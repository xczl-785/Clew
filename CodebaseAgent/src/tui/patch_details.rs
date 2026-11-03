//! Patch result presentation only. Call/Output remains the source of execution facts.
use super::ToolDetail;
use codebase_agent::i18n::{LocaleSnapshot, messages};
use serde_json::Value;

pub(super) fn summary(
    detail: &ToolDetail,
    locale: &LocaleSnapshot,
) -> Option<(String, Option<String>)> {
    match detail.tool_name.as_str() {
        "apply_patch" => Some((
            locale.format(&messages::tool_apply_patch()),
            patch_paths(detail),
        )),
        "get_turn_diff" => Some((locale.format(&messages::tool_get_turn_diff()), None)),
        _ => None,
    }
}

fn patch_paths(detail: &ToolDetail) -> Option<String> {
    if let Some(paths) = detail
        .output
        .as_deref()
        .and_then(|output| serde_json::from_str::<Value>(output).ok())
        .filter(|result| result["operation"] == "apply_patch")
        .and_then(|result| result.get("paths").and_then(Value::as_array).cloned())
    {
        let paths = paths.iter().filter_map(Value::as_str).collect::<Vec<_>>();
        return (!paths.is_empty()).then(|| paths.join(", "));
    }
    let arguments: Value = serde_json::from_str(detail.arguments.as_deref()?).ok()?;
    let paths = arguments["patch"]
        .as_str()?
        .lines()
        .filter_map(|line| {
            [
                "*** Add File: ",
                "*** Update File: ",
                "*** Delete File: ",
                "*** Move to: ",
            ]
            .iter()
            .find_map(|prefix| line.strip_prefix(prefix))
        })
        .collect::<Vec<_>>();
    (!paths.is_empty()).then(|| paths.join(", "))
}

/// A readable projection precedes the existing raw arguments and result block.
/// Unknown result shapes keep the original generic detail presentation.
pub(super) fn formatted(detail: &ToolDetail, locale: &LocaleSnapshot) -> Option<String> {
    let result: Value = serde_json::from_str(detail.output.as_deref()?).ok()?;
    if result["operation"].as_str()? != detail.tool_name {
        return None;
    }
    let exact = result.get("exact")?.as_bool()?;
    let diff = result.get("diff")?;
    if !diff.is_null() && !diff.is_string() {
        return None;
    }
    let mut parts = Vec::new();
    match detail.tool_name.as_str() {
        "apply_patch" => {
            parts.push(locale.format(&messages::patch_current_diff()));
            if !exact {
                parts.push(locale.format(&messages::patch_current_diff_inexact()));
            }
            append_diff(&mut parts, diff, exact, locale);
            parts.push(locale.format(&messages::patch_turn_diff()));
            let turn_exact = result.get("turn_diff_exact")?.as_bool()?;
            let turn_diff = result.get("turn_diff")?;
            if !turn_diff.is_null() && !turn_diff.is_string() {
                return None;
            }
            if turn_exact {
                append_diff(&mut parts, turn_diff, true, locale);
            } else {
                parts.push(locale.format(&messages::patch_diff_unavailable()));
            }
        }
        "get_turn_diff" => {
            parts.push(locale.format(&messages::patch_turn_diff()));
            if exact {
                append_diff(&mut parts, diff, true, locale);
            } else {
                parts.push(locale.format(&messages::patch_diff_unavailable()));
            }
        }
        _ => return None,
    }
    if result.get("truncated").and_then(Value::as_bool) == Some(true) {
        parts.push(locale.format(&messages::patch_diff_truncated()));
    }
    if let Some(error) = result.get("error").filter(|error| !error.is_null()) {
        parts.push(locale.format(&messages::patch_error(
            error.get("code")?.as_str()?,
            error.get("message")?.as_str()?,
        )));
    }
    parts.push(locale.format(&messages::patch_scope_note()));
    Some(parts.join("\n"))
}

fn append_diff(parts: &mut Vec<String>, diff: &Value, exact: bool, locale: &LocaleSnapshot) {
    if let Some(diff) = diff.as_str().filter(|diff| !diff.is_empty()) {
        parts.push(diff.to_owned());
    } else if exact {
        parts.push(locale.format(&messages::patch_diff_empty()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_move_summary_includes_source_and_destination() {
        let locale = LocaleSnapshot::new("en").unwrap();
        let detail = ToolDetail {
            tool_name: "apply_patch".into(),
            arguments: Some(serde_json::json!({"patch":"*** Begin Patch\n*** Update File: old.txt\n*** Move to: nested/new.txt\n@@\n-old\n+new\n*** End Patch"}).to_string()),
            ..ToolDetail::default()
        };
        assert_eq!(
            summary(&detail, &locale).unwrap().1.as_deref(),
            Some("old.txt, nested/new.txt")
        );
    }

    #[test]
    fn confirmed_delete_and_move_display_actual_paths_and_diffs_in_all_locales() {
        for language in ["zh-Hans", "zh-Hant", "en"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            let diff = "diff --git a/deleted.txt b/deleted.txt\ndeleted file mode 100644\n--- a/deleted.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-deleted\ndiff --git a/old.txt b/new.txt\nrename from old.txt\nrename to new.txt\n@@ -1 +1 @@\n-old\n+new";
            let detail = ToolDetail {
                tool_name: "apply_patch".into(),
                output: Some(serde_json::json!({"operation":"apply_patch", "paths":["deleted.txt", "old.txt", "new.txt"], "exact":true, "diff":diff, "turn_diff":diff, "turn_diff_exact":true, "truncated":false, "error":null}).to_string()),
                ..ToolDetail::default()
            };
            assert_eq!(
                summary(&detail, &locale).unwrap().1.as_deref(),
                Some("deleted.txt, old.txt, new.txt")
            );
            let content = formatted(&detail, &locale).unwrap();
            assert_eq!(content.matches(diff).count(), 2, "{language}: {content}");
        }
    }

    #[test]
    fn truncated_success_keeps_both_diff_sections_and_warning_in_all_locales() {
        for (language, warning) in [
            ("zh-Hans", "显示内容已截断"),
            ("zh-Hant", "顯示內容已截斷"),
            ("en", "Displayed content was truncated"),
        ] {
            let locale = LocaleSnapshot::new(language).unwrap();
            let detail = ToolDetail {
                tool_name: "apply_patch".into(),
                output: Some(
                    serde_json::json!({"operation":"apply_patch", "exact":true,
                    "diff":"+本次片段", "turn_diff":"+累计片段", "turn_diff_exact":true,
                    "truncated":true, "error":null})
                    .to_string(),
                ),
                ..ToolDetail::default()
            };
            let content = formatted(&detail, &locale).unwrap();
            assert!(content.contains("+本次片段"));
            assert!(content.contains("+累计片段"));
            assert!(content.contains(warning), "{language}: {content}");
        }
    }

    #[test]
    fn turn_diff_unavailability_and_empty_diff_are_distinct_in_all_locales() {
        for (language, unavailable, empty) in [
            ("zh-Hans", "累计差异不可用", "没有净文本差异"),
            ("zh-Hant", "累計差異無法使用", "沒有淨文字差異"),
            ("en", "Turn diff unavailable", "No net text differences"),
        ] {
            let locale = LocaleSnapshot::new(language).unwrap();
            for exact in [false, true] {
                let detail = ToolDetail {
                    tool_name: "get_turn_diff".into(),
                    output: Some(
                        serde_json::json!({
                            "operation": "get_turn_diff", "diff": null, "exact": exact,
                            "truncated": false
                        })
                        .to_string(),
                    ),
                    ..ToolDetail::default()
                };
                let content = formatted(&detail, &locale).unwrap();
                assert_eq!(content.contains(unavailable), !exact);
                assert_eq!(content.contains(empty), exact);
            }
        }
    }

    #[test]
    fn unknown_or_unconfirmed_result_shape_uses_generic_details() {
        let locale = LocaleSnapshot::new("en").unwrap();
        for output in [
            "raw failure",
            r#"{"operation":"apply_patch","future":true}"#,
            r#"{"operation":"different","exact":true}"#,
        ] {
            let detail = ToolDetail {
                tool_name: "apply_patch".into(),
                output: Some(output.into()),
                ..ToolDetail::default()
            };
            assert!(formatted(&detail, &locale).is_none());
        }
    }

    #[test]
    fn an_empty_confirmed_path_list_does_not_claim_requested_paths_were_changed() {
        let locale = LocaleSnapshot::new("en").unwrap();
        let detail = ToolDetail {
            tool_name: "apply_patch".into(),
            arguments: Some(serde_json::json!({"patch": "*** Begin Patch\n*** Update File: request.rs\n@@\n-old\n+new\n*** End Patch"}).to_string()),
            output: Some(r#"{"operation":"apply_patch","paths":[]}"#.into()),
            ..ToolDetail::default()
        };
        assert!(summary(&detail, &locale).unwrap().1.is_none());
    }
}
