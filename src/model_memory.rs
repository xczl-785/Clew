//! Rebuildable access memory. Persistent scopes contain salted digests, never authentication.
use crate::app_config::ResolvedModel;
use crate::model_catalog::{CatalogModel, CatalogScope};
use clew::{ModelAuth, ReasoningPolicy};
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
    pub(crate) fn matches_catalog_scope_owner(&self, other: &Self) -> bool {
        self.salt == other.salt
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
    #[cfg(test)]
    pub(crate) fn image_input_for(
        &self,
        source: &Path,
        model: &ResolvedModel,
        credentials: &impl crate::credentials::CredentialStore,
    ) -> Option<clew::ImageInputFormats> {
        let (service, _) = model.access_settings();
        let mut scope = CatalogScope::of(service, credentials).ok()?;
        scope.protocol = model.catalog_protocol();
        self.catalog_model_for_scope(source, model, &scope)?
            .metadata
            .image_input
    }

    pub(crate) fn catalog_model_for_scope(
        &self,
        source: &Path,
        model: &ResolvedModel,
        scope: &CatalogScope,
    ) -> Option<&CatalogModel> {
        let record = self.catalogs.get(&model.service_id)?;
        if record.scope != self.catalog_scope(source, &model.service_id, scope) {
            return None;
        }
        let mut matches = record.models.iter().filter(|entry| entry.id == model.model);
        let selected = matches.next()?;
        matches.next().is_none().then_some(selected)
    }

    pub fn catalog_scope(&self, source: &Path, service: &str, scope: &CatalogScope) -> String {
        let mut context = digest::Context::new(&digest::SHA256);
        for bytes in [
            &self.salt[..],
            b"clew-model-memory-v1",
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
        if let Some(protocol) = scope.protocol {
            let value = protocol.as_str();
            context.update(&(value.len() as u64).to_le_bytes());
            context.update(value.as_bytes());
        }
        if let Some((route, source)) = &scope.vertex {
            for value in [&route.project, &route.location, source] {
                context.update(&(value.len() as u64).to_le_bytes());
                context.update(value.as_bytes());
            }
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
            vertex: None,
            protocol: model.catalog_protocol(),
        };
        let scope = self.catalog_scope(source, &model.service_id, &catalog);
        let mut identity = serde_json::json!([
            scope,
            model.profile_name,
            model.model,
            protocol.as_str(),
            service.reasoning,
            configured_policy
        ]);
        if let Some(vertex) = &service.vertex {
            identity
                .as_array_mut()
                .expect("identity array")
                .push(serde_json::json!([vertex.project, vertex.location]));
        }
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

#[cfg(test)]
mod image_capability_tests {
    use super::*;
    use crate::{app_config::AppConfig, config_store::ConfigStore, model_runtime::ModelSnapshot};
    use clew::Model;
    use serde_json::json;
    struct Key(&'static str);
    impl crate::credentials::CredentialStore for Key {
        fn read(&self, _: &str) -> Result<Option<String>, String> {
            Ok(Some(self.0.into()))
        }
        fn create(&self, _: &str) -> Result<String, String> {
            panic!("read-only")
        }
        fn delete(&self, _: &str) -> Result<(), String> {
            panic!("read-only")
        }
    }
    #[test]
    fn custom_catalog_only_vision_alias_opens_cold_composer_and_prepared_adapter() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let document = json!({"models":{"default_profile":"p","services":{"s":{
            "backend":"custom","base_url":"http://127.0.0.1:8123/v1/","auth":{"type":"none"}}},
            "profiles":{"p":{"service":"s","model":"vision-alias","protocol":"responses",
              "context_window_tokens":65536,"max_output_tokens":1024,
              "output_reserve_tokens":1024,"compact_threshold_tokens":49152}}}});
        std::fs::write(&path, document.to_string()).unwrap();
        let model = AppConfig::parse_text(&document.to_string())
            .unwrap()
            .resolve_model(Some("p"))
            .unwrap()
            .with_config_source(&path);
        let cold = || crate::model_management::desktop_working_model(&model);
        assert!(cold().get("userImagesPending").is_none());
        let scope = CatalogScope::of(model.access_settings().0, &Key("unused")).unwrap();
        let mut memory = ModelMemory::empty().unwrap();
        memory.catalogs.insert("s".into(), Catalog {
            scope: memory.catalog_scope(&path, "s", &scope),
            updated_at_unix_seconds: Some(123),
            models: crate::model_catalog::parse_custom(
                &json!({"data":[{"id":"vision-alias","architecture":{"input_modalities":["text","image"]}}]})
            ).unwrap(),
        });
        let store = ConfigStore::new(&path, None).unwrap();
        let base = store.load().unwrap();
        store
            .save_model_state(&base, None, &memory.encode().unwrap())
            .unwrap();
        store
            .save_model_cache(&base, None, &memory.encode_cache().unwrap())
            .unwrap();
        assert_eq!(cold()["userImagesPending"], true);
        let prepared = ModelSnapshot::prepare_with_credentials(model, &Key("unused")).unwrap();
        assert_eq!(
            crate::model_management::desktop_working_model(&prepared.model)["userImages"],
            true,
        );
        assert!(prepared.config.supports_user_images());

        for (field, replacement) in [
            (
                "/models/services/s/base_url",
                json!("http://127.0.0.1:8124/v1/"),
            ),
            ("/models/profiles/p/image_input", json!("disabled")),
        ] {
            let mut changed = document.clone();
            if let Some(value) = changed.pointer_mut(field) {
                *value = replacement;
            } else {
                changed["models"]["profiles"]["p"]["image_input"] = replacement;
            }
            let changed = AppConfig::parse_text(&changed.to_string())
                .unwrap()
                .resolve_model(Some("p"))
                .unwrap()
                .with_config_source(&path);
            assert!(!changed.allows_user_images());
            assert!(
                !ModelSnapshot::prepare_with_credentials(changed, &Key("unused"))
                    .unwrap()
                    .config
                    .supports_user_images()
            );
        }
    }

    #[test]
    fn image_facts_share_exact_scope_and_one_frozen_runtime_projection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let document = json!({"models":{"default_profile":"p","services":{"s":{
            "backend":"openai_sdk", "auth":{"type":"local_credential","reference":"fixture"}}},
            "profiles":{"p":{"service":"s","model":"gpt-4.1","protocol":"responses", "context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":49152}}}});
        std::fs::write(&path, document.to_string()).unwrap();
        let settings = AppConfig::parse_text(&document.to_string()).unwrap();
        let model = settings
            .resolve_model(Some("p"))
            .unwrap()
            .with_config_source(&path);
        // A cold projection without an accepted catalog uses bundled facts.
        let pending = crate::model_management::desktop_working_model(&model);
        assert_eq!(pending["userImagesPending"], true);
        assert_ne!(pending["userImages"], true);
        let keys = Key("synthetic-never-sent");
        let scope = CatalogScope::of(model.access_settings().0, &keys).unwrap();
        let mut memory = ModelMemory::empty().unwrap();
        memory.catalogs.insert(
            "s".into(),
            Catalog {
                scope: memory.catalog_scope(&path, "s", &scope),
                updated_at_unix_seconds: Some(123),
                models: crate::model_catalog::parse(
                    &json!({"data":[{"id":"gpt-4.1","input_modalities":["text"]}]}),
                )
                .unwrap(),
            },
        );
        let denied = clew::ImageInputFormats::default();
        assert_eq!(memory.image_input_for(&path, &model, &keys), Some(denied));
        assert_eq!(memory.image_input_for(&path, &model, &Key("rotated")), None);
        assert_eq!(
            memory.image_input_for(&dir.path().join("other.json"), &model, &keys),
            None
        );
        let mut other_service = model.clone();
        other_service.service_id = "other".into();
        assert_eq!(memory.image_input_for(&path, &other_service, &keys), None);
        let mut proxy = document.clone();
        proxy["models"]["services"]["s"]["base_url"] = json!("https://proxy.example/v1");
        let proxy = AppConfig::parse_text(&proxy.to_string())
            .unwrap()
            .resolve_model(Some("p"))
            .unwrap();
        assert_eq!(memory.image_input_for(&path, &proxy, &keys), None);
        let store = ConfigStore::new(&path, None).unwrap();
        let base = store.load().unwrap();
        store
            .save_model_state(&base, None, &memory.encode().unwrap())
            .unwrap();
        let original_cache = memory.encode_cache().unwrap();
        store
            .save_model_cache(&base, None, &original_cache)
            .unwrap();
        assert!(!model.allows_user_images_with_credentials(&keys));
        assert!(model.allows_user_images_with_credentials(&Key("rotated")));
        struct CountKey(std::cell::Cell<usize>);
        impl crate::credentials::CredentialStore for CountKey {
            fn read(&self, _: &str) -> Result<Option<String>, String> {
                self.0.set(self.0.get() + 1);
                Ok(Some("synthetic-never-sent".into()))
            }
            fn create(&self, _: &str) -> Result<String, String> {
                unreachable!()
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                unreachable!()
            }
        }
        let one_key = CountKey(std::cell::Cell::new(0));
        let snapshot = ModelSnapshot::prepare_with_credentials(model.clone(), &one_key).unwrap();
        assert_eq!(
            one_key.0.get(),
            1,
            "same existing auth resolution feeds transport and catalog scope"
        );
        let projection = crate::model_management::desktop_working_model(&snapshot.model);
        assert_ne!(projection["userImages"], true);
        assert!(!snapshot.config.supports_user_images());
        assert!(!snapshot.config.supports_tool_images());
        assert!(!clew::ProductionModel::new(snapshot.config.clone()).supports_tool_images());
        // The last successful scoped declaration stays authoritative without a new fetch.
        let restored = store.desktop_model_memory().unwrap();
        assert_eq!(restored.catalogs["s"].updated_at_unix_seconds, Some(123));
        assert_eq!(restored.image_input_for(&path, &model, &keys), Some(denied));
        // Missing metadata (including old cache) uses the shipped provider facts.
        memory.catalogs.get_mut("s").unwrap().models[0]
            .metadata
            .image_input = None;
        store
            .save_model_cache(
                &base,
                Some(&original_cache),
                &memory.encode_cache().unwrap(),
            )
            .unwrap();
        assert!(model.allows_user_images_with_credentials(&keys));
        let next = ModelSnapshot::prepare_with_credentials(model, &keys).unwrap();
        assert!(next.config.supports_user_images() && next.config.supports_tool_images());
        assert_eq!(
            crate::model_management::desktop_working_model(&next.model)["userImages"],
            true
        );
        assert!(
            !snapshot.config.supports_user_images(),
            "previous prepared turn stays frozen"
        );
    }
}
