//! Session-local discovery; selecting a schema is neither authorization nor execution.
use super::{ToolConcurrency, ToolExecutionKind, ToolResult, ToolSpec, failure};
use crate::{mcp::McpToolSnapshot, world_state::WorldStateToolDeclaration};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const NAME: &str = "tool_search";
pub(crate) const DIRECT_THRESHOLD: usize = 6;
const DEFAULT_RESULTS: usize = 5;
const MIN_RESULTS: usize = 1;
const MAX_RESULTS: usize = 10;
const MAX_LOADED: usize = 64;
const MAX_LOADED_BYTES: usize = 64 * 1024;

const BM25_K1: f64 = 1.2;
const BM25_B: f64 = 0.75;
const WEIGHT_NAME: f64 = 4.0;
const WEIGHT_PARAM: f64 = 2.0;
const WEIGHT_DESC: f64 = 1.0;

pub(super) fn specification() -> ToolSpec {
    ToolSpec::new(
        NAME,
        "Find locally authorized MCP tools by exact tool name or a few keywords. Results expose matching schemas for the next model request, not permission to execute the tool. Name the service in your query to disambiguate. Do not infer unavailable permissions from missing matches.",
        json!({
            "type": "object",
            "properties": {
                "query": {"type": "string", "minLength": 1, "maxLength": 256},
                "limit": {
                    "type": "integer",
                    "minimum": MIN_RESULTS,
                    "maximum": MAX_RESULTS,
                    "default": DEFAULT_RESULTS
                }
            },
            "required": ["query"],
            "additionalProperties": false
        }),
    )
    .with_concurrency(ToolConcurrency::Shared)
    .with_execution_kind(ToolExecutionKind::Coordination)
}

fn default_results() -> usize {
    DEFAULT_RESULTS
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    query: String,
    #[serde(default = "default_results")]
    limit: usize,
}

fn undouble_consonant(word: &mut String) {
    let bytes = word.as_bytes();
    if bytes.len() >= 4 {
        let last = bytes[bytes.len() - 1];
        let prev = bytes[bytes.len() - 2];
        if last == prev
            && matches!(
                last,
                b'b' | b'd' | b'f' | b'g' | b'm' | b'n' | b'p' | b'r' | b't'
            )
        {
            word.pop();
        }
    }
}

fn has_ascii_vowel(text: &str) -> bool {
    text.bytes()
        .any(|b| matches!(b, b'a' | b'e' | b'i' | b'o' | b'u' | b'y'))
}

fn stem(word: &str) -> String {
    if word.len() < 4 || !word.bytes().all(|b| b.is_ascii_lowercase()) {
        return word.to_owned();
    }
    let mut s = word.to_owned();
    if s.len() > 4 && s.ends_with("ies") {
        s.truncate(s.len() - 3);
        s.push('y');
    } else if s.len() > 4
        && (s.ends_with("sses")
            || s.ends_with("shes")
            || s.ends_with("ches")
            || s.ends_with("xes")
            || s.ends_with("zes"))
    {
        s.truncate(s.len() - 2);
    } else if s.len() > 3
        && s.ends_with('s')
        && !s.ends_with("ss")
        && !s.ends_with("us")
        && !s.ends_with("is")
    {
        s.pop();
    }

    if s.len() > 4 && s.ends_with("ied") {
        s.truncate(s.len() - 3);
        s.push('y');
    } else if s.len() >= 6 && s.ends_with("ing") && has_ascii_vowel(&s[..s.len() - 3]) {
        s.truncate(s.len() - 3);
        undouble_consonant(&mut s);
    } else if s.len() >= 5 && s.ends_with("ed") && has_ascii_vowel(&s[..s.len() - 2]) {
        s.truncate(s.len() - 2);
        undouble_consonant(&mut s);
    }

    if s.len() >= 4 && s.ends_with('e') && !s.ends_with("ee") {
        s.pop();
    }
    s
}

