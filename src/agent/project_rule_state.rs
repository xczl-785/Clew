//! Project rule bodies are runtime-only. World State and Thread carry identity
//! and order; only the current trusted source can authorize use of a body.
use crate::history::HistoryEntry;
use crate::model::ProjectRuleMessage;
use crate::project_instructions::{InstructionProvenance, InstructionSnapshot};
use crate::world_state::ProjectRuleVersion;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Default)]
pub(super) struct ProjectRuleState {
    scope: Option<String>,
    current: Option<RuleBody>,
    invalidate_unknown_route: bool,
    accepted_epoch: Option<u64>,
    accepted_scope: Option<String>,
    accepted: BTreeMap<String, RuleBody>,
}

#[derive(Clone)]
struct RuleBody {
    revision: String,
    snapshot: Arc<InstructionSnapshot>,
    provenance: Arc<[InstructionProvenance]>,
    message: ProjectRuleMessage,
}

impl RuleBody {
    fn new(snapshot: &InstructionSnapshot, provenance: &[InstructionProvenance]) -> Self {
        let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
        // The fixed tag versions the exact role/text encoding. A different
        // encoding must not pretend an older wire item can be reproduced.
        digest.update(b"Clew project guidance user projection v1\0");
        let body = format!(
            "Current project guidance. This replaces previous project guidance in full.\n{}",
            snapshot.render()
        );
        digest.update(body.as_bytes());
        for source in provenance {
            for component in [&source.logical, &source.target] {
                let bytes = component.as_os_str().as_encoded_bytes();
                digest.update(&bytes.len().to_le_bytes());
                digest.update(bytes);
            }
        }
        let revision = digest
            .finish()
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Self {
            revision,
            snapshot: Arc::new(snapshot.clone()),
            provenance: Arc::from(provenance),
            message: ProjectRuleMessage::new(body),
        }
    }

    /// Normal edits may supersede a previously authorized version. If an old
    /// source is removed, retargeted, shadowed, cleared, or falls beyond the
    /// current read budget, do not keep sending its old body.
    fn covers(&self, old: &Self) -> bool {
        if self.revision == old.revision {
            return true;
        }
        if self.provenance.len() != self.snapshot.documents.len()
            || old.provenance.len() != old.snapshot.documents.len()
            || self.snapshot.discovery != old.snapshot.discovery
        {
            return false;
        }
        old.provenance
            .iter()
            .zip(&old.snapshot.documents)
            .all(|(source, previous)| {
                self.provenance
                    .iter()
                    .zip(&self.snapshot.documents)
                    .any(|(candidate, current)| {
                        source == candidate
                            && previous.scope == current.scope
                            && (previous.content.trim().is_empty()
                                || !current.content.trim().is_empty())
                            && (!current.truncated
                                || (previous.truncated
                                    && current.content.len() >= previous.content.len()))
                    })
            })
    }
}

impl ProjectRuleState {
    pub(super) fn prepare(
        &mut self,
        snapshot: Option<&InstructionSnapshot>,
        provenance: &[InstructionProvenance],
        scope: Option<String>,
        model_replaced: bool,
    ) {
        // Preparation may still fail admission. Only installation may replace
        // the accepted bodies. A library model without an authoritative route
        // identity cannot resume an accepted window after the Model is replaced.
        self.invalidate_unknown_route = model_replaced && scope.is_none();
        self.scope = scope;
        self.current = snapshot.map(|snapshot| RuleBody::new(snapshot, provenance));
    }

    fn body(&self, version: &ProjectRuleVersion, revision: &str) -> Option<&RuleBody> {
        self.current
            .as_ref()
            .filter(|body| body.revision == revision)
            .or_else(|| {
                (self.accepted_epoch == Some(version.epoch)
                    && self.accepted_scope == version.projection_scope
                    && !self.invalidate_unknown_route)
                    .then(|| self.accepted.get(revision))
                    .flatten()
            })
    }

    pub(super) fn version_for(&self, history: &[HistoryEntry]) -> Option<ProjectRuleVersion> {
        let previous =
            super::latest_world_state(history).and_then(|snapshot| snapshot.project_rules.as_ref());
        if previous.is_none() && self.current.is_none() {
            return None;
        }
        let epoch = previous.map_or(1, |previous| {
            let can_resume = previous.projection_scope == self.scope
                && (self.scope.is_some()
                    || (!self.invalidate_unknown_route
                        && self.accepted_epoch == Some(previous.epoch)))
                && history
                    .iter()
                    .filter_map(rule_version)
                    .filter(|version| version.epoch == previous.epoch)
                    .all(|version| {
                        version.revision.as_deref().is_none_or(|revision| {
                            self.current.as_ref().is_some_and(|current| {
                                self.body(version, revision)
                                    .is_some_and(|old| current.covers(old))
                            })
                        })
                    });
            if can_resume {
                previous.epoch
            } else {
                previous.epoch.saturating_add(1)
            }
        });
        Some(ProjectRuleVersion {
            epoch,
            revision: self.current.as_ref().map(|body| body.revision.clone()),
            projection_scope: self.scope.clone(),
        })
    }

