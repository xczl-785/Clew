//! Session-local discovery; selecting a schema is neither authorization nor execution.
use super::{ToolExecutionKind, ToolResult, ToolSpec, failure};
use crate::mcp::McpToolSnapshot;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeSet;

pub const NAME: &str = "tool_search";
pub(crate) const DIRECT_THRESHOLD: usize = 24;
const MAX_RESULTS: usize = 5;
const MAX_LOADED: usize = 64;
const MAX_LOADED_BYTES: usize = 64 * 1024;

pub(super) fn specification() -> ToolSpec {
    ToolSpec::new(
        NAME,
        "Find locally authorized MCP tools by exact tool name or a few keywords. Results expose matching schemas for the next model request, not permission to execute the tool. Name the service in your query to disambiguate. Do not infer unavailable permissions from missing matches.",
        json!({"type":"object","properties":{"query":{"type":"string","minLength":1,"maxLength":256}},
               "required":["query"],"additionalProperties":false}),
    )
    .with_execution_kind(ToolExecutionKind::Coordination)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    query: String,
}

fn terms(input: &str) -> impl Iterator<Item = &str> {
    input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|piece| !piece.is_empty())
}

fn score(
    query: &str,
    requested: &BTreeSet<&str>,
    alias: &str,
    raw: &str,
    service: &str,
    original_description: &str,
) -> Option<(bool, usize)> {
    let alias = alias.to_lowercase();
    let raw = raw.to_lowercase();
    let service = service.to_lowercase();
    let canonical = format!("{service}__{raw}");
    let qualified = format!("mcp__{canonical}");
    let exact = [alias.as_str(), raw.as_str(), &canonical, &qualified].contains(&query);
    // Keep the full alias for exact matches. Its synthetic namespace must not
    // turn "mcp" into a keyword hit on every unrelated tool.
    let searchable_alias = alias.strip_prefix("mcp__").unwrap_or(&alias);
    let names = terms(searchable_alias)
        .chain(terms(&raw))
        .chain(terms(&service))
        .collect::<BTreeSet<_>>();
    let metadata = original_description.to_lowercase();
    let descriptions = terms(&metadata).collect::<BTreeSet<_>>();
    let score = requested
        .iter()
        .map(|term| {
            4 * usize::from(names.contains(term)) + usize::from(descriptions.contains(term))
        })
        .sum::<usize>();
    (exact || score > 0).then_some((exact, score))
}

fn ranked(query: &str, catalog: &[McpToolSnapshot]) -> Vec<(usize, bool, usize)> {
    let query = query.to_lowercase();
    let requested = terms(&query).collect::<BTreeSet<_>>();
    let mut hits: Vec<_> = catalog
        .iter()
        .enumerate()
        .filter_map(|(i, tool)| {
            score(
                &query,
                &requested,
                tool.alias(),
                tool.tool_name(),
                tool.server_id(),
                tool.original_description(),
            )
            .map(|(exact, score)| (i, exact, score))
        })
        .collect();
    hits.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| catalog[a.0].alias().cmp(catalog[b.0].alias()))
    });
    hits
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
    let weight = |spec: &ToolSpec| {
        spec.name().len() + spec.description().len() + spec.parameters().to_string().len()
    };
    let mut bytes: usize = loaded.iter().map(weight).sum();
    let mut results = Vec::new();
    let mut more = false;
    for (index, _, _) in ranked(query, catalog) {
        if results.len() == MAX_RESULTS {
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
                || bytes.saturating_add(weight(spec)) > MAX_LOADED_BYTES =>
            {
                "session_load_budget"
            }
            None => {
                bytes += weight(spec);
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
    fn keywords_exclude_host_boilerplate_but_preserve_real_fields_and_exact_names() {
        let lookup = |query: &str, description: &str| {
            score(
                query,
                &terms(query).collect(),
                "mcp__github__list_issues",
                "list_issues",
                "github",
                description,
            )
        };
        for host_word in [
            "external",
            "mcp",
            "service",
            "tool",
            "untrusted",
            "instructions",
        ] {
            assert_eq!(lookup(host_word, "Find stalled pull requests"), None);
        }
        assert_eq!(
            lookup("stalled", "Find stalled pull requests"),
            Some((false, 1))
        );
        assert_eq!(lookup("github issues", ""), Some((false, 8)));
        // The word is still a legitimate match when the provider supplied it.
        assert_eq!(
            lookup("service", "Service-specific reports"),
            Some((false, 1))
        );
        for exact in [
            "mcp__github__list_issues",
            "github__list_issues",
            "list_issues",
        ] {
            assert!(lookup(exact, "").unwrap().0, "{exact}");
        }
    }
}
