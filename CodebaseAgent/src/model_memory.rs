//! Rebuildable access memory. Persistent scopes contain salted digests, never authentication.
use crate::app_config::ResolvedModel;
use crate::model_catalog::{CatalogModel, CatalogScope};
use codebase_agent::{ModelAuth, ReasoningPolicy};
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModelMemory {
    version: u8,
    salt: Vec<u8>,
    pub preferences: BTreeMap<String, Preference>,
    #[serde(skip)]
    pub catalogs: BTreeMap<String, Catalog>,
    #[serde(default)]
    pub last_selection: Option<LastSelection>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LastSelection {
    pub profile: String,
    pub scope: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Preference {
    pub scope: String,
    pub policy: ReasoningPolicy,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Catalog {
    pub scope: String,
    pub models: Vec<CatalogModel>,
    #[serde(default)]
    pub updated_at_unix_seconds: Option<u64>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelCache {
    version: u8,
    catalogs: BTreeMap<String, Catalog>,
}
impl ModelMemory {
    pub fn unavailable() -> Self {
        Self {
            version: 1,
            salt: Vec::new(),
            preferences: BTreeMap::new(),
            catalogs: BTreeMap::new(),
            last_selection: None,
        }
    }
    pub fn empty() -> Result<Self, String> {
        let mut salt = vec![0; 32];
        SystemRandom::new()
            .fill(&mut salt)
            .map_err(|_| "模型记忆安全作用域初始化失败")?;
        Ok(Self {
            version: 1,
            salt,
            preferences: BTreeMap::new(),
            catalogs: BTreeMap::new(),
            last_selection: None,
        })
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let memory: Self = serde_json::from_slice(bytes)
            .map_err(|_| "模型记忆缓存损坏；忽略并等待成功操作重建")?;
        if memory.version != 1 || memory.salt.len() != 32 || memory.preferences.len() > 10000 {
            return Err("模型记忆缓存版本或范围无效；未采用".to_owned());
        }
        Ok(memory)
    }
    pub fn restore_cache(&mut self, bytes: &[u8]) -> Result<(), String> {
        let cache: ModelCache =
            serde_json::from_slice(bytes).map_err(|_| "model catalog cache is invalid")?;
        if cache.version != 1 || cache.catalogs.len() > 10000 {
            return Err("model catalog cache version or size is invalid".to_owned());
        }
        for catalog in cache.catalogs.values() {
            if catalog.models.len() > 10000
                || catalog.models.iter().any(|model| {
                    model.id.trim().is_empty()
                        || model.id.chars().any(char::is_control)
                        || model.issues.len() > crate::model_catalog::MAX_FIELD_ISSUES
                        || model.issues.iter().enumerate().any(|(index, issue)| {
                            model.issues[..index].contains(issue)
                                || (issue.kind
                                    == crate::model_catalog::FieldIssueKind::InsufficientCapacity
                                    && issue.field != crate::model_catalog::CatalogField::Context)
                                || (issue.kind
                                    == crate::model_catalog::FieldIssueKind::Unverifiable
                                    && issue.field
                                        != crate::model_catalog::CatalogField::EffortDefault)
                                || issue.kind
                                    == crate::model_catalog::FieldIssueKind::ReferenceDifference
                        })
                        || model.context == Some(0)
                        || model.output == Some(0)
                })
            {
                return Err("模型目录缓存数据无效；未采用".to_owned());
            }
        }
        self.catalogs = cache.catalogs;
        Ok(())
    }
    pub fn encode_cache(&self) -> Result<Vec<u8>, String> {
        #[derive(Serialize)]
        struct Cache<'a> {
            version: u8,
            catalogs: &'a BTreeMap<String, Catalog>,
        }
        serde_json::to_vec(&Cache {
            version: 1,
            catalogs: &self.catalogs,
        })
        .map_err(|_| "cannot encode model catalog cache".to_owned())
    }
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        if self.salt.len() != 32 {
            return Err("模型记忆安全作用域不可用，未保存".to_owned());
        }
        serde_json::to_vec(self).map_err(|_| "模型记忆无法编码".to_owned())
    }
    pub fn catalog_scope(&self, source: &Path, service: &str, scope: &CatalogScope) -> String {
        let mut context = digest::Context::new(&digest::SHA256);
        for bytes in [
            &self.salt[..],
            b"codebase-agent-model-memory-v1",
            source.to_string_lossy().as_bytes(),
            service.as_bytes(),
            serde_json::to_string(&scope.backend).unwrap().as_bytes(),
            scope.endpoint.as_bytes(),
            serde_json::to_string(&scope.auth_source)
                .unwrap()
                .as_bytes(),
        ] {
            context.update(&(bytes.len() as u64).to_le_bytes());
            context.update(bytes);
        }
        match &scope.auth {
            ModelAuth::None => context.update(b"none"),
            ModelAuth::Bearer(key) => {
                context.update(b"bearer");
                context.update(key.as_bytes());
            }
        }
        context
            .finish()
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
    pub fn preference_scope(
        &self,
        source: &Path,
        model: &ResolvedModel,
        auth: &ModelAuth,
        configured_policy: &ReasoningPolicy,
    ) -> String {
        let (service, protocol) = model.access_settings();
        let catalog = CatalogScope {
            backend: model.backend(),
            endpoint: model.endpoint().to_owned(),
            auth_source: service.auth.clone(),
            auth: auth.clone(),
            accounts_root: None,
        };
        let scope = self.catalog_scope(source, &model.service_id, &catalog);
        let identity = serde_json::json!([
            scope,
            model.profile_name,
            model.model,
            match protocol {
                codebase_agent::ModelProtocol::ChatCompletions => "chat_completions",
                codebase_agent::ModelProtocol::Responses => "responses",
            },
            service.reasoning,
            configured_policy
        ]);
        digest::digest(&digest::SHA256, identity.to_string().as_bytes())
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}
#[cfg(test)]
mod field_issue_tests {
    use super::*;
    #[test]
    fn issues_survive_round_trip_and_cache_rejects_unbounded_or_duplicate_issues() {
        use crate::model_catalog::{CatalogField, FieldIssue, FieldIssueKind, MAX_FIELD_ISSUES};
        let mut memory = ModelMemory::empty().unwrap();
        memory.preferences.insert(
            "p".to_owned(),
            Preference {
                scope: "scope".to_owned(),
                policy: ReasoningPolicy::Off,
            },
        );
        memory.last_selection = Some(LastSelection {
            profile: "p".to_owned(),
            scope: "scope".to_owned(),
        });
        memory.catalogs.insert(
            "s".to_owned(),
            Catalog {
                scope: "scope".to_owned(),
                updated_at_unix_seconds: Some(123),
                models: crate::model_catalog::parse(
                    &serde_json::json!({"data":[{"id":"m","context_window":false}]}),
                )
                .unwrap(),
            },
        );
        let mut decoded = ModelMemory::decode(&memory.encode().unwrap()).unwrap();
        decoded
            .restore_cache(&memory.encode_cache().unwrap())
            .unwrap();
        assert_eq!(
            decoded.catalogs["s"].models[0].issues,
            [FieldIssue {
                field: CatalogField::Context,
                kind: FieldIssueKind::Invalid
            }]
        );
        assert_eq!(decoded.catalogs["s"].updated_at_unix_seconds, Some(123));
        assert_eq!(decoded.preferences.len(), 1);
        assert_eq!(decoded.last_selection.as_ref().unwrap().profile, "p");
        let original: serde_json::Value =
            serde_json::from_slice(&memory.encode_cache().unwrap()).unwrap();
        for count in [2, MAX_FIELD_ISSUES + 1] {
            let mut corrupt = original.clone();
            corrupt["catalogs"]["s"]["models"][0]["issues"] = serde_json::json!(vec![
                FieldIssue {
                    field: CatalogField::Context,
                    kind: FieldIssueKind::Invalid
                };
                count
            ]);
            assert!(
                decoded
                    .restore_cache(&serde_json::to_vec(&corrupt).unwrap())
                    .is_err()
            );
        }
    }
}
