//! Bundled, offline starting choices for native Google text/tool conversations.
//! See docs/capabilities/evidence/gemini-native.md for versioned sources and
//! maintenance. These are not discovery, entitlements or a manual-ID allowlist.

use crate::app_config::{
    Authentication, BudgetMode, ModelSettings, ProfileSettings, ServiceBackend, ServiceSettings,
};

struct Reference {
    id: &'static str,
    label: &'static str,
    developer_doc: Option<&'static str>,
    vertex_doc: Option<&'static str>,
    vertex_locations: &'static [&'static str],
}

pub(crate) const REVIEWED: &str = "2026-12-05";
// Checked 2026-12-05 for native text and function calls in Google GenerateContent.
const MODELS: &[Reference] = &[
    Reference {
        id: "gemini-3.8-flash",
        label: "Gemini 3.8 Flash",
        developer_doc: Some("https://aistudio.google.com/docs/models/gemini-3.8-flash"),
        vertex_doc: Some(
            "https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/3-8-flash",
        ),
        vertex_locations: &[
            "global",
            "us",
            "eu",
            "northamerica-northeast1",
            "asia-northeast1",
        ],
    },
    Reference {
        id: "gemini-3.6-flash",
        label: "Gemini 3.6 Flash",
        developer_doc: Some("https://aistudio.google.com/docs/models/gemini-3.6-flash"),
        // Vertex 3.6 blocks new/inactive projects. Developer still supports it.
        vertex_doc: None,
        vertex_locations: &[],
    },
    Reference {
        id: "gemini-3.5-flash",
        label: "Gemini 3.5 Flash",
        // Developer deprecated 3.5 and aliases it to 3.6. Vertex has not.
        developer_doc: None,
        vertex_doc: Some(
            "https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/3-5-flash",
        ),
        vertex_locations: &[
            "global",
            "us",
            "eu",
            "northamerica-northeast1",
            "europe-west2",
            "europe-west3",
            "asia-northeast1",
            "asia-south1",
            "asia-southeast1",
            "australia-southeast1",
        ],
    },
    Reference {
        id: "gemini-3.5-flash-lite",
        label: "Gemini 3.5 Flash-Lite",
        developer_doc: Some("https://aistudio.google.com/docs/models/gemini-3.5-flash-lite"),
        vertex_doc: Some(
            "https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/3-5-flash-lite",
        ),
        vertex_locations: &["global", "us", "eu", "asia-south1"],
    },
];

impl Reference {
    fn source(&self, service: &ServiceSettings) -> Option<&'static str> {
        match (&service.backend, &service.auth) {
            (
                ServiceBackend::GeminiDeveloper,
                Authentication::LocalCredential { .. } | Authentication::BearerEnv { .. },
            ) => self.developer_doc,
            (
                ServiceBackend::GoogleVertex,
                Authentication::LocalCredential { .. } | Authentication::BearerEnv { .. },
            ) if service.vertex.is_none() => self.vertex_doc, // Global publisher route.
            (ServiceBackend::GoogleVertex, Authentication::GoogleAdc) => service
                .vertex
                .as_ref()
                .filter(|route| self.vertex_locations.contains(&route.location.as_str()))
                .and(self.vertex_doc),
            _ => None,
        }
    }
}

const CONTEXT: u64 = 1_048_576;
const MAX_OUTPUT: u64 = 65_536;

pub(crate) fn capacity(service: &ServiceSettings, id: &str) -> Option<(u64, u64, &'static str)> {
    // Both sources document the same limits for this set. Developer's
    // inputTokenLimit is used conservatively as the local context window.
    let model = MODELS.iter().find(|model| model.id == id)?;
    Some((CONTEXT, MAX_OUTPUT, model.source(service)?))
}

const PREFIX: &str = "google-ref-";

pub(crate) fn rank(profile_id: &str, model_id: &str) -> Option<usize> {
    reference_id(profile_id)
        .then(|| MODELS.iter().position(|model| model.id == model_id))
        .flatten()
}

pub(crate) fn reference_id(id: &str) -> bool {
    id.starts_with(PREFIX)
}

pub(crate) fn expand(models: &mut ModelSettings) {
    for (service_id, service) in &models.services {
        if !service.backend.is_google() {
            continue;
        }
        for model in MODELS {
            if model.source(service).is_none()
                || models
                    .profiles
                    .values()
                    .any(|profile| profile.service == *service_id && profile.model == *model.id)
            {
                continue;
            }
            let hash = ring::digest::digest(
                &ring::digest::SHA256,
                format!("{service_id}\0{}", model.id).as_bytes(),
            );
            let key = format!(
                "{PREFIX}{}",
                hash.as_ref()[..16]
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>(),
            );
            let output = 8192.min(MAX_OUTPUT);
            // A manual profile, even if hidden, always wins. A bundled choice
            // resolves through the same auth and generation path as a manual ID.
            models
                .profiles
                .entry(key)
                .or_insert_with(|| ProfileSettings {
                    visible: true,
                    display_name: Some(model.label.into()),
                    service: service_id.clone(),
                    model: model.id.into(),
                    protocol: "gemini_generate_content".into(),
                    reasoning: codebase_agent::ReasoningPolicy::ServiceDefault,
                    responses_reasoning_levels: Vec::new(),
                    context_mode: BudgetMode::Manual,
                    compact_threshold_mode: BudgetMode::Manual,
                    automatic_context_scope: None,
                    automatic_context_origin: Default::default(),
                    context_window_tokens: CONTEXT,
                    max_output_tokens: output,
                    output_reserve_tokens: output,
                    compact_threshold_tokens: (CONTEXT - output) * 4 / 5,
                    connect_timeout_seconds: 15,
                    read_timeout_seconds: 300,
                    wait_notice_seconds: 30,
                    request_deadline_seconds: 300,
                });
        }
    }
}

/// Retain each service's and every explicit profile's position. Replace only
/// the bundled slots of one service with the same choices in reference order.
pub(crate) fn ordered_profiles(models: &ModelSettings) -> Vec<(&String, &ProfileSettings)> {
    let mut rows = models.profiles.iter().collect::<Vec<_>>();
    let mut slots = std::collections::BTreeMap::<&str, Vec<(usize, usize)>>::new();
    for (index, (id, profile)) in rows.iter().enumerate() {
        if let Some(rank) = rank(id, &profile.model) {
            slots
                .entry(&profile.service)
                .or_default()
                .push((index, rank));
        }
    }
    for positions in slots.values() {
        let mut ordered = positions
            .iter()
            .map(|&(index, rank)| (rank, rows[index]))
            .collect::<Vec<_>>();
        ordered.sort_by_key(|&(rank, _)| rank);
        for ((index, _), (_, row)) in positions.iter().zip(ordered) {
            rows[*index] = row;
        }
    }
    rows
}
