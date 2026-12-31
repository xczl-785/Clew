//! Read-only observation of the prepared request. Never feeds request construction.
use super::*;
use crate::usage::{ContextEstimate, ContextObservation, PrefixFingerprints};
use ring::digest::{Context, SHA256};

fn digest(parts: impl IntoIterator<Item = String>) -> String {
    let mut hash = Context::new(&SHA256);
    for part in parts {
        hash.update(&(part.len() as u64).to_le_bytes());
        hash.update(part.as_bytes());
    }
    hash.finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl ModelRequest {
    pub(crate) fn usage_context(&self, route: Option<String>) -> ContextObservation {
        let mut estimate = ContextEstimate::default();
        estimate.rules = chat::estimate_serialized_tokens(self.instructions());
        let mut rules = vec![self.instructions().to_owned()];
        if let Some(memory) = self.memory_context() {
            estimate.rules += chat::estimate_serialized_tokens(memory);
            rules.push(memory.to_owned());
        }
        // Compare current rule state, not its changing history position.
        if let Some((_, rule)) = self.project_rule_guidance().last() {
            rules.push(rule.to_owned());
        }
        let mut skills = Vec::new();
        let mut skill_catalog = None;
        let mut rule_version = None;
        let mut checkpoint = Vec::new();
        let mut tool_state = Vec::new();
        for (entry, mut encoded) in self.history.iter().zip(self.encoded_history()) {
            match entry {
                HistoryEntry::WorldState(update) => {
                    skill_catalog = update
                        .snapshot
                        .sections
                        .get(&crate::world_state::WorldStateSectionId::SkillCatalog)
                        .cloned();
                    rule_version = Some(
                        serde_json::to_string(&update.snapshot.project_rules)
                            .expect("rule version serializes"),
                    );
                    tool_state = vec![
                        serde_json::to_string(&update.snapshot.tool_catalog)
                            .expect("tool declarations serialize"),
                    ];
                    // Count definitions separately from host rules, exactly once.
                    for key in ["tool_items", "mcp_catalog"] {
                        if let Some(value) = encoded.as_object_mut().and_then(|v| v.remove(key)) {
                            estimate.tools += chat::estimate_wire_tokens(&value);
                        }
                    }
                    estimate.rules += chat::estimate_wire_tokens(&encoded);
                }
                HistoryEntry::SkillContext(_) | HistoryEntry::SkillUsageManifest(_) => {
                    skills.push(encoded.to_string());
                    estimate.rules += chat::estimate_wire_tokens(&encoded);
                }
                HistoryEntry::CompactionSummary(summary) => {
                    checkpoint = vec![summary.clone()];
                    estimate.history += chat::estimate_wire_tokens(&encoded);
                }
                _ => estimate.history += chat::estimate_wire_tokens(&encoded),
            }
        }
        let declared = self
            .top_level_tools()
            .map(crate::world_state::WorldStateToolDeclaration::from_spec)
            .collect::<Vec<_>>();
        if !declared.is_empty() {
            let encoded = serde_json::to_string(&declared).expect("tool declarations serialize");
            estimate.tools += chat::estimate_serialized_tokens(&encoded);
            tool_state.push(encoded);
        }
        // Portable tile approximation, not a provider's exact image tokenizer.
        let image_tokens =
            |w: u32, h: u32| 85 + 170 * u64::from(w.div_ceil(512)) * u64::from(h.div_ceil(512));
        estimate.images = self
            .projected_user_images()
            .map(|image| image_tokens(image.reference().width, image.reference().height))
            .sum::<u64>()
            + self
                .projected_mcp_images()
                .map(|image| image_tokens(image.width(), image.height()))
                .sum::<u64>();
        skills.extend(skill_catalog);
        rules.extend(rule_version);
        ContextObservation {
            estimate,
            prefix: PrefixFingerprints {
                rules: digest(rules),
                tools: digest(tool_state),
                skills: digest(skills),
                route: route.map(|r| digest([r])),
                checkpoint: digest(checkpoint),
            },
            changes: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::{PrefixChange, UsageModelIdentity, UsageSample};

    #[test]
    fn skills_and_images_are_separate_and_changes_survive_roundtrip() {
        let mut world = crate::world_state::WorldStateUpdate::default();
        world.snapshot.sections.insert(
            crate::world_state::WorldStateSectionId::SkillCatalog,
            "private skills one".into(),
        );
        let request = ModelRequest::new(
            "rules".into(),
            vec![HistoryEntry::WorldState(world.clone())],
            vec![],
        );
        let old = request.usage_context(None);
        let previous = UsageSample {
            model: None,
            input_tokens: 100,
            cached_input_tokens: Some(0),
            cache_write_input_tokens: Some(0),
            output_tokens: 1,
            context: Some(old.clone()),
        };
        world.snapshot.sections.insert(
            crate::world_state::WorldStateSectionId::SkillCatalog,
            "private skills two".into(),
        );
        let mut changed = ModelRequest::new(
            "rules".into(),
            vec![HistoryEntry::WorldState(world)],
            vec![],
        )
        .usage_context(None);
        changed.compare(Some(&previous), None);
        assert_eq!(changed.changes, Some(vec![PrefixChange::Skills]));
        let json = serde_json::to_string(&changed).unwrap();
        assert!(!json.contains("private"));
        assert_eq!(
            serde_json::from_str::<ContextObservation>(&json).unwrap(),
            changed
        );
        let image =
            crate::user_image::PreparedUserImage::prepare_rgba(1, 1, vec![0, 0, 0, 255]).unwrap();
        let attachment = image.reference().clone();
        let mut request = ModelRequest::new(
            "rules".into(),
            vec![HistoryEntry::UserMessageWithImages {
                content: "picture".into(),
                attachments: vec![attachment],
            }],
            vec![],
        );
        request.user_images.insert(0, vec![image]);
        let context = request.usage_context(None);
        assert_eq!(context.estimate.images, 255);
        assert!(context.estimate.history > 0);
        assert_eq!(context.estimate.tools, 0);
        assert_eq!(context.changes, None);
    }

    #[test]
    fn fingerprints_ignore_ordinary_growth_but_capture_rules_tools_route_and_compaction() {
        let identity = Some(UsageModelIdentity {
            service: "test".into(),
            model: "model".into(),
        });
        let request = ModelRequest::new(
            "private rule".into(),
            vec![HistoryEntry::UserMessage("hello".into())],
            vec![],
        );
        let first = request.usage_context(Some("route-1".into()));
        let previous = UsageSample {
            model: identity.clone(),
            input_tokens: 100,
            cached_input_tokens: None,
            cache_write_input_tokens: None,
            output_tokens: 10,
            context: Some(first.clone()),
        };
        let mut grown = request.clone();
        grown
            .history
            .push(HistoryEntry::AssistantMessage("more history".into()));
        let mut next = grown.usage_context(Some("route-1".into()));
        next.compare(Some(&previous), identity.as_ref());
        assert_eq!(next.changes, Some(vec![]));
        assert!(next.estimate.history > first.estimate.history);
        grown.instructions.push_str(" changed");
        grown.tools.push(ToolSpec::new(
            "test",
            "private tool description",
            json!({"type":"object"}),
        ));
        grown
            .history
            .push(HistoryEntry::CompactionSummary("private summary".into()));
        let mut next = grown.usage_context(Some("route-2".into()));
        next.compare(Some(&previous), identity.as_ref());
        assert_eq!(
            next.changes,
            Some(vec![
                PrefixChange::Rules,
                PrefixChange::Tools,
                PrefixChange::ModelProtocol,
                PrefixChange::Checkpoint
            ])
        );
        let json = serde_json::to_string(&next).unwrap();
        for secret in ["private", "route-2", "more history"] {
            assert!(!json.contains(secret));
        }
        assert!(next.estimate.tools > 0);
        assert_eq!(next.estimate.images, 0);
    }
}
