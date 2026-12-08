//! The accepted JSON Schema subset is explicit. Unknown validation keywords are
//! rejected at discovery rather than silently promising to validate them.

use super::McpError;
use jsonschema::{Draft, PatternOptions, PatternSyntax, Validator};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

const MAX_SCHEMA_BYTES: usize = 8 * 1024;
const MAX_SCHEMA_DEPTH: usize = 12;
const MAX_ARGUMENT_BYTES: usize = 32 * 1024;
const MAX_COMPILED_REGEX_BYTES: usize = 256 * 1024;
const MAX_REGEX_DFA_CACHE_BYTES: usize = 64 * 1024;

fn dialect(value: &Value) -> Option<Draft> {
    match value.as_str()? {
        "http://json-schema.org/draft-07/schema#" => Some(Draft::Draft7),
        "https://json-schema.org/draft/2019-09/schema" => Some(Draft::Draft201909),
        "https://json-schema.org/draft/2020-12/schema" => Some(Draft::Draft202012),
        _ => None,
    }
}

pub(super) struct ArgumentsSchema(Validator);

pub(super) fn compile(schema: &Value) -> Result<ArgumentsSchema, McpError> {
    if serde_json::to_vec(schema).map_or(true, |v| v.len() > MAX_SCHEMA_BYTES)
        || schema.get("type").and_then(Value::as_str) != Some("object")
        || !schema_supported(schema, 0)
    {
        return Err(McpError::InvalidSchema);
    }
    let draft = schema
        .get("$schema")
        .map_or(Some(Draft::Draft202012), dialect)
        .ok_or(McpError::InvalidSchema)?;
    jsonschema::options()
        .with_draft(draft)
        .offline()
        .with_pattern_options(
            PatternOptions::regex()
                .syntax(PatternSyntax::Ecma262)
                .size_limit(MAX_COMPILED_REGEX_BYTES)
                .dfa_size_limit(MAX_REGEX_DFA_CACHE_BYTES),
        )
        .build(schema)
        .map(ArgumentsSchema)
        .map_err(|_| McpError::InvalidSchema)
}

fn schema_supported(schema: &Value, depth: usize) -> bool {
    if depth > MAX_SCHEMA_DEPTH {
        return false;
    }
    if schema.is_boolean() {
        return true;
    }
    let Some(object) = schema.as_object() else {
        return false;
    };
    for (key, value) in object {
        let valid = match key.as_str() {
            "$schema" => depth == 0 && dialect(value).is_some(),
            "title" | "description" | "$comment" | "pattern" => value.is_string(),
            "default" | "const" => true,
            "examples" => value.is_array(),
            "type" => {
                value.as_str().is_some_and(is_type)
                    || value.as_array().is_some_and(|types| {
                        !types.is_empty()
                            && types.iter().all(|kind| kind.as_str().is_some_and(is_type))
                            && types
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<BTreeSet<_>>()
                                .len()
                                == types.len()
                    })
            }
            "properties" => value.as_object().is_some_and(|props| {
                props
                    .values()
                    .all(|child| schema_supported(child, depth + 1))
            }),
            "items" | "additionalProperties" => schema_supported(value, depth + 1),
            "required" => value.as_array().is_some_and(|items| {
                items.iter().all(Value::is_string)
                    && items
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<BTreeSet<_>>()
                        .len()
                        == items.len()
            }),
            "enum" => value.as_array().is_some_and(|items| {
                !items.is_empty()
                    && items.iter().enumerate().all(|(index, item)| {
                        !items[..index].iter().any(|before| json_equal(before, item))
                    })
            }),
            "minLength" | "maxLength" | "minItems" | "maxItems" | "minProperties"
            | "maxProperties" => value.as_u64().is_some(),
            _ => false,
        };
        if !valid {
            return false;
        }
    }
    true
}

fn is_type(kind: &str) -> bool {
    matches!(
        kind,
        "null" | "boolean" | "object" | "array" | "number" | "integer" | "string"
    )
}

// JSON Schema equality compares the value, not the number's spelling or object order.
fn json_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => {
            match (a.as_i64(), a.as_u64(), b.as_i64(), b.as_u64()) {
                (Some(a), _, Some(b), _) => a == b,
                (_, Some(a), _, Some(b)) => a == b,
                (_, _, _, _) if a.is_f64() && b.is_f64() => a.as_f64() == b.as_f64(),
                _ => {
                    let (float, int) = if a.is_f64() { (a, b) } else { (b, a) };
                    float.as_f64().is_some_and(|f| {
                        f.fract() == 0.0
                            && if let Some(n) = int.as_i64() {
                                f >= i64::MIN as f64 && f < -(i64::MIN as f64) && f as i64 == n
                            } else if let Some(n) = int.as_u64() {
                                f >= 0.0 && f < 18_446_744_073_709_551_616.0 && f as u64 == n
                            } else {
                                false
                            }
                    })
                }
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, value)| b.get(key).is_some_and(|other| json_equal(value, other)))
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(left, right)| json_equal(left, right))
        }
        _ => left == right,
    }
}