fn split_camel_piece(piece: &str, out: &mut Vec<String>) {
    let chars: Vec<char> = piece.chars().collect();
    if chars.is_empty() {
        return;
    }
    let mut start = 0;
    for i in 1..chars.len() {
        let prev = chars[i - 1];
        let curr = chars[i];
        let next = chars.get(i + 1).copied();
        let boundary = (prev.is_lowercase() && curr.is_uppercase())
            || (prev.is_ascii_digit() && curr.is_alphabetic())
            || (prev.is_alphabetic() && curr.is_ascii_digit())
            || (prev.is_uppercase() && curr.is_uppercase() && next.is_some_and(char::is_lowercase));
        if boundary {
            let token: String = chars[start..i].iter().collect();
            out.push(stem(&token.to_lowercase()));
            start = i;
        }
    }
    let tail: String = chars[start..].iter().collect();
    out.push(stem(&tail.to_lowercase()));
}

fn tokenize(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    for piece in input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|piece| !piece.is_empty())
    {
        split_camel_piece(piece, &mut out);
    }
    out
}

struct SearchDoc<'a> {
    alias: &'a str,
    raw: &'a str,
    service: &'a str,
    original_description: &'a str,
    parameters: &'a Value,
}

struct IndexedDoc {
    exact: bool,
    tf: BTreeMap<String, f64>,
    dl: f64,
}

fn index_doc(query_lower: &str, doc: &SearchDoc<'_>) -> IndexedDoc {
    let alias_lower = doc.alias.to_lowercase();
    let raw_lower = doc.raw.to_lowercase();
    let service_lower = doc.service.to_lowercase();
    let canonical = format!("{service_lower}__{raw_lower}");
    let qualified = format!("mcp__{canonical}");
    let exact = [
        alias_lower.as_str(),
        raw_lower.as_str(),
        canonical.as_str(),
        qualified.as_str(),
    ]
    .contains(&query_lower);

    // Keep the full alias for exact matches. Its synthetic namespace must not
    // turn "mcp" into a keyword hit on every unrelated tool.
    let searchable_alias = doc
        .alias
        .strip_prefix("mcp__")
        .or_else(|| doc.alias.strip_prefix("MCP__"))
        .unwrap_or(doc.alias);

    let mut tf = BTreeMap::<String, f64>::new();
    let mut dl = 0.0f64;

    let mut add_tokens = |tokens: Vec<String>, weight: f64| {
        for token in tokens {
            *tf.entry(token).or_default() += weight;
            dl += weight;
        }
    };

    add_tokens(tokenize(doc.service), WEIGHT_NAME);
    add_tokens(tokenize(doc.raw), WEIGHT_NAME);
    if !searchable_alias.eq_ignore_ascii_case(&canonical) {
        add_tokens(tokenize(searchable_alias), WEIGHT_NAME);
    }

    if let Some(properties) = doc.parameters.get("properties").and_then(Value::as_object) {
        for key in properties.keys() {
            add_tokens(tokenize(key), WEIGHT_PARAM);
        }
    }

    add_tokens(tokenize(doc.original_description), WEIGHT_DESC);

    IndexedDoc { exact, tf, dl }
}

fn rank_docs(query: &str, docs: &[SearchDoc<'_>]) -> Vec<(usize, bool, f64)> {
    if docs.is_empty() {
        return Vec::new();
    }
    let query_lower = query.to_lowercase();
    let requested: BTreeSet<String> = tokenize(query).into_iter().collect();
    let indexed: Vec<IndexedDoc> = docs
        .iter()
        .map(|doc| index_doc(&query_lower, doc))
        .collect();

    let n = indexed.len() as f64;
    let avgdl = (indexed.iter().map(|doc| doc.dl).sum::<f64>() / n).max(1.0);

    let mut df = BTreeMap::<&str, usize>::new();
    for doc in &indexed {
        for term in doc.tf.keys() {
            *df.entry(term.as_str()).or_default() += 1;
        }
    }

    let mut hits: Vec<(usize, bool, f64)> = indexed
        .iter()
        .enumerate()
        .filter_map(|(index, doc)| {
            let mut score = 0.0f64;
            for term in &requested {
                if let Some(&freq) = doc.tf.get(term.as_str()) {
                    let doc_freq = *df.get(term.as_str()).unwrap_or(&0) as f64;
                    let idf = (1.0 + (n - doc_freq + 0.5) / (doc_freq + 0.5)).ln();
                    let denom = freq + BM25_K1 * (1.0 - BM25_B + BM25_B * (doc.dl / avgdl));
                    score += idf * (freq * (BM25_K1 + 1.0)) / denom;
                }
            }
            (doc.exact || score > 0.0).then_some((index, doc.exact, score))
        })
        .collect();

    hits.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| b.2.total_cmp(&a.2))
            .then_with(|| docs[a.0].alias.cmp(docs[b.0].alias))
    });
    hits
}

