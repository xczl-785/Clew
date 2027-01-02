//! Offline JSON Schema compilation with resource bounds, not a keyword allowlist.
use super::McpError;
use jsonschema::{Draft, PatternOptions, PatternSyntax, Validator};
use serde_json::{Map, Value};

const MAX_SCHEMA_BYTES: usize = 128 * 1024;
const MAX_SCHEMA_DEPTH: usize = 64;
const MAX_SCHEMA_NODES: usize = 4096;
const MAX_ARGUMENT_BYTES: usize = 2 * 1024 * 1024;
const MAX_COMPILED_REGEX_BYTES: usize = 256 * 1024;
const MAX_REGEX_DFA_CACHE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaDiagnostic {
    pub code: &'static str,
    pub path: String,
}
impl SchemaDiagnostic {
    fn at(code: &'static str, path: &str) -> Self {
        Self {
            code,
            path: path
                .chars()
                .filter(|c| !c.is_control())
                .flat_map(|c| {
                    if c.is_ascii() {
                        c.to_string()
                    } else {
                        c.escape_unicode().to_string()
                    }
                    .chars()
                    .collect::<Vec<_>>()
                })
                .take(256)
                .collect(),
        }
    }
}
fn dialect(value: &Value) -> Option<Draft> {
    match value.as_str()? {
        "http://json-schema.org/draft-04/schema#" | "https://json-schema.org/draft-04/schema#" => {
            Some(Draft::Draft4)
        }
        "http://json-schema.org/draft-06/schema#" | "https://json-schema.org/draft-06/schema#" => {
            Some(Draft::Draft6)
        }
        "http://json-schema.org/draft-07/schema#" | "https://json-schema.org/draft-07/schema#" => {
            Some(Draft::Draft7)
        }
        "https://json-schema.org/draft/2019-09/schema" => Some(Draft::Draft201909),
        "https://json-schema.org/draft/2020-12/schema" => Some(Draft::Draft202012),
        _ => None,
    }
}
pub(super) struct ArgumentsSchema(Validator);
pub(super) fn compile(schema: &Value) -> Result<ArgumentsSchema, McpError> {
    compile_detailed(schema).map_err(|_| McpError::InvalidSchema)
}
pub(super) fn compile_detailed(schema: &Value) -> Result<ArgumentsSchema, SchemaDiagnostic> {
    if serde_json::to_vec(schema).map_or(true, |v| v.len() > MAX_SCHEMA_BYTES) {
        return Err(SchemaDiagnostic::at("schema_size_limit", ""));
    }
    if !schema.is_object()
        || schema
            .get("type")
            .is_some_and(|t| t.as_str() != Some("object"))
    {
        return Err(SchemaDiagnostic::at("schema_object_required", "/type"));
    }
    budget(schema, 0, &mut 0, "")?;
    references(schema, "")?;
    let draft = schema
        .get("$schema")
        .map_or(Some(Draft::Draft202012), dialect)
        .ok_or_else(|| SchemaDiagnostic::at("schema_dialect", "/$schema"))?;
    jsonschema::options()
        .with_draft(draft)
        .offline()
        .should_validate_formats(false)
        .with_pattern_options(
            PatternOptions::regex()
                .syntax(PatternSyntax::Ecma262)
                .size_limit(MAX_COMPILED_REGEX_BYTES)
                .dfa_size_limit(MAX_REGEX_DFA_CACHE_BYTES),
        )
        .build(schema)
        .map(ArgumentsSchema)
        // Never retain the validator's message or instance: both may contain remote data.
        .map_err(|error| SchemaDiagnostic::at("schema_invalid", error.instance_path().as_str()))
}
fn pointer(path: &str, key: &str) -> String {
    format!("{}/{}", path, key.replace('~', "~0").replace('/', "~1"))
}
fn budget(
    value: &Value,
    depth: usize,
    nodes: &mut usize,
    path: &str,
) -> Result<(), SchemaDiagnostic> {
    *nodes += 1;
    if depth > MAX_SCHEMA_DEPTH || *nodes > MAX_SCHEMA_NODES {
        return Err(SchemaDiagnostic::at("schema_complexity_limit", path));
    }
    match value {
        Value::Object(object) => {
            for (key, child) in object {
                budget(child, depth + 1, nodes, &pointer(path, key))?;
            }
        }
        Value::Array(array) => {
            for (i, child) in array.iter().enumerate() {
                budget(child, depth + 1, nodes, &pointer(path, &i.to_string()))?;
            }
        }
        _ => {}
    }
    Ok(())
}
// Visit schema positions only. A property/default named "$ref" is ordinary data.
// This is a schema-location walk, not a validation-keyword allowlist: validation
// and meta-schema checks belong to jsonschema. Unknown annotations are preserved.
fn references(schema: &Value, path: &str) -> Result<(), SchemaDiagnostic> {
    let Some(object) = schema.as_object() else {
        return Ok(());
    };
    for (key, value) in object {
        let at = pointer(path, key);
        match key.as_str() {
            "$ref" | "$dynamicRef" | "$recursiveRef" => {
                if !value.as_str().is_some_and(|s| s.starts_with('#')) {
                    return Err(SchemaDiagnostic::at("schema_external_reference", &at));
                }
            }
            "$schema" if dialect(value).is_none() => {
                return Err(SchemaDiagnostic::at("schema_dialect", &at));
            }
            "properties" | "patternProperties" | "$defs" | "definitions" | "dependentSchemas"
            | "dependencies" => {
                if let Some(children) = value.as_object() {
                    for (name, child) in children {
                        references(child, &pointer(&at, name))?;
                    }
                }
            }
            "allOf" | "anyOf" | "oneOf" | "prefixItems" => {
                if let Some(children) = value.as_array() {
                    for (i, child) in children.iter().enumerate() {
                        references(child, &pointer(&at, &i.to_string()))?;
                    }
                }
            }
            "items" if value.is_array() => {
                for (i, child) in value.as_array().unwrap().iter().enumerate() {
                    references(child, &pointer(&at, &i.to_string()))?;
                }
            }
            "items"
            | "additionalItems"
            | "additionalProperties"
            | "unevaluatedProperties"
            | "unevaluatedItems"
            | "propertyNames"
            | "contains"
            | "not"
            | "if"
            | "then"
            | "else"
            | "contentSchema" => references(value, &at)?,
            _ => {}
        }
    }
    Ok(())
}