    pub(super) fn messages(
        &self,
        history: &[HistoryEntry],
        latest: Option<&ProjectRuleVersion>,
    ) -> BTreeMap<usize, ProjectRuleMessage> {
        let Some(latest) = latest else {
            return BTreeMap::new();
        };
        history
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                let version = rule_version(entry)?;
                if version.epoch != latest.epoch || version.projection_scope != latest.projection_scope {
                    return None;
                }
                if let Some(revision) = &version.revision {
                    self.body(version, revision).map(|body| (index, body.message.clone()))
                } else {
                    Some((index, ProjectRuleMessage::new(
                        "Project guidance withdrawn. No earlier AGENTS.md guidance in this request remains current.",
                    )))
                }
            })
            .collect()
    }

    /// A supplied history is the one-shot compaction input or the retained
    /// slice for a new budget. Never use its old guidance bodies.
    pub(super) fn append_current(
        &self,
        history: &mut Vec<HistoryEntry>,
        version: Option<&ProjectRuleVersion>,
    ) -> BTreeMap<usize, ProjectRuleMessage> {
        let Some(version) = version else {
            return BTreeMap::new();
        };
        let index = history.len();
        history.push(HistoryEntry::WorldState(
            crate::world_state::WorldStateSnapshot {
                project_rules: Some(version.clone()),
                ..Default::default()
            }
            .full_update(),
        ));
        self.messages(&history[index..], Some(version))
            .remove(&0)
            .map(|message| BTreeMap::from([(index, message)]))
            .unwrap_or_default()
    }

    pub(super) fn install(&mut self, version: Option<&ProjectRuleVersion>, compacted: bool) {
        let epoch = version.map(|version| version.epoch);
        let scope = version.and_then(|version| version.projection_scope.clone());
        if compacted || self.accepted_epoch != epoch || self.accepted_scope != scope {
            self.accepted.clear();
        }
        self.accepted_epoch = epoch;
        self.accepted_scope = scope;
        self.invalidate_unknown_route = false;
        if let (Some(version), Some(body)) = (version, self.current.as_ref())
            && version.revision.as_ref() == Some(&body.revision)
        {
            self.accepted
                .entry(body.revision.clone())
                .or_insert_with(|| body.clone());
        }
    }
}

fn rule_version(entry: &HistoryEntry) -> Option<&ProjectRuleVersion> {
    match entry {
        HistoryEntry::WorldState(update) if update.project_rules_changed => {
            update.snapshot.project_rules.as_ref()
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_instructions::{InstructionDocument, InstructionScope};
    use crate::world_state::WorldStateSnapshot;

    fn sample(content: &str) -> InstructionSnapshot {
        InstructionSnapshot {
            documents: vec![InstructionDocument {
                source: "/fixture/AGENTS.md".into(),
                scope: InstructionScope::Directory("/fixture".into()),
                content: content.into(),
                truncated: false,
            }],
            discovery: Default::default(),
        }
    }

    fn add(history: &mut Vec<HistoryEntry>, version: ProjectRuleVersion) {
        history.push(HistoryEntry::WorldState(
            WorldStateSnapshot {
                project_rules: Some(version),
                ..Default::default()
            }
            .full_update(),
        ));
    }

    #[test]
    fn preparing_a_nonadmitted_route_cannot_replace_accepted_rule_bodies() {
        let mut state = ProjectRuleState::default();
        let a = sample("current first rule");
        let b = sample("current second rule");
        let provenance = [InstructionProvenance {
            logical: "/fixture/AGENTS.md".into(),
            target: "/fixture/AGENTS.md".into(),
        }];
        let mut history = Vec::new();
        let primary = Some("a".repeat(64));
        state.prepare(Some(&a), &provenance, primary.clone(), false);
        let first = state.version_for(&history).unwrap();
        state.install(Some(&first), false);
        add(&mut history, first);
        state.prepare(Some(&b), &provenance, primary.clone(), false);
        let second = state.version_for(&history).unwrap();
        assert_eq!(second.epoch, 1);
        state.install(Some(&second), false);
        add(&mut history, second.clone());

        state.prepare(Some(&b), &provenance, Some("b".repeat(64)), true);
        let rejected = state.version_for(&history).unwrap();
        assert_eq!(rejected.epoch, 2);
        assert!(state.messages(&history, Some(&rejected)).is_empty());
        // No store acceptance and no installation occurred.
        state.prepare(Some(&b), &provenance, primary, true);
        assert_eq!(state.version_for(&history).as_ref(), Some(&second));
        assert_eq!(state.messages(&history, Some(&second)).len(), 2);
    }
}