fn ranked(query: &str, catalog: &[McpToolSnapshot]) -> Vec<(usize, bool, f64)> {
    let docs: Vec<_> = catalog
        .iter()
        .map(|tool| SearchDoc {
            alias: tool.alias(),
            raw: tool.tool_name(),
            service: tool.server_id(),
            original_description: tool.original_description(),
            parameters: tool.specification().parameters(),
        })
        .collect();
    rank_docs(query, &docs)
}

fn spec_weight(spec: &ToolSpec) -> usize {
    spec.name().len() + spec.description().len() + spec.parameters().to_string().len()
}

pub(super) fn restore(
    declarations: &[WorldStateToolDeclaration],
    catalog: &[McpToolSnapshot],
    loaded: &mut Vec<ToolSpec>,
) {
    let mut bytes: usize = loaded.iter().map(spec_weight).sum();
    for declaration in declarations {
        if !declaration.name.starts_with("mcp__") {
            continue;
        }
        if loaded.iter().any(|prior| prior.name() == declaration.name) {
            continue;
        }
        let Some(tool) = catalog.iter().find(|tool| tool.alias() == declaration.name) else {
            continue;
        };
        let spec = tool.specification();
        if spec.description() != declaration.description
            || spec.parameters() != &declaration.parameters
        {
            continue;
        }
        if loaded.len() >= MAX_LOADED {
            break;
        }
        let weight = spec_weight(spec);
        if bytes.saturating_add(weight) > MAX_LOADED_BYTES {
            continue;
        }
        bytes += weight;
        loaded.push(spec.clone());
    }
}