impl ArgumentsSchema {
    pub(super) fn arguments(&self, raw: &str) -> Result<Map<String, Value>, McpError> {
        if raw.len() > MAX_ARGUMENT_BYTES {
            return Err(McpError::ArgumentsTooLarge);
        }
        let value: Value = serde_json::from_str(raw).map_err(|_| McpError::InvalidArguments)?;
        if !self.0.is_valid(&value) {
            return Err(McpError::InvalidArguments);
        }
        let Value::Object(object) = value else {
            return Err(McpError::InvalidArguments);
        };
        Ok(object)
    }
}
#[cfg(test)]
#[test]
fn compiled_schema_preserves_the_existing_mcp_subset() {
    use serde_json::json;

    let mut definition = json!({
        "type": "object",
        "minProperties": 2,
        "maxProperties": 4,
        "required": ["name", "items"],
        "properties": {
            "name": {"type": "string", "minLength": 2, "maxLength": 3},
            "items": {"type": "array", "minItems": 1, "maxItems": 2,
                      "items": {"type": "integer", "enum": [1, 3, 9007199254740993_u64]}},
            "tag": {"type": ["null", "string"], "default": "fallback"},
            "nested": {"type": "object", "additionalProperties": {"const": {"n": 1}}}
        },
        "additionalProperties": false
    });
    for dialect in [
        "http://json-schema.org/draft-07/schema#",
        "https://json-schema.org/draft/2019-09/schema",
        "https://json-schema.org/draft/2020-12/schema",
    ] {
        definition["$schema"] = json!(dialect);
        let compiled = compile(&definition).unwrap();
        for (raw, expected) in [
            (r#"{"name":"甲乙","items":[1,3.0]}"#, true),
            (
                r#"{"name":"ab","items":[9007199254740993],"nested":{"value":{"n":1.0}},"tag":null}"#,
                true,
            ),
            (r#"{"name":"ab","items":[9007199254740992.0]}"#, false),
            (r#"{"items":[1]}"#, false),
            (r#"{"name":"甲","items":[1]}"#, false),
            (r#"{"name":"abcd","items":[1]}"#, false),
            (r#"{"name":"ab","items":[]}"#, false),
            (r#"{"name":"ab","items":[1,3,1]}"#, false),
            (r#"{"name":"ab","items":[1.2]}"#, false),
            (r#"{"name":"ab","items":[2]}"#, false),
            (r#"{"name":"ab","items":[1],"tag":false}"#, false),
            (
                r#"{"name":"ab","items":[1],"nested":{"value":{"n":2}}}"#,
                false,
            ),
            (r#"{"name":"ab","items":[1],"extra":true}"#, false),
        ] {
            assert_eq!(
                compiled.arguments(raw).is_ok(),
                expected,
                "{dialect}: {raw}"
            );
        }
    }
}

#[cfg(test)]
#[test]
fn compiled_schema_uses_ecmascript_patterns_without_automatic_anchoring() {
    use serde_json::json;

    let board = compile(&json!({
        "$schema": "http://json-schema.org/draft-07/schema#",
        "type": "object",
        "properties": {"project": {"type": "string", "pattern": "^[a-zA-Z0-9_-]+$"}}
    }))
    .unwrap();
    assert!(board.arguments("{}").is_ok());
    assert!(board.arguments(r#"{"project":"CLEW_1-test"}"#).is_ok());
    for project in ["", "Codebase Agent", "甲", "Clew\n"] {
        assert!(
            board
                .arguments(&json!({"project": project}).to_string())
                .is_err()
        );
    }

    let definition = |pattern| json!({"type":"object","properties":{"value":{"pattern":pattern}}});
    let digits = compile(&definition(json!(r"\d+"))).unwrap();
    assert!(digits.arguments(r#"{"value":"item-17-end"}"#).is_ok());
    assert!(digits.arguments(r#"{"value":"٣"}"#).is_err());
    assert!(digits.arguments(r#"{"value":3}"#).is_ok());
    for pattern in [json!("["), json!("(?<=x)y"), json!("a{1000000}"), json!(42)] {
        assert!(matches!(
            compile(&definition(pattern)),
            Err(McpError::InvalidSchema)
        ));
    }
}