impl ArgumentsSchema {
    pub(super) fn arguments(&self, raw: &str) -> Result<Map<String, Value>, McpError> {
        self.bounded_arguments(raw, MAX_ARGUMENT_BYTES)
    }
    pub(super) fn bounded_arguments(
        &self,
        raw: &str,
        max: usize,
    ) -> Result<Map<String, Value>, McpError> {
        if raw.len() > max {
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

#[cfg(test)]
#[test]
fn github_upstream_read_only_schemas_compile() {
    let fixture: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/mcp/github-tools.json")).unwrap();
    let tools = fixture["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 23);
    let rejected: Vec<_> = tools
        .iter()
        .filter(|t| compile(&t["inputSchema"]).is_err())
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(
        rejected.is_empty(),
        "Rejected upstream schemas: {rejected:?}"
    );
}

#[cfg(test)]
#[test]
fn standard_schema_constraints_references_and_extensions_are_enforced() {
    use serde_json::json;
    let schema = compile(&json!({
        "type":"object", "required":["page","tags","choice"],
        "$defs":{"page":{"type":"integer","minimum":1,"maximum":100}},
        "properties":{
            "page":{"$ref":"#/$defs/page", "x-mcp-header":"X-Page"},
            "tags":{"type":"array","uniqueItems":true,"items":{"type":"string"},"contains":{"const":"ok"}},
            "choice":{"oneOf":[{"type":"string","format":"email"},{"type":"null"}]},
            "dependent":{"type":"object","dependentRequired":{"a":["b"]}},
            "tuple":{"type":"array","prefixItems":[{"type":"string"},{"type":"number"}],"items":false},
            "conditional":{"if":{"type":"string"},"then":{"minLength":3},"else":{"minimum":2}},
            "patterned":{"type":"object","patternProperties":{"^x":{"type":"boolean"}},"additionalProperties":false}
        }
    })).unwrap();
    let valid = json!({"page":1,"tags":["ok"],"choice":null});
    assert!(schema.arguments(&valid.to_string()).is_ok());
    for (key, value) in [
        ("page", json!(0)),
        ("page", json!(101)),
        ("page", json!(1.5)),
        ("tags", json!(["ok", "ok"])),
        ("tags", json!(["other"])),
        ("choice", json!(false)),
        ("dependent", json!({"a":1})),
        ("tuple", json!(["a", 1, 2])),
        ("conditional", json!("ab")),
        ("conditional", json!(1)),
        ("patterned", json!({"x":1})),
        ("patterned", json!({"y":true})),
    ] {
        let mut invalid = valid.clone();
        invalid[key] = value;
        assert!(schema.arguments(&invalid.to_string()).is_err(), "{invalid}");
    }
    // Data and extension metadata must not be mistaken for schema positions.
    assert!(
        compile(
            &json!({"type":"object","properties":{"$ref":{"type":"string"}},
        "default":{"$ref":"https://example.invalid/data"},"x-mcp-header":"X-Test"})
        )
        .is_ok()
    );
}

#[cfg(test)]
#[test]
fn offline_schema_rejects_external_references_and_bounded_work() {
    use serde_json::json;
    for reference in [
        "https://example.invalid/schema",
        "file:///etc/passwd",
        "other.json",
        "#/missing",
    ] {
        assert!(
            compile(&json!({"type":"object","properties":{"value":{"$ref":reference}}})).is_err()
        );
    }
    for keyword in ["$dynamicRef", "$recursiveRef"] {
        let mut schema = json!({"type":"object"});
        schema[keyword] = json!("https://example.invalid/schema");
        assert_eq!(
            compile_detailed(&schema).err().unwrap().code,
            "schema_external_reference"
        );
    }
    assert!(compile(&json!({"type":"object","$schema":"https://example.invalid/meta"})).is_err());
    let mut nested = json!({"type":"string"});
    for _ in 0..70 {
        nested = json!({"type":"object","properties":{"child":nested}});
    }
    assert_eq!(
        compile_detailed(&nested).err().unwrap().code,
        "schema_complexity_limit"
    );
    assert_eq!(
        compile_detailed(&json!({"type":"object","description":"x".repeat(MAX_SCHEMA_BYTES + 1)}))
            .err()
            .unwrap()
            .code,
        "schema_size_limit"
    );
    assert_eq!(
        budget(&json!({"type":"object","enum":vec![0;4096]}), 0, &mut 0, "")
            .err()
            .unwrap()
            .code,
        "schema_complexity_limit"
    );
    let schema = compile(&json!({"type":"object"})).unwrap();
    assert!(matches!(
        schema.arguments(&json!({"value":"x".repeat(MAX_ARGUMENT_BYTES + 1)}).to_string()),
        Err(McpError::ArgumentsTooLarge)
    ));
}

#[cfg(test)]
#[test]
fn local_recursive_schema_and_diagnostic_projection_are_bounded() {
    let compiled = compile(&serde_json::json!({
        "type":"object","properties":{"child":{"$ref":"#"},"value":{"type":"integer"}},
        "additionalProperties":false
    }))
    .unwrap();
    assert!(compiled.arguments(r#"{"child":{"value":1}}"#).is_ok());
    assert!(compiled.arguments(r#"{"child":{"value":"bad"}}"#).is_err());
    let path = SchemaDiagnostic::at(
        "schema_invalid",
        &format!("/properties/{}\n", "😀\u{200e}".repeat(256)),
    )
    .path;
    assert!(path.is_ascii());
    assert!(path.len() <= 256);
    assert!(!path.contains('\n'));
}

#[cfg(test)]
#[test]
fn block4_legacy_drafts_omitted_type_and_format_annotations_are_supported() {
    for draft in [
        "http://json-schema.org/draft-04/schema#",
        "http://json-schema.org/draft-06/schema#",
    ] {
        let schema = serde_json::json!({"$schema":draft, "properties":{
            "value":{"type":"string","format":"email"}}, "required":["value"],
            "description":"x".repeat(16384)});
        let validator = compile(&schema).unwrap();
        assert!(
            validator
                .arguments(r#"{"value":"local-identifier"}"#)
                .is_ok()
        );
        assert!(validator.arguments(r#"{"value":42}"#).is_err());
        assert!(validator.arguments("[]").is_err());
    }
    let schema = compile(&serde_json::json!({"properties":{"text":{"type":"string"}}})).unwrap();
    assert!(
        schema
            .arguments(&serde_json::json!({"text":"x".repeat(65536)}).to_string())
            .is_ok()
    );
}
