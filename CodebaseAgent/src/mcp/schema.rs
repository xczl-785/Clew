//! The accepted JSON Schema subset is explicit. Unknown validation keywords are
//! rejected at discovery rather than silently promising to validate them.

use super::McpError;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

const MAX_SCHEMA_BYTES: usize = 8 * 1024;
const MAX_SCHEMA_DEPTH: usize = 12;
pub(super) const MAX_ARGUMENT_BYTES: usize = 32 * 1024;

const DIALECTS: &[&str] = &[
    "http://json-schema.org/draft-07/schema#",
    "https://json-schema.org/draft/2019-09/schema",
    "https://json-schema.org/draft/2020-12/schema",
];

pub(super) fn check(schema: &Value) -> Result<(), McpError> {
    if serde_json::to_vec(schema).map_or(true, |v| v.len() > MAX_SCHEMA_BYTES)
        || schema.get("type").and_then(Value::as_str) != Some("object")
        || !schema_supported(schema, 0)
    {
        return Err(McpError::InvalidSchema);
    }
    Ok(())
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
            "$schema" => depth == 0 && value.as_str().is_some_and(|v| DIALECTS.contains(&v)),
            "title" | "description" | "$comment" => value.is_string(),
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

fn matches_type(kind: &str, value: &Value) -> bool {
    match kind {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        "number" => value.is_number(),
        "integer" => {
            value.is_i64() || value.is_u64() || value.as_f64().is_some_and(|v| v.fract() == 0.0)
        }
        "string" => value.is_string(),
        _ => false,
    }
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

fn within(schema: &Map<String, Value>, count: usize, min: &str, max: &str) -> bool {
    let count = count as u64;
    schema
        .get(min)
        .and_then(Value::as_u64)
        .is_none_or(|bound| count >= bound)
        && schema
            .get(max)
            .and_then(Value::as_u64)
            .is_none_or(|bound| count <= bound)
}

fn validates(schema: &Value, value: &Value) -> bool {
    let Some(schema) = schema.as_object() else {
        return schema == &Value::Bool(true);
    };
    if let Some(kind) = schema.get("type") {
        let valid_type = if let Some(kinds) = kind.as_array() {
            kinds
                .iter()
                .filter_map(Value::as_str)
                .any(|kind| matches_type(kind, value))
        } else {
            kind.as_str().is_some_and(|kind| matches_type(kind, value))
        };
        if !valid_type {
            return false;
        }
    }
    if schema
        .get("const")
        .is_some_and(|constant| !json_equal(constant, value))
        || schema
            .get("enum")
            .and_then(Value::as_array)
            .is_some_and(|choices| !choices.iter().any(|choice| json_equal(choice, value)))
    {
        return false;
    }
    if let Some(object) = value.as_object() {
        if !within(schema, object.len(), "minProperties", "maxProperties")
            || schema
                .get("required")
                .and_then(Value::as_array)
                .is_some_and(|keys| {
                    keys.iter()
                        .filter_map(Value::as_str)
                        .any(|key| !object.contains_key(key))
                })
        {
            return false;
        }
        let properties = schema.get("properties").and_then(Value::as_object);
        let additional = schema.get("additionalProperties");
        return object.iter().all(|(key, item)| {
            properties
                .and_then(|properties| properties.get(key))
                .or(additional)
                .is_none_or(|rule| validates(rule, item))
        });
    }
    if let Some(items) = value.as_array() {
        return within(schema, items.len(), "minItems", "maxItems")
            && schema
                .get("items")
                .is_none_or(|rule| items.iter().all(|item| validates(rule, item)));
    }
    value
        .as_str()
        .is_none_or(|s| within(schema, s.chars().count(), "minLength", "maxLength"))
}

pub(super) fn arguments(schema: &Value, raw: &str) -> Result<Map<String, Value>, McpError> {
    if raw.len() > MAX_ARGUMENT_BYTES {
        return Err(McpError::ArgumentsTooLarge);
    }
    let value: Value = serde_json::from_str(raw).map_err(|_| McpError::InvalidArguments)?;
    if !validates(schema, &value) {
        return Err(McpError::InvalidArguments);
    }
    let Value::Object(object) = value else {
        return Err(McpError::InvalidArguments);
    };
    Ok(object)
}