pub(super) fn search(
    arguments: &str,
    catalog: &[McpToolSnapshot],
    loaded: &mut Vec<ToolSpec>,
) -> ToolResult {
    let Ok(args) = serde_json::from_str::<Search>(arguments) else {
        return failure("InvalidArguments", "Supply a bounded tool_search query.");
    };
    let query = args.query.trim();
    if query.is_empty() || query.len() > 256 {
        return failure("InvalidArguments", "Supply a bounded tool_search query.");
    }
    if !(MIN_RESULTS..=MAX_RESULTS).contains(&args.limit) {
        return failure(
            "InvalidArguments",
            "Supply a tool_search limit between 1 and 10.",
        );
    }
    let mut bytes: usize = loaded.iter().map(spec_weight).sum();
    let mut results = Vec::new();
    let mut more = false;
    for (index, _, _) in ranked(query, catalog) {
        if results.len() == args.limit {
            more = true;
            break;
        }
        let tool = &catalog[index];
        let spec = tool.specification();
        let state = match loaded.iter().find(|prior| prior.name() == spec.name()) {
            Some(prior)
                if prior.description() == spec.description()
                    && prior.parameters() == spec.parameters() =>
            {
                "loaded"
            }
            Some(_) => "definition_changed_start_new_session",
            None if loaded.len() >= MAX_LOADED
                || bytes.saturating_add(spec_weight(spec)) > MAX_LOADED_BYTES =>
            {
                "session_load_budget"
            }
            None => {
                bytes += spec_weight(spec);
                loaded.push(spec.clone());
                "loaded"
            }
        };
        results.push(json!({"tool":tool.alias(),"server":tool.server_id(),"state":state}));
    }
    ToolResult::success(
        json!({"matches":results,"more_matches":more,
        "scope":"Only MCP tools currently available to this session were searched."})
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specification_is_shared_coordination_with_bounded_limit() {
        let spec = specification();
        assert_eq!(spec.name(), NAME);
        assert_eq!(spec.concurrency(), ToolConcurrency::Shared);
        assert_eq!(spec.execution_kind(), ToolExecutionKind::Coordination);
        let params = spec.parameters();
        assert_eq!(params["required"], json!(["query"]));
        assert_eq!(params["additionalProperties"], json!(false));
        assert_eq!(params["properties"]["limit"]["minimum"], json!(1));
        assert_eq!(params["properties"]["limit"]["maximum"], json!(10));
        assert_eq!(params["properties"]["limit"]["default"], json!(5));
    }

    #[test]
    fn keywords_exclude_host_boilerplate_but_preserve_real_fields_and_exact_names() {
        let empty = json!({"type": "object", "properties": {}});
        let lookup = |query: &str, description: &str| {
            let docs = [SearchDoc {
                alias: "mcp__github__list_issues",
                raw: "list_issues",
                service: "github",
                original_description: description,
                parameters: &empty,
            }];
            rank_docs(query, &docs)
        };
        for host_word in [
            "external",
            "mcp",
            "service",
            "tool",
            "untrusted",
            "instructions",
        ] {
            assert!(lookup(host_word, "Find stalled pull requests").is_empty());
        }
        assert_eq!(lookup("stalled", "Find stalled pull requests").len(), 1);
        assert_eq!(lookup("github issues", "").len(), 1);
        // The word is still a legitimate match when the provider supplied it.
        assert_eq!(lookup("service", "Service-specific reports").len(), 1);
        for exact in [
            "mcp__github__list_issues",
            "github__list_issues",
            "list_issues",
        ] {
            let hits = lookup(exact, "");
            assert_eq!(hits.len(), 1, "{exact}");
            assert!(hits[0].1, "{exact}");
        }
    }

    #[test]
    fn bm25_stems_common_inflections_weights_idf_and_indexes_parameter_names() {
        let empty = json!({"type": "object", "properties": {}});
        let issue_params = json!({
            "type": "object",
            "properties": {
                "owner": {"type": "string"},
                "pullRequestNumber": {"type": "integer"},
                "assignee": {"type": "string"}
            }
        });
        let docs = [
            SearchDoc {
                alias: "mcp__github__create_issue",
                raw: "create_issue",
                service: "github",
                original_description: "Create a new repository issue",
                parameters: &empty,
            },
            SearchDoc {
                alias: "mcp__github__search_code",
                raw: "search_code",
                service: "github",
                original_description: "Search source files across repositories",
                parameters: &empty,
            },
            SearchDoc {
                alias: "mcp__github__review_pr",
                raw: "review_pr",
                service: "github",
                original_description: "Inspect a repository review item",
                parameters: &issue_params,
            },
            SearchDoc {
                alias: "mcp__github__list_repos",
                raw: "list_repos",
                service: "github",
                original_description: "List repositories for the account",
                parameters: &empty,
            },
        ];

        // Stemming: creating / issues -> create_issue
        let hits = rank_docs("creating issues", &docs);
        assert_eq!(docs[hits[0].0].alias, "mcp__github__create_issue");

        // Stemming: created -> create_issue
        let hits = rank_docs("created issue", &docs);
        assert_eq!(docs[hits[0].0].alias, "mcp__github__create_issue");

        // Stemming: searching -> search_code
        let hits = rank_docs("searching code", &docs);
        assert_eq!(docs[hits[0].0].alias, "mcp__github__search_code");

        // Parameter property name indexing (including camelCase splitting)
        let hits = rank_docs("assignee", &docs);
        assert_eq!(hits.len(), 1);
        assert_eq!(docs[hits[0].0].alias, "mcp__github__review_pr");

        let hits = rank_docs("pull request number", &docs);
        assert_eq!(docs[hits[0].0].alias, "mcp__github__review_pr");

        // IDF: common term "github" appears in all 4 docs, while rare term "assignee"
        // only appears in review_pr, so "github assignee" ranks review_pr first.
        let hits = rank_docs("github assignee", &docs);
        assert_eq!(docs[hits[0].0].alias, "mcp__github__review_pr");
        assert!(hits[0].2 > hits[1].2);
    }

    #[test]
    fn limit_validation_rejects_out_of_bounds_and_null() {
        for bad in [
            r#"{"query":"x","limit":0}"#,
            r#"{"query":"x","limit":11}"#,
            r#"{"query":"x","limit":-1}"#,
            r#"{"query":"x","limit":null}"#,
            r#"{"query":"x","extra":1}"#,
        ] {
            let mut loaded = Vec::new();
            let result = search(bad, &[], &mut loaded);
            assert!(result.is_error(), "{bad}");
            assert!(result.content().contains("InvalidArguments"), "{bad}");
        }
        for ok in [
            r#"{"query":"x"}"#,
            r#"{"query":"x","limit":1}"#,
            r#"{"query":"x","limit":10}"#,
        ] {
            let mut loaded = Vec::new();
            let result = search(ok, &[], &mut loaded);
            assert!(!result.is_error(), "{ok}: {}", result.content());
        }
    }
}
