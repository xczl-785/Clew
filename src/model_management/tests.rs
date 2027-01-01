#[test]
fn google_service_form_can_save_outside_the_tui_without_network_or_probe() {
    let fixture = Fixture::new(Some("{}"));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    let service = ServiceSettings {
        additional_tools: false,
        display_name: Some("Gemini".into()),
        visible: true,
        backend: crate::app_config::ServiceBackend::GeminiDeveloper,
        base_url: String::new(),
        auth: Authentication::LocalCredential {
            reference: "pending".into(),
        },
        extra_body: serde_json::json!({}),
        reasoning: None,
        vertex: None,
    };
    manager
        .execute_with_credentials(
            Command::SaveProvider(Box::new(ProviderEdit {
                service: ServiceEdit {
                    expected_version: manager.snapshot.version(),
                    id: None,
                    service,
                    secret: Some("fixture-only".into()),
                    confirm_shared: false,
                },
                model: None,
            })),
            &credentials,
        )
        .unwrap();
    assert!(manager.catalog_job.is_none() && manager.background_catalogs.is_empty());
    assert!(manager.draft_probe.is_none());
    let doc = manager.document().unwrap();
    assert_eq!(doc.models.services.len(), 1);
    assert!(doc.models.profiles.is_empty());
    assert!(doc.models.default_profile.is_none());
    assert_eq!(credentials.0.borrow().len(), 1);
    let service_id = doc.models.services.keys().next().unwrap().clone();
    let mut wrong_provider = doc.models.services[&service_id].clone();
    wrong_provider.backend = crate::app_config::ServiceBackend::OpenaiSdk;
    assert!(
        manager
            .execute_with_credentials(
                Command::SaveProvider(Box::new(ProviderEdit {
                    service: ServiceEdit {
                        expected_version: manager.snapshot.version(),
                        id: Some(service_id.clone()),
                        service: wrong_provider,
                        secret: None,
                        confirm_shared: true
                    },
                    model: None
                })),
                &credentials
            )
            .is_err()
    );
    assert!(
        manager.document().unwrap().models.services[&service_id].backend
            == crate::app_config::ServiceBackend::GeminiDeveloper
    );
    let template: ConfigFile =
        serde_json::from_str(include_str!("../../config.example.json")).unwrap();
    let mut profile = template.models.profiles["strata"].clone();
    profile.service = service_id.clone();
    profile.model = "gemini-3.8-flash".into();
    profile.protocol = "gemini_generate_content".into();
    profile.reasoning = clew::ReasoningPolicy::ServiceDefault;
    let form = Command::SaveProvider(Box::new(ProviderEdit {
        service: ServiceEdit {
            expected_version: manager.snapshot.version(),
            id: Some(service_id.clone()),
            service: doc.models.services[&service_id].clone(),
            secret: None,
            confirm_shared: false,
        },
        model: Some((None, profile.clone())),
    }));
    assert!(manager.execute_with_credentials(form, &credentials).is_ok());
    assert!(manager.catalog_job.is_none() && manager.background_catalogs.is_empty());
    assert_eq!(manager.document().unwrap().models.profiles.len(), 1);
    assert!(manager.document().unwrap().models.default_profile.is_none());
    let cold = fixture.management();
    assert_eq!(cold.document().unwrap().models.services.len(), 1);
}
#[test]
fn developer_directory_adds_a_runnable_choice_without_replacing_manual_rows() {
    let fixture = Fixture::new(Some(
        r#"{"models":{"services":{"google":{"backend":"gemini_developer","auth":{"type":"bearer_env","variable":"SYNTHETIC_GEMINI"}}},"default_profile":"chosen","profiles":{"chosen":{"service":"google","model":"gemini-3.8-flash","display_name":"My Flash","visible":false,"protocol":"gemini_generate_content","reasoning":{"mode":"service_default"},"context_window_tokens":64000,"max_output_tokens":4096,"output_reserve_tokens":4096,"compact_threshold_tokens":48000}}}}"#,
    ));
    let mut manager = fixture.management();
    let before = manager.document().unwrap();
    let models = crate::model_catalog::parse(&serde_json::json!({"data":[
        {"id":"gemini-3.8-flash","display_name":"Remote duplicate","context_window_tokens":99999},
        {"id":"future-native-text","display_name":"Discovered model","context_window_tokens":16384}
    ]}))
    .unwrap();
    manager
        .populate_sdk_profiles("google", &models, "fixture-scope")
        .unwrap();
    let after = manager.document().unwrap();
    assert_eq!(after.models.profiles.len(), 2);
    assert_eq!(after.models.default_profile.as_deref(), Some("chosen"));
    assert!(before.models.profiles["chosen"] == after.models.profiles["chosen"]);
    let (id, row) = after
        .models
        .profiles
        .iter()
        .find(|(_, p)| p.model == "future-native-text")
        .unwrap();
    assert_eq!(row.protocol, "gemini_generate_content");
    assert_eq!(row.context_window_tokens, 16384);
    assert_eq!(
        manager.selection(Some(id)).unwrap().unwrap().model,
        "future-native-text"
    );
    let kept = fs::read(&fixture.path).unwrap();
    manager
        .populate_sdk_profiles("google", &[], "fixture-scope")
        .unwrap();
    assert_eq!(fs::read(&fixture.path).unwrap(), kept);
    assert!(manager.current_id.is_none());
}

#[test]
fn vertex_form_and_remembered_choice_stay_local_and_scope_to_project_location() {
    let fixture = Fixture::new(Some("{}"));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    let service = ServiceSettings {
        additional_tools: false,
        display_name: Some("Vertex fixture".into()),
        visible: true,
        backend: crate::app_config::ServiceBackend::GoogleVertex,
        base_url: String::new(),
        auth: Authentication::GoogleAdc,
        extra_body: serde_json::json!({}),
        reasoning: None,
        vertex: Some(crate::app_config::VertexSettings {
            project: "fixture-project".into(),
            location: "global".into(),
        }),
    };
    let template: ConfigFile =
        serde_json::from_str(include_str!("../../config.example.json")).unwrap();
    let mut profile = template.models.profiles["strata"].clone();
    profile.model = "fixture-vertex".into();
    profile.protocol = "gemini_generate_content".into();
    profile.reasoning = clew::ReasoningPolicy::ServiceDefault;
    manager
        .save_model(
            ModelEdit {
                expected_version: manager.snapshot.version(),
                profile_id: None,
                service_id: None,
                service,
                profile,
                secret: None,
                confirm_shared: false,
            },
            &credentials,
        )
        .unwrap();
    assert!(manager.selection(None).unwrap().is_none());
    let mut document = manager.document().unwrap();
    assert!(document.models.default_profile.is_none());
    let (profile_id, profile) = document.models.profiles.iter().next().unwrap();
    let id = profile.service.clone();
    assert!(manager.catalog_job.is_none() && manager.background_catalogs.is_empty());
    assert!(manager.draft_probe.is_none());
    assert!(credentials.0.borrow().is_empty());

    // Model-choice metadata is allowed to restore a previously explicit
    // selection, without preparing a token or claiming request health.
    let model = manager.selection(Some(profile_id)).unwrap().unwrap();
    let auth = preference_auth(&model, &credentials).unwrap();
    assert_eq!(auth, clew::ModelAuth::None);
    let scope =
        manager
            .memory
            .preference_scope(manager.store.path(), &model, &auth, &model.reasoning);
    manager.memory.last_selection = Some(crate::model_memory::LastSelection {
        profile: profile_id.clone(),
        scope,
    });
    manager.persist_memory();
    let mut restarted = fixture.management();
    assert_eq!(
        restarted.selection(None).unwrap().unwrap().profile_name,
        *profile_id
    );
    document
        .models
        .services
        .get_mut(&id)
        .unwrap()
        .vertex
        .as_mut()
        .unwrap()
        .location = "us-central1".into();
    restarted.save_document(&document).unwrap();
    assert!(restarted.selection(None).unwrap().is_none());
}

#[tokio::test]
async fn vertex_key_tui_save_runs_the_common_catalog_job_and_keeps_default() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    let before = manager.document().unwrap().models.default_profile;
    let service: ServiceSettings = serde_json::from_value(serde_json::json!({
        "backend":"google_vertex","auth":{"type":"local_credential","reference":"draft"}
    }))
    .unwrap();
    manager
        .execute_with_credentials(
            Command::SaveProvider(Box::new(ProviderEdit {
                service: ServiceEdit {
                    expected_version: manager.snapshot.version(),
                    id: None,
                    service,
                    secret: Some("fake-tui-key".into()),
                    confirm_shared: false,
                },
                model: None,
            })),
            &credentials,
        )
        .unwrap();
    assert_eq!(manager.background_catalogs.len(), 1);
    let job = &mut manager.background_catalogs[0];
    let id = job.service.clone();
    // This test covers the save → queued job → persisted profiles path.
    // Public catalog HTTP/parsing is tested separately, not against live latency here.
    std::mem::replace(&mut job.cancellation, TurnCancellation::new()).cancel();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    job.receiver = receiver;
    let models = crate::model_catalog::parse(&serde_json::json!({"data":[
        {"id":"gemini-2.5-pro"},
        {"id":"gemini-2.5-flash"},
        {"id":"gemini-2.5-flash-lite"},
        {"id":"gemini-3-pro-preview"}
    ]}))
    .unwrap();
    assert!(sender.send(Ok(models)).is_ok());
    assert!(manager.collect_catalog_with_credentials(&credentials));
    let view = manager.view_with_credentials(&credentials);
    assert!(
        view.rows
            .iter()
            .filter(|row| row.service_id == id && row.visible)
            .count()
            > 3
    );
    assert_eq!(manager.document().unwrap().models.default_profile, before);
    let reloaded = fixture.management();
    assert!(
        reloaded.document().unwrap().models.profiles == manager.document().unwrap().models.profiles
    );
    assert!(
        reloaded.memory.catalogs[&id]
            .updated_at_unix_seconds
            .is_some()
    );
}

#[test]
fn vertex_adc_region_change_rejects_late_result_without_mutating_saved_profiles() {
    let fixture = Fixture::new(Some(
        r#"{"models":{"services":{"adc":{"backend":"google_vertex","auth":{"type":"google_adc"},"vertex":{"project":"fixture-project","location":"global"}}}}}"#,
    ));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    let models =
        |id| crate::model_catalog::parse(&serde_json::json!({"data":[{"id":id}]})).unwrap();
    let service = manager.document().unwrap().models.services["adc"].clone();
    let scope = crate::model_catalog::CatalogScope::of(&service, &credentials).unwrap();
    let scope_id = manager
        .memory
        .catalog_scope(manager.store.path(), "adc", &scope);
    manager
        .populate_sdk_profiles("adc", &models("gemini-3.1-pro-preview"), &scope_id)
        .unwrap();
    let mut updated = manager.document().unwrap();
    let id = updated.models.profiles.keys().next().unwrap().clone();
    updated.models.default_profile = Some(id.clone());
    manager.save_document(&updated).unwrap();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    manager.catalog_job = Some(CatalogJob {
        span: tracing::Span::current(),
        populate: true,
        service: "adc".into(),
        version: manager.snapshot.version(),
        scope,
        cancellation: TurnCancellation::new(),
        receiver,
    });
    updated
        .models
        .services
        .get_mut("adc")
        .unwrap()
        .vertex
        .as_mut()
        .unwrap()
        .location = "eu".into();
    manager.save_document(&updated).unwrap();
    assert!(sender.send(Ok(models("late-global-result"))).is_ok());
    assert!(manager.collect_catalog_with_credentials(&credentials));
    assert!(manager.catalog_errors.contains_key("adc"));
    assert!(!manager.memory.catalogs.contains_key("adc"));
    let current = manager.document().unwrap();
    assert_eq!(current.models.profiles.len(), 1);
    assert_eq!(current.models.default_profile.as_ref(), Some(&id));
    assert!(
        manager
            .view_with_credentials(&credentials)
            .rows
            .iter()
            .any(|row| row.id == id && row.visible)
    );
    assert_eq!(manager.selection(None).unwrap().unwrap().profile_name, id);
}

#[test]
fn vertex_key_settings_rotate_only_the_exact_protected_instance() {
    let fixture = Fixture::new(Some("{}"));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    let base = ServiceSettings {
        additional_tools: false,
        display_name: Some("Vertex fixtures".into()),
        visible: true,
        backend: crate::app_config::ServiceBackend::GoogleVertex,
        base_url: String::new(),
        auth: Authentication::LocalCredential {
            reference: "draft".into(),
        },
        extra_body: serde_json::json!({}),
        reasoning: None,
        vertex: None,
    };
    let mut adc = base.clone();
    adc.auth = Authentication::GoogleAdc;
    adc.vertex = Some(crate::app_config::VertexSettings {
        project: "fixture-project".into(),
        location: "global".into(),
    });
    let save = |manager: &mut ModelManagement,
                id,
                service,
                secret: Option<&str>,
                model,
                confirm_shared| {
        manager.execute_with_credentials(
            Command::SaveProvider(Box::new(ProviderEdit {
                service: ServiceEdit {
                    expected_version: manager.snapshot.version(),
                    id,
                    service,
                    secret: secret.map(str::to_owned),
                    confirm_shared,
                },
                model,
            })),
            &credentials,
        )
    };
    let template: ConfigFile =
        serde_json::from_str(include_str!("../../config.example.json")).unwrap();
    let mut profile = template.models.profiles["strata"].clone();
    profile.model = "gemini-fixture".into();
    profile.protocol = "gemini_generate_content".into();
    profile.reasoning = clew::ReasoningPolicy::ServiceDefault;
    save(&mut manager, None, adc.clone(), None, None, false).unwrap();
    manager
        .save_model(
            ModelEdit {
                expected_version: manager.snapshot.version(),
                profile_id: None,
                service_id: None,
                service: base.clone(),
                profile,
                secret: Some("fake-key-old".into()),
                confirm_shared: false,
            },
            &credentials,
        )
        .unwrap();
    let doc = manager.document().unwrap();
    assert!(doc.models.default_profile.is_none());
    let model_id = doc
        .models
        .profiles
        .iter()
        .find(|(_, p)| p.model == "gemini-fixture")
        .unwrap()
        .0
        .clone();
    let id = doc.models.profiles[&model_id].service.clone();
    let adc_id = doc
        .models
        .services
        .keys()
        .find(|k| **k != id)
        .unwrap()
        .clone();
    let old = doc.models.services[&id].clone();
    assert!(matches!(old.auth, Authentication::LocalCredential { .. }));
    assert_eq!(credentials.0.borrow().len(), 1);
    let selected = manager.selection(Some(&model_id)).unwrap().unwrap();
    let first = selected
        .model_config_with_credentials(&credentials)
        .unwrap();
    assert!(!format!("{first:?}").contains("fake-key-old"));
    assert!(
        save(
            &mut manager,
            Some(id.clone()),
            adc.clone(),
            None,
            None,
            true
        )
        .is_err()
    );
    assert!(
        save(
            &mut manager,
            Some(adc_id.clone()),
            base.clone(),
            Some("must-not-write"),
            None,
            true
        )
        .is_err()
    );
    assert!(
        save(
            &mut manager,
            Some(id.clone()),
            old.clone(),
            Some("must-not-write"),
            None,
            false
        )
        .is_err()
    );
    assert_eq!(credentials.0.borrow().len(), 1);
    save(
        &mut manager,
        Some(id.clone()),
        old,
        Some("fake-key-new"),
        None,
        true,
    )
    .unwrap();
    let next_doc = manager.document().unwrap();
    assert!(next_doc.models.services[&adc_id] == adc);
    assert_eq!(next_doc.models.profiles[&model_id].service, id);
    let selected = manager.selection(Some(&model_id)).unwrap().unwrap();
    let next = selected
        .model_config_with_credentials(&credentials)
        .unwrap();
    assert_ne!(next, first);
    let stored = serde_json::to_string(&next_doc).unwrap();
    assert!(!stored.contains("fake-key") && !stored.contains("must-not-write"));
    let Authentication::LocalCredential { reference } = &next_doc.models.services[&id].auth else {
        panic!("protected reference")
    };
    assert_eq!(
        credentials.read(reference).unwrap().as_deref(),
        Some("fake-key-new")
    );
    assert!(
        manager.catalog_job.is_none()
            && manager.background_catalogs.is_empty()
            && manager.draft_probe.is_none()
    );
    manager
        .execute_with_credentials(
            Command::DisconnectService {
                service: id.clone(),
            },
            &credentials,
        )
        .unwrap();
    let after = manager.document().unwrap();
    assert!(!after.models.services.contains_key(&id));
    assert!(!after.models.profiles.contains_key(&model_id));
    assert!(after.models.services[&adc_id] == adc);
}

#[test]
fn local_sdk_detach_removes_only_target_profiles_and_preserves_shared_credential() {
    let mut document: ConfigFile =
        serde_json::from_str(include_str!("../../config.example.json")).unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    service.auth = Authentication::LocalCredential {
        reference: "shared-key".into(),
    };
    let twin = service.clone();
    document.models.services.insert("sdk-twin".into(), twin);
    let mut twin_profile = document.models.profiles["deepseek"].clone();
    twin_profile.service = "sdk-twin".into();
    document
        .models
        .profiles
        .insert("sdk-twin-model".into(), twin_profile);
    let fixture = Fixture::new(Some(&serde_json::to_string(&document).unwrap()));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    credentials
        .0
        .borrow_mut()
        .insert("shared-key".into(), "fixture-only-secret".into());
    let active = manager.resolve("deepseek").unwrap();
    manager.publish_current(Some(&active), true, None);
    manager
        .execute_with_credentials(
            Command::DisconnectService {
                service: "deepseek".into(),
            },
            &credentials,
        )
        .unwrap();
    let saved = manager.document().unwrap();
    assert!(!saved.models.services.contains_key("deepseek"));
    assert!(!saved.models.profiles.contains_key("deepseek"));
    assert!(saved.models.default_profile.is_none());
    assert!(saved.models.services["sdk-twin"].auth == document.models.services["sdk-twin"].auth);
    assert!(saved.models.profiles.contains_key("sdk-twin-model"));
    assert!(credentials.0.borrow().contains_key("shared-key"));
    assert!(manager.can_submit().is_err());
    assert!(
        !manager
            .view_with_credentials(&credentials)
            .rows
            .iter()
            .any(|row| row.id == "deepseek")
    );
    assert!(
        !fixture
            .management()
            .document()
            .unwrap()
            .models
            .services
            .contains_key("deepseek")
    );
    assert!(
        manager
            .current_model
            .as_ref()
            .unwrap()
            .same_runtime_settings(&active)
    );
}

#[test]
fn lifecycle_delete_custom_removes_hidden_profiles_default_and_only_related_memory() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut document = manager.document().unwrap();
    document.models.default_profile = Some("strata".into());
    document
        .models
        .profiles
        .get_mut("strata-responses")
        .unwrap()
        .visible = false;
    manager.save_document(&document).unwrap();
    for id in ["strata", "strata-responses", "deepseek"] {
        manager.memory.preferences.insert(
            id.into(),
            crate::model_memory::Preference {
                scope: id.into(),
                policy: clew::ReasoningPolicy::Off,
            },
        );
    }
    manager.memory.last_selection = Some(crate::model_memory::LastSelection {
        profile: "strata".into(),
        scope: "old".into(),
    });
    manager.persist_memory();
    let salt_before = manager.memory.encode().unwrap();
    manager
        .execute(Command::DisconnectService {
            service: "strata".into(),
        })
        .unwrap();
    let saved = manager.document().unwrap();
    assert!(!saved.models.services.contains_key("strata"));
    assert!(
        saved
            .models
            .profiles
            .keys()
            .all(|id| !id.starts_with("strata"))
    );
    assert!(saved.models.default_profile.is_none());
    assert!(saved.models.services.contains_key("deepseek"));
    assert_eq!(
        manager
            .memory
            .preferences
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["deepseek"]
    );
    assert!(manager.memory.last_selection.is_none());
    let before: serde_json::Value = serde_json::from_slice(&salt_before).unwrap();
    let after: serde_json::Value =
        serde_json::from_slice(&manager.memory.encode().unwrap()).unwrap();
    assert_eq!(before["salt"], after["salt"]);
    let backup: ConfigFile =
        serde_json::from_slice(&fs::read(fixture.path.with_extension("json.bak")).unwrap())
            .unwrap();
    assert!(backup.models.services.contains_key("strata"));
    assert!(
        !fixture
            .management()
            .memory
            .preferences
            .contains_key("strata")
    );
}

#[test]
fn lifecycle_service_visibility_keeps_current_and_default_usable() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    manager.set_current(Some("strata".into()));
    for visible in [false, true] {
        let version = manager.view().version;
        manager
            .execute_at(
                Command::SetServiceVisibility {
                    service: "strata".into(),
                    visible,
                },
                &version,
            )
            .unwrap();
        let view = manager.view();
        assert!(
            view.rows
                .iter()
                .filter(|row| row.service_id == "strata")
                .all(|row| row.visible == visible)
        );
        assert!(
            view.document
                .unwrap()
                .models
                .services
                .contains_key("strata")
        );
        assert!(manager.can_submit().is_ok());
        assert!(manager.resolve("strata").is_ok());
    }
}

#[test]
fn lifecycle_changes_reject_external_conflict_and_invalid_latest_configuration() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    manager.set_current(Some("strata".into()));
    let version = manager.view().version;
    let external = include_str!("../../config.example.json").replace("262144", "262145");
    fs::write(&fixture.path, &external).unwrap();
    let error = manager
        .execute_at(
            Command::DisconnectService {
                service: "strata".into(),
            },
            &version,
        )
        .err()
        .unwrap();
    assert_eq!(error.kind(), ManagementErrorKind::VersionConflict);
    assert_eq!(fs::read_to_string(&fixture.path).unwrap(), external);
    fs::write(&fixture.path, "invalid-json").unwrap();
    manager.poll();
    assert!(manager.can_submit().is_err());
    assert!(
        manager
            .execute(Command::DisconnectService {
                service: "strata".into()
            })
            .is_err()
    );
    assert_eq!(fs::read_to_string(&fixture.path).unwrap(), "invalid-json");
}

#[test]
fn lifecycle_delete_retries_cache_failure_after_state_cleanup() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    for id in ["strata", "deepseek"] {
        manager.memory.preferences.insert(
            id.into(),
            crate::model_memory::Preference {
                scope: id.into(),
                policy: clew::ReasoningPolicy::Off,
            },
        );
        manager.memory.catalogs.insert(
            id.into(),
            crate::model_memory::Catalog {
                scope: id.into(),
                models: Vec::new(),
                updated_at_unix_seconds: None,
            },
        );
    }
    manager.persist_cache();
    let cache = fixture.path.with_file_name("config.json.model-cache.json");
    let bytes = fs::read(&cache).unwrap();
    fs::remove_file(&cache).unwrap();
    fs::create_dir(&cache).unwrap();
    manager
        .execute(Command::DisconnectService {
            service: "strata".into(),
        })
        .unwrap();
    assert!(manager.memory_notice.is_some());
    assert!(manager.pending_memory_cleanup.contains_key("strata"));
    let state = crate::model_memory::ModelMemory::decode(
        &manager.store.load_model_state().unwrap().unwrap(),
    )
    .unwrap();
    assert!(!state.preferences.contains_key("strata"));
    assert!(state.preferences.contains_key("deepseek"));
    fs::remove_dir(&cache).unwrap();
    fs::write(&cache, bytes).unwrap();
    manager.execute(Command::Reload).unwrap();
    assert!(manager.pending_memory_cleanup.is_empty());
    let restarted = fixture.management();
    assert!(!restarted.memory.catalogs.contains_key("strata"));
    assert!(restarted.memory.catalogs.contains_key("deepseek"));
    assert!(restarted.memory.preferences.contains_key("deepseek"));
}
#[test]
fn lifecycle_delete_memory_failure_can_reload_and_preserve_new_unrelated_preferences() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let sidecar = fixture.path.with_file_name("config.json.model-state.json");
    fs::create_dir(&sidecar).unwrap();
    manager
        .execute(Command::DisconnectService {
            service: "strata".into(),
        })
        .unwrap();
    assert!(
        !manager
            .document()
            .unwrap()
            .models
            .services
            .contains_key("strata")
    );
    assert!(manager.view().memory_notice.is_some());
    assert!(manager.pending_memory_cleanup.contains_key("strata"));
    fs::remove_dir(&sidecar).unwrap();
    let mut latest = crate::model_memory::ModelMemory::empty().unwrap();
    for id in ["strata", "deepseek"] {
        latest.preferences.insert(
            id.into(),
            crate::model_memory::Preference {
                scope: id.into(),
                policy: clew::ReasoningPolicy::Off,
            },
        );
    }
    fs::write(&sidecar, latest.encode().unwrap()).unwrap();
    manager.execute(Command::Reload).unwrap();
    assert!(manager.pending_memory_cleanup.is_empty());
    assert!(manager.view().memory_notice.is_none());
    assert!(!manager.memory.preferences.contains_key("strata"));
    assert!(manager.memory.preferences.contains_key("deepseek"));
}

#[test]
fn skill_policy_is_persisted_by_identity_without_changing_other_settings() {
    let fixture = Fixture::new(Some(
        r#"{"tools":{"parallel_limit":3},"skills":{"extra_roots":[]}}"#,
    ));
    let mut manager = fixture.management();
    let identity = fixture.directory.join("method/SKILL.md");
    manager.set_skill_enabled(identity.clone(), false).unwrap();
    manager.set_skill_enabled(identity.clone(), false).unwrap();
    let document: ConfigFile =
        serde_json::from_str(&fs::read_to_string(&fixture.path).unwrap()).unwrap();
    assert_eq!(document.skills.disabled, vec![identity.clone()]);
    assert_eq!(document.tools.parallel_limit, Some(3));
    manager.set_skill_enabled(identity, true).unwrap();
    assert!(
        fixture
            .management()
            .config()
            .unwrap()
            .skills()
            .disabled
            .is_empty()
    );
}
fn test_text(text: impl Into<clew::i18n::Text>) -> String {
    clew::i18n::LocaleSnapshot::new("zh-Hans")
        .unwrap()
        .text(&text.into())
}

#[test]
fn polling_logs_only_configuration_state_changes() {
    use std::sync::{Arc, Mutex};
    #[derive(Clone)]
    struct Capture(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let output = Capture(Arc::new(Mutex::new(Vec::new())));
    let writer = output.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .without_time()
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
        let mut manager = fixture.management();
        output.0.lock().unwrap().clear();
        for _ in 0..10 {
            manager.poll();
        }
        assert!(output.0.lock().unwrap().is_empty());
        std::fs::write(&fixture.path, b"private-invalid-config-content").unwrap();
        for _ in 0..10 {
            manager.poll();
        }
    });
    let text = String::from_utf8(output.0.lock().unwrap().clone()).unwrap();
    assert_eq!(text.matches("configuration_external_change").count(), 1);
    assert!(!text.contains("private-invalid-config-content"));
    assert!(!text.contains("configuration_load_started"));
}
use super::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
#[tokio::test]
async fn siwc_readonly_configuration_blocks_startup_and_both_catalog_paths_without_auxiliary_writes()
 {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut document: ConfigFile =
        serde_json::from_str(include_str!("../../config.example.json")).unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::ChatgptSiwc;
    service.base_url.clear();
    service.auth = Authentication::SiwcAccount {
        registration: "readonly-registration".to_owned(),
    };
    service.extra_body = serde_json::json!({});
    let profile = document.models.profiles.get_mut("deepseek").unwrap();
    profile.protocol = "responses".to_owned();
    profile.reasoning = clew::ReasoningPolicy::ServiceDefault;
    fs::write(&fixture.path, serde_json::to_string(&document).unwrap()).unwrap();
    let store = ConfigStore::new(&fixture.path, Some(&fixture.directory)).unwrap();
    let snapshot = store.load().unwrap();
    let mut manager = ModelManagement::new(store, snapshot);
    let root = crate::siwc_management::accounts_root(&fixture.path);
    assert!(manager.resolve("deepseek").is_err());
    assert!(
        manager
            .resolve_choice(&ModelChoice {
                profile: "deepseek".to_owned(),
                version: manager.snapshot.version(),
                reasoning: clew::ReasoningPolicy::ServiceDefault,
                new_thread: false
            })
            .is_err()
    );
    assert!(
        manager
            .execute(Command::DiscoverService("deepseek".to_owned()))
            .is_err()
    );
    assert!(
        manager
            .start_background_catalog("deepseek", &FakeCredentials::default())
            .is_err()
    );
    assert!(
        manager
            .execute(Command::Siwc(
                crate::siwc_management::AccountCommand::Login(None)
            ))
            .is_err()
    );
    assert!(
        manager
            .execute(Command::Siwc(
                crate::siwc_management::AccountCommand::AcknowledgeUsage
            ))
            .is_err()
    );
    manager.view();
    assert!(!root.exists());
    assert!(!fixture.path.with_extension("json.lock").exists());
    assert!(manager.catalog_job.is_none());
    assert!(manager.background_catalogs.is_empty());
}
#[tokio::test]
async fn siwc_late_login_merges_unrelated_config_changes_without_changing_working_model() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let before = manager.document().unwrap();
    manager.accounts.inject_login_result(
        "late-registration",
        clew::siwc_auth::ConnectionStatus::Ready,
    );
    let mut changed = before.clone();
    changed
        .models
        .services
        .get_mut("deepseek")
        .unwrap()
        .display_name = Some("external edit".to_owned());
    fs::write(&fixture.path, serde_json::to_string(&changed).unwrap()).unwrap();
    manager.poll();
    let after = manager.document().unwrap();
    assert_eq!(
        after.models.services.len(),
        before.models.services.len() + 1
    );
    assert_eq!(
        after.models.services["deepseek"].display_name,
        Some("external edit".into())
    );
    assert_eq!(after.models.default_profile, before.models.default_profile);
    assert!(manager.current_id.is_none());
    assert!(
        after
            .models
            .services
            .values()
            .any(|service| service.backend == crate::app_config::ServiceBackend::ChatgptSiwc)
    );
}

#[tokio::test]
async fn siwc_identity_only_login_binds_independent_connection_without_model_or_default_changes() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let before = manager.document().unwrap();
    manager.accounts.inject_login_result(
        "identity-registration",
        clew::siwc_auth::ConnectionStatus::IdentityOnly,
    );
    manager.collect_accounts();
    let after = manager.document().unwrap();
    assert_eq!(
        after.models.services.len(),
        before.models.services.len() + 1
    );
    assert!(after.models.profiles == before.models.profiles);
    assert_eq!(after.models.default_profile, before.models.default_profile);
    assert!(after.models.services.values().any(|service| service.auth
        == Authentication::SiwcAccount {
            registration: "identity-registration".to_owned()
        }));
    assert!(manager.current_id.is_none());
    assert!(manager.background_catalogs.is_empty());
    assert!(
        clew::i18n::LocaleSnapshot::new("zh-Hans")
            .unwrap()
            .text(&manager.accounts.view().message)
            .contains("未授权")
    );
}

#[test]
fn siwc_unknown_registration_cannot_create_configuration() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let before = fs::read(&fixture.path).unwrap();
    assert!(
        manager
            .execute(Command::Siwc(
                crate::siwc_management::AccountCommand::Select("unknown-registration".to_owned())
            ))
            .is_err()
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
}
#[test]
fn all_insufficient_directory_is_cached_and_reported_without_creating_profiles() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    credentials
        .0
        .borrow_mut()
        .insert("small-key".to_owned(), "fake-small-key".to_owned());
    let mut document = manager.document().unwrap();
    document.models.profiles.clear();
    document.models.default_profile = None;
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    service.base_url.clear();
    service.auth = Authentication::LocalCredential {
        reference: "small-key".to_owned(),
    };
    manager.save_document(&document).unwrap();
    let scope =
        crate::model_catalog::CatalogScope::of(&document.models.services["deepseek"], &credentials)
            .unwrap();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    manager.catalog_job = Some(CatalogJob {
        span: tracing::Span::current(),
        populate: true,
        service: "deepseek".to_owned(),
        version: manager.snapshot.version(),
        scope,
        cancellation: TurnCancellation::new(),
        receiver,
    });
    sender.send(crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"small-one","context_window":1},{"id":"small-two","context_window":1}]})).map_err(Into::into)).ok();
    assert!(manager.collect_catalog_with_credentials(&credentials));
    assert!(manager.document().unwrap().models.profiles.is_empty());
    assert_eq!(manager.memory.catalogs["deepseek"].models.len(), 2);
    assert_eq!(
        manager.view_with_credentials(&credentials).catalogs["deepseek"].insufficient_models,
        2
    );
    credentials
        .0
        .borrow_mut()
        .insert("small-key".to_owned(), "fake-rotated".to_owned());
    assert_eq!(
        manager.view_with_credentials(&credentials).catalogs["deepseek"].insufficient_models,
        0
    );
}
#[test]
fn partial_refresh_keeps_profiles_and_replaces_issues_without_reviving_old_fields() {
    use crate::model_catalog::{CatalogField, FieldIssueKind};
    fn refresh(
        manager: &mut ModelManagement,
        credentials: &FakeCredentials,
        body: serde_json::Value,
    ) {
        let scope = crate::model_catalog::CatalogScope::of(
            &manager.document().unwrap().models.services["deepseek"],
            credentials,
        )
        .unwrap();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        manager.catalog_job = Some(CatalogJob {
            span: tracing::Span::current(),
            populate: true,
            service: "deepseek".to_owned(),
            version: manager.snapshot.version(),
            scope,
            cancellation: TurnCancellation::new(),
            receiver,
        });
        sender
            .send(crate::model_catalog::parse(&body).map_err(Into::into))
            .ok();
        assert!(manager.collect_catalog_with_credentials(credentials));
    }
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    credentials
        .0
        .borrow_mut()
        .insert("partial-key".to_owned(), "fake-key".to_owned());
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    service.base_url.clear();
    service.auth = Authentication::LocalCredential {
        reference: "partial-key".to_owned(),
    };
    document.models.profiles.get_mut("deepseek").unwrap().model = "deepseek-flash".to_owned();
    manager.save_document(&document).unwrap();
    let active = manager.resolve("deepseek").unwrap();
    manager.publish_current(Some(&active), true, None);
    let before = manager.document().unwrap();
    refresh(
        &mut manager,
        &credentials,
        serde_json::json!({"data":[
            {"id":"deepseek-flash","effort":{"supported_levels":["low"],"default_level":"wrong"}},
            {"id":"broken-new","context_window":"fake-secret","output_token_limit":4096},
            {"id":"too-small","context_window":1},
            {"id":"valid-new","context_window":90000}
        ]}),
    );
    let after = manager.document().unwrap();
    assert!(after.models.profiles["deepseek"] == before.models.profiles["deepseek"]);
    assert_eq!(after.models.default_profile, before.models.default_profile);
    assert!(
        after
            .models
            .profiles
            .values()
            .any(|profile| profile.model == "broken-new")
    );
    assert!(
        after
            .models
            .profiles
            .values()
            .any(|profile| profile.model == "valid-new")
    );
    assert!(
        !after
            .models
            .profiles
            .values()
            .any(|profile| profile.model == "too-small")
    );
    assert_eq!(manager.memory.catalogs["deepseek"].models.len(), 4);
    let capability = manager.capability("deepseek", &credentials);
    assert_eq!(capability.levels, ["low"]);
    assert!(capability.default_level.is_none());
    assert!(
        manager
            .current_model
            .as_ref()
            .unwrap()
            .same_runtime_settings(&active)
    );
    assert!(
        !serde_json::to_string(&manager.memory.catalogs["deepseek"])
            .unwrap()
            .contains("fake-secret")
    );
    refresh(
        &mut manager,
        &credentials,
        serde_json::json!({"data":[{"id":"deepseek-flash","effort":{"default_level":"low"}}]}),
    );
    let capability = manager.capability("deepseek", &credentials);
    assert!(capability.available);
    assert_eq!(capability.levels, ["low", "high", "max"]);
    assert!(capability.default_level.is_none());
    let model = &manager.memory.catalogs["deepseek"].models[0];
    assert!(model.issues.contains(&crate::model_catalog::FieldIssue {
        field: CatalogField::EffortDefault,
        kind: FieldIssueKind::Unverifiable
    }));
    refresh(
        &mut manager,
        &credentials,
        serde_json::json!({"data":[{"id":"deepseek-flash"}]}),
    );
    assert!(
        manager.memory.catalogs["deepseek"].models[0]
            .issues
            .is_empty()
    );
    assert_eq!(
        manager
            .capability("deepseek", &credentials)
            .default_level
            .as_deref(),
        Some("high")
    );
    refresh(
        &mut manager,
        &credentials,
        serde_json::json!({"data":[
            {"id":"duplicate","name":"first row","context_window":90000},
            {"id":"duplicate","name":"second row","context_window":100000}
        ]}),
    );
    let catalog = &manager.memory.catalogs["deepseek"];
    assert_eq!(catalog.models.len(), 1);
    assert_eq!(catalog.models[0].id, "duplicate");
    assert_eq!(catalog.models[0].label, "first row");
    assert_eq!(catalog.models[0].context, Some(90000));
    assert!(catalog.updated_at_unix_seconds.is_some());
    assert!(!manager.catalog_errors.contains_key("deepseek"));
    assert!(
        manager.document().unwrap().models.profiles["deepseek"]
            == before.models.profiles["deepseek"]
    );
}

#[test]
fn own_catalog_population_does_not_expire_other_completed_or_pending_services() {
    for second_ready in [true, false] {
        let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        let mut document = manager.document().unwrap();
        for (id, backend) in [
            ("deepseek", crate::app_config::ServiceBackend::DeepseekSdk),
            ("strata", crate::app_config::ServiceBackend::MimoApiSdk),
        ] {
            let service = document.models.services.get_mut(id).unwrap();
            service.backend = backend;
            service.extra_body = serde_json::json!({});
            service.auth = Authentication::LocalCredential {
                reference: id.to_owned(),
            };
            credentials
                .0
                .borrow_mut()
                .insert(id.to_owned(), format!("fake-{id}"));
        }
        document.models.profiles.remove("strata-responses");
        manager.save_document(&document).unwrap();
        let mut second_sender = None;
        for (index, service) in ["deepseek", "strata"].into_iter().enumerate() {
            let scope = crate::model_catalog::CatalogScope::of(
                &document.models.services[service],
                &credentials,
            )
            .unwrap();
            let (sender, receiver) = tokio::sync::oneshot::channel();
            manager.background_catalogs.push(CatalogJob {
                span: tracing::Span::current(),
                populate: true,
                service: service.to_owned(),
                version: manager.snapshot.version(),
                scope,
                cancellation: TurnCancellation::new(),
                receiver,
            });
            if index == 1 && !second_ready {
                second_sender = Some(sender);
            } else {
                sender
                    .send(
                        crate::model_catalog::parse(
                            &serde_json::json!({"data":[{"id":format!("new-{service}")}]}),
                        )
                        .map_err(Into::into),
                    )
                    .ok();
            }
        }
        assert!(manager.collect_catalog_with_credentials(&credentials));
        if let Some(sender) = second_sender {
            sender
                .send(
                    crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"new-strata"}]}))
                        .map_err(Into::into),
                )
                .ok();
            assert!(manager.collect_catalog_with_credentials(&credentials));
        }
        let after = manager.document().unwrap();
        assert!(
            after
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "new-deepseek")
        );
        assert!(
            after
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "new-strata")
        );
        assert!(manager.catalog_errors.is_empty());
    }
}

#[test]
fn owned_version_advance_does_not_override_changed_credentials_or_old_success_time() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    let mut document = manager.document().unwrap();
    document.models.services.get_mut("deepseek").unwrap().auth = Authentication::LocalCredential {
        reference: "first-key".to_owned(),
    };
    credentials
        .0
        .borrow_mut()
        .insert("first-key".to_owned(), "fake-first".to_owned());
    for (id, backend) in [
        ("deepseek", crate::app_config::ServiceBackend::DeepseekSdk),
        ("strata", crate::app_config::ServiceBackend::MimoApiSdk),
    ] {
        let service = document.models.services.get_mut(id).unwrap();
        service.backend = backend;
        service.extra_body = serde_json::json!({});
    }
    document.models.services.get_mut("strata").unwrap().auth = Authentication::LocalCredential {
        reference: "key-scope".to_owned(),
    };
    credentials
        .0
        .borrow_mut()
        .insert("key-scope".to_owned(), "fake-before".to_owned());
    document.models.profiles.remove("strata-responses");
    manager.save_document(&document).unwrap();
    for service in ["deepseek", "strata"] {
        let scope = crate::model_catalog::CatalogScope::of(
            &document.models.services[service],
            &credentials,
        )
        .unwrap();
        if service == "strata" {
            manager.memory.catalogs.insert(
                service.to_owned(),
                crate::model_memory::Catalog {
                    scope: manager
                        .memory
                        .catalog_scope(manager.store.path(), service, &scope),
                    models: crate::model_catalog::parse(
                        &serde_json::json!({"data":[{"id":"old"}]}),
                    )
                    .unwrap(),
                    updated_at_unix_seconds: Some(123),
                },
            );
        }
        let (sender, receiver) = tokio::sync::oneshot::channel();
        manager.background_catalogs.push(CatalogJob {
            span: tracing::Span::current(),
            populate: true,
            service: service.to_owned(),
            version: manager.snapshot.version(),
            scope,
            cancellation: TurnCancellation::new(),
            receiver,
        });
        sender
            .send(
                crate::model_catalog::parse(
                    &serde_json::json!({"data":[{"id":format!("new-{service}")}]}),
                )
                .map_err(Into::into),
            )
            .ok();
    }
    credentials
        .0
        .borrow_mut()
        .insert("key-scope".to_owned(), "fake-after".to_owned());
    assert!(manager.collect_catalog_with_credentials(&credentials));
    assert!(
        manager
            .document()
            .unwrap()
            .models
            .profiles
            .values()
            .any(|profile| profile.model == "new-deepseek")
    );
    assert!(
        !manager
            .document()
            .unwrap()
            .models
            .profiles
            .values()
            .any(|profile| profile.model == "new-strata")
    );
    assert_eq!(
        manager.memory.catalogs["strata"].updated_at_unix_seconds,
        Some(123)
    );
    assert_eq!(manager.memory.catalogs["strata"].models[0].id, "old");
    assert!(
        clew::i18n::LocaleSnapshot::new("zh-Hans")
            .unwrap()
            .text(&manager.catalog_errors["strata"])
            .contains("过期")
    );
    assert!(
        manager.view_with_credentials(&credentials).catalogs["strata"]
            .updated_at_unix_seconds
            .is_none()
    );
}

#[tokio::test]
async fn sdk_save_replaces_same_service_foreground_refresh_with_one_background_job() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    service.base_url = "http://127.0.0.1:9/v1".to_owned();
    service.auth = Authentication::LocalCredential {
        reference: "replace-fixture".to_owned(),
    };
    credentials
        .0
        .borrow_mut()
        .insert("replace-fixture".to_owned(), "fake-replace-key".to_owned());
    manager.save_document(&document).unwrap();
    let scope =
        crate::model_catalog::CatalogScope::of(&document.models.services["deepseek"], &credentials)
            .unwrap();
    let token = TurnCancellation::new();
    let (_sender, receiver) = tokio::sync::oneshot::channel();
    manager.catalog_job = Some(CatalogJob {
        span: tracing::Span::current(),
        populate: true,
        service: "deepseek".to_owned(),
        version: manager.snapshot.version(),
        scope,
        cancellation: token.clone(),
        receiver,
    });
    assert_eq!(
        manager
            .execute_with_credentials(
                Command::DiscoverService("deepseek".to_owned()),
                &credentials
            )
            .err()
            .unwrap()
            .kind(),
        ManagementErrorKind::Busy
    );
    let service = document.models.services["deepseek"].clone();
    manager
        .execute_with_credentials(
            Command::SaveProvider(Box::new(ProviderEdit {
                service: ServiceEdit {
                    expected_version: manager.snapshot.version(),
                    id: Some("deepseek".to_owned()),
                    service,
                    secret: None,
                    confirm_shared: true,
                },
                model: None,
            })),
            &credentials,
        )
        .unwrap();
    assert!(token.is_cancelled());
    assert!(manager.catalog_job.is_none());
    assert_eq!(manager.background_catalogs.len(), 1);
    assert_eq!(manager.background_catalogs[0].service, "deepseek");
    assert_eq!(
        manager
            .execute_with_credentials(
                Command::DiscoverService("deepseek".to_owned()),
                &credentials
            )
            .err()
            .unwrap()
            .kind(),
        ManagementErrorKind::Busy
    );
}

#[tokio::test]
async fn explicit_existing_sdk_refresh_gets_new_members_without_changing_working_settings() {
    let (endpoint, worker) = local_response(r#"{"data":[{"id":"new-refreshed-text","context_window":1048576,"max_output_tokens":131072}]}"#.to_owned(), "application/json");
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::MimoApiSdk;
    service.base_url = endpoint;
    service.auth = Authentication::LocalCredential {
        reference: "refresh-fixture".to_owned(),
    };
    document
        .models
        .profiles
        .get_mut("deepseek")
        .unwrap()
        .visible = false;
    manager.save_document(&document).unwrap();
    let credentials = FakeCredentials::default();
    credentials
        .0
        .borrow_mut()
        .insert("refresh-fixture".to_owned(), "fake-refresh-key".to_owned());
    let active = manager.resolve("deepseek").unwrap();
    manager.publish_current(Some(&active), true, None);
    let before = manager.document().unwrap();
    manager
        .execute_with_credentials(
            Command::DiscoverService("deepseek".to_owned()),
            &credentials,
        )
        .unwrap();
    assert_eq!(
        manager
            .execute_with_credentials(
                Command::DiscoverService("deepseek".to_owned()),
                &credentials
            )
            .err()
            .unwrap()
            .kind(),
        ManagementErrorKind::Busy
    );
    for _ in 0..100 {
        if manager.collect_catalog_with_credentials(&credentials) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let request = worker.join().unwrap();
    assert!(request.starts_with("GET /v1/models "));
    let after = manager.document().unwrap();
    assert!(after.models.profiles["deepseek"] == before.models.profiles["deepseek"]);
    assert_eq!(after.models.default_profile, before.models.default_profile);
    assert!(
        after
            .models
            .profiles
            .values()
            .any(|profile| profile.model == "new-refreshed-text")
    );
    assert!(
        manager
            .current_model
            .as_ref()
            .unwrap()
            .same_runtime_settings(&active)
    );
    assert_eq!(manager.current_id.as_deref(), Some("deepseek"));
    assert!(
        manager.memory.catalogs["deepseek"]
            .updated_at_unix_seconds
            .is_some()
    );
}

#[test]
fn snapshot_refresh_replaces_missing_fields_and_empty_catalog_without_deleting_profiles() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    service.base_url.clear();
    service.extra_body = serde_json::json!({});
    service.auth = Authentication::LocalCredential {
        reference: "snapshot-fixture".into(),
    };
    credentials
        .0
        .borrow_mut()
        .insert("snapshot-fixture".into(), "fake-key".into());
    manager.save_document(&document).unwrap();
    let before = manager.document().unwrap();
    for data in [
        serde_json::json!([{"id":"refreshed","context_window":90000,"effort":{"supported_levels":["low"]}}]),
        serde_json::json!([{"id":"refreshed"}]),
        serde_json::json!([]),
    ] {
        let scope = crate::model_catalog::CatalogScope::of(
            &before.models.services["deepseek"],
            &credentials,
        )
        .unwrap();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        manager.catalog_job = Some(CatalogJob {
            span: tracing::Span::current(),
            populate: true,
            service: "deepseek".to_owned(),
            version: manager.snapshot.version(),
            scope,
            cancellation: TurnCancellation::new(),
            receiver,
        });
        sender
            .send(
                crate::model_catalog::parse(&serde_json::json!({"data":data})).map_err(Into::into),
            )
            .ok();
        assert!(manager.collect_catalog_with_credentials(&credentials));
        let catalog = &manager.memory.catalogs["deepseek"];
        assert!(catalog.updated_at_unix_seconds.is_some());
        if data.as_array().unwrap().len() == 1 && data[0].get("context_window").is_none() {
            assert!(catalog.models[0].context.is_none());
            assert!(catalog.models[0].effort.is_none());
        }
        if data.as_array().unwrap().is_empty() {
            assert!(catalog.models.is_empty());
        }
        let after = manager.document().unwrap();
        for (id, profile) in &before.models.profiles {
            assert!(after.models.profiles[id] == *profile);
        }
        assert_eq!(after.models.default_profile, before.models.default_profile);
        assert!(
            after
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "refreshed")
        );
    }
}

#[test]
fn external_label_change_is_preserved_when_catalog_population_completes() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    service.base_url.clear();
    service.extra_body = serde_json::json!({});
    service.auth = Authentication::LocalCredential {
        reference: "external-label-fixture".into(),
    };
    credentials
        .0
        .borrow_mut()
        .insert("external-label-fixture".into(), "fake-key".into());
    manager.save_document(&document).unwrap();
    let document = manager.document().unwrap();
    let scope =
        crate::model_catalog::CatalogScope::of(&document.models.services["deepseek"], &credentials)
            .unwrap();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    manager.background_catalogs.push(CatalogJob {
        span: tracing::Span::current(),
        populate: true,
        service: "deepseek".to_owned(),
        version: manager.snapshot.version(),
        scope,
        cancellation: TurnCancellation::new(),
        receiver,
    });
    let mut external = document.clone();
    external
        .models
        .profiles
        .get_mut("deepseek")
        .unwrap()
        .display_name = Some("external edit".to_owned());
    fs::write(&fixture.path, serde_json::to_vec(&external).unwrap()).unwrap();
    sender
        .send(
            crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"late-model"}]}))
                .map_err(Into::into),
        )
        .ok();
    assert!(manager.collect_catalog_with_credentials(&credentials));
    let after = manager.document().unwrap();
    assert!(
        after
            .models
            .profiles
            .values()
            .any(|profile| profile.model == "late-model")
    );
    for (id, profile) in &external.models.profiles {
        assert!(after.models.profiles[id] == *profile);
    }
    assert_eq!(
        after.models.default_profile,
        external.models.default_profile
    );
    assert_eq!(
        manager.memory.catalogs["deepseek"].models[0].id,
        "late-model"
    );
    assert!(!manager.catalog_errors.contains_key("deepseek"));
}

#[test]
fn bad_or_unreadable_config_never_accepts_refresh_or_repairs_it_implicitly() {
    for unreadable in [false, true] {
        let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        let document = manager.document().unwrap();
        let scope = crate::model_catalog::CatalogScope::of(
            &document.models.services["strata"],
            &credentials,
        )
        .unwrap();
        if unreadable {
            fs::remove_file(&fixture.path).unwrap();
            fs::create_dir(&fixture.path).unwrap();
        } else {
            fs::write(&fixture.path, b"broken-json").unwrap();
        }
        assert!(manager.reload_file().is_err());
        let (sender, receiver) = tokio::sync::oneshot::channel();
        manager.catalog_job = Some(CatalogJob {
            span: tracing::Span::current(),
            populate: true,
            service: "strata".to_owned(),
            version: manager.snapshot.version(),
            scope,
            cancellation: TurnCancellation::new(),
            receiver,
        });
        sender
            .send(
                crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"late-model"}]}))
                    .map_err(Into::into),
            )
            .ok();
        assert!(manager.collect_catalog_with_credentials(&credentials));
        assert!(!manager.memory.catalogs.contains_key("strata"));
        assert!(
            clew::i18n::LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(&manager.catalog_errors["strata"])
                .contains("不可用")
        );
        assert!(
            manager
                .execute_with_credentials(
                    Command::DiscoverService("strata".to_owned()),
                    &credentials
                )
                .is_err()
        );
        if unreadable {
            assert!(fixture.path.is_dir());
            fs::remove_dir(&fixture.path).unwrap();
        } else {
            assert_eq!(fs::read(&fixture.path).unwrap(), b"broken-json");
        }
    }
}

#[test]
fn mixed_catalog_keeps_unknown_profiles_and_preserves_existing_audio_configuration() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::MimoApiSdk;
    service.base_url.clear();
    service.auth = Authentication::LocalCredential {
        reference: "m1-fixture".to_owned(),
    };
    document.models.profiles.get_mut("deepseek").unwrap().model = "mimo-v2.5-asr".to_owned();
    manager.save_document(&document).unwrap();
    let original = manager.document().unwrap();
    let models = crate::model_catalog::parse(&serde_json::json!({"data":[
        {"id":"mimo-v2.6-flash"}, {"id":"mimo-v2.5-asr"},
        {"id":"mimo-v2.5-tts"}, {"id":"future-model"}
    ]}))
    .unwrap();
    manager
        .populate_sdk_profiles("deepseek", &models, "test-scope")
        .unwrap();
    let after = manager.document().unwrap();
    assert!(after.models.profiles["deepseek"] == original.models.profiles["deepseek"]);
    assert_eq!(
        after.models.default_profile,
        original.models.default_profile
    );
    assert!(
        after
            .models
            .profiles
            .values()
            .any(|profile| profile.model == "future-model")
    );
    assert!(
        after
            .models
            .profiles
            .values()
            .any(|profile| profile.model == "mimo-v2.6-flash")
    );
    assert!(
        after
            .models
            .profiles
            .values()
            .any(|profile| profile.model == "mimo-v2.5-tts")
    );
    assert_eq!(models.len(), 4);
    let credentials = FakeCredentials::default();
    credentials
        .0
        .borrow_mut()
        .insert("m1-fixture".to_owned(), "fake-m1-key".to_owned());
    let view = manager.view_with_credentials(&credentials);
    let audio = view.rows.iter().find(|row| row.id == "deepseek").unwrap();
    assert!(audio.visible);
    assert!(audio.unavailable.is_none());
    // Catalog modality metadata is advisory; a saved model remains selectable.
    assert!(audio.reasoning_available);
    let unknown = view
        .rows
        .iter()
        .find(|row| row.label == "future-model")
        .unwrap();
    assert_eq!(
        unknown.metadata.applicability(),
        crate::model_metadata::Support::Unknown
    );
    assert!(unknown.reasoning_available);
    assert!(unknown.unavailable.is_none());
    let selected = manager
        .resolve_choice(&ModelChoice {
            profile: unknown.id.clone(),
            version: view.version.clone(),
            reasoning: clew::ReasoningPolicy::Off,
            new_thread: false,
        })
        .unwrap();
    assert_eq!(selected.model, "future-model");
    assert!(
        manager
            .resolve_choice(&ModelChoice {
                profile: "deepseek".to_owned(),
                version: view.version,
                reasoning: clew::ReasoningPolicy::ServiceDefault,
                new_thread: false,
            })
            .is_ok()
    );
}

#[test]
fn modality_evidence_isolated_by_key_endpoint_and_backend_keeps_current_instance_running() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.auth = Authentication::LocalCredential {
        reference: "m1-scope".to_owned(),
    };
    service.backend = crate::app_config::ServiceBackend::MimoApiSdk;
    service.base_url = "https://proxy.example/v1".to_owned();
    document.models.profiles.get_mut("deepseek").unwrap().model = "mimo-v2.6-flash".to_owned();
    manager.save_document(&document).unwrap();
    let credentials = FakeCredentials::default();
    credentials
        .0
        .borrow_mut()
        .insert("m1-scope".to_owned(), "fake-key-1".to_owned());
    let scope =
        crate::model_catalog::CatalogScope::of(&document.models.services["deepseek"], &credentials)
            .unwrap();
    let models = crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"mimo-v2.6-flash","input_modalities":["audio"],"output_modalities":["text"]}]})).unwrap();
    manager.memory.catalogs.insert(
        "deepseek".to_owned(),
        crate::model_memory::Catalog {
            updated_at_unix_seconds: None,
            scope: manager
                .memory
                .catalog_scope(manager.store.path(), "deepseek", &scope),
            models,
        },
    );
    assert!(
        manager
            .metadata("deepseek", &credentials)
            .refusal()
            .is_some()
    );
    let active = manager.resolve("deepseek").unwrap();
    manager.publish_current(Some(&active), true, None);
    assert!(manager.can_submit().is_ok());
    credentials
        .0
        .borrow_mut()
        .insert("m1-scope".to_owned(), "fake-key-2".to_owned());
    assert_eq!(
        manager.metadata("deepseek", &credentials).applicability(),
        crate::model_metadata::Support::Unknown
    );
    credentials
        .0
        .borrow_mut()
        .insert("m1-scope".to_owned(), "fake-key-1".to_owned());
    document
        .models
        .services
        .get_mut("deepseek")
        .unwrap()
        .base_url = "https://another-proxy.example/v1".to_owned();
    manager.save_document(&document).unwrap();
    assert_eq!(
        manager.metadata("deepseek", &credentials).applicability(),
        crate::model_metadata::Support::Unknown
    );
    document
        .models
        .services
        .get_mut("deepseek")
        .unwrap()
        .base_url = "https://proxy.example/v1".to_owned();
    document
        .models
        .services
        .get_mut("deepseek")
        .unwrap()
        .backend = crate::app_config::ServiceBackend::Custom;
    manager.save_document(&document).unwrap();
    assert_eq!(
        manager.metadata("deepseek", &credentials).applicability(),
        crate::model_metadata::Support::Unknown
    );
    assert!(manager.can_submit().is_ok());
}

#[test]
fn invalid_save_and_reload_have_typed_causes_and_preserve_accepted_configuration() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let bytes = fs::read(&fixture.path).unwrap();
    let mut draft = edit(&manager, "strata");
    draft.profile.context_window_tokens = 0;
    let error = manager
        .execute(Command::SaveProvider(Box::new(provider_from_model(draft))))
        .err()
        .unwrap();
    assert_eq!(error.kind(), ManagementErrorKind::InvalidConfiguration);
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
    fs::write(&fixture.path, b"broken").unwrap();
    assert_eq!(
        manager.execute(Command::Reload).err().unwrap().kind(),
        ManagementErrorKind::InvalidConfiguration
    );
    assert!(manager.resolve("strata").is_ok());
    fs::remove_file(&fixture.path).unwrap();
    fs::create_dir(&fixture.path).unwrap();
    assert_eq!(
        manager.execute(Command::Reload).err().unwrap().kind(),
        ManagementErrorKind::UnreadableConfiguration
    );
    assert!(manager.resolve("strata").is_ok());
    fs::remove_dir(&fixture.path).unwrap();
}

#[test]
fn sdk_save_success_is_separate_from_safe_catalog_preparation_failure() {
    struct BrokenRead;
    impl CredentialStore for BrokenRead {
        fn read(&self, _: &str) -> Result<Option<String>, String> {
            Err(
                "macOS Keychain read failed (OSStatus -25308); unlock the login keychain"
                    .to_owned(),
            )
        }
        fn create(&self, _: &str) -> Result<String, String> {
            Ok("local-reference".to_owned())
        }
        fn delete(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
    }
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut draft = edit(&manager, "deepseek");
    draft.secret = Some("fake-secret".to_owned());
    draft.service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    draft.service.auth = Authentication::LocalCredential {
        reference: String::new(),
    };
    draft.confirm_shared = true;
    let mut provider = provider_from_model(draft);
    provider.model = None;
    assert!(matches!(
        manager.execute_with_credentials(Command::SaveProvider(Box::new(provider)), &BrokenRead),
        Ok(Effect::ProviderSaved)
    ));
    assert!(
        manager.accepted.as_ref().unwrap().models.services["deepseek"].auth
            == Authentication::LocalCredential {
                reference: "local-reference".to_owned()
            }
    );
    let committed = AppConfig::load(&fixture.path).unwrap();
    assert!(
        committed.models().services["deepseek"].auth
            == Authentication::LocalCredential {
                reference: "local-reference".to_owned()
            }
    );
    assert!(
        !fs::read_to_string(&fixture.path)
            .unwrap()
            .contains("fake-secret")
    );
    let view = manager.view_with_credentials(&BrokenRead);
    assert!(
        view.catalogs["deepseek"]
            .error
            .as_ref()
            .map(test_text)
            .as_deref()
            .unwrap()
            .contains("-25308")
    );
    assert!(
        !view.catalogs["deepseek"]
            .error
            .as_ref()
            .map(test_text)
            .as_deref()
            .unwrap()
            .contains("fake-secret")
    );
    assert!(!view.rows.iter().any(|row| {
        row.unavailable
            .as_ref()
            .map(test_text)
            .as_deref()
            .is_some_and(|text| text.contains("fake-secret"))
    }));
    assert!(manager.current_id.is_none());
}
use std::fs;

struct Fixture {
    directory: PathBuf,
    path: PathBuf,
}
impl Fixture {
    fn new(contents: Option<&str>) -> Self {
        static NEXT_CASE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let case = NEXT_CASE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "model-management-{}-{stamp}-{case}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("config.json");
        if let Some(contents) = contents {
            fs::write(&path, contents).unwrap();
        }
        Self { directory, path }
    }
    fn management(&self) -> ModelManagement {
        let store = ConfigStore::new(&self.path, None).unwrap();
        let snapshot = store.load().unwrap();
        ModelManagement::new(store, snapshot)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.directory).unwrap();
    }
}
#[derive(Default)]
struct FakeCredentials(RefCell<BTreeMap<String, String>>);
#[test]
fn model_view_resolves_shared_credentials_per_service() {
    struct Count(std::cell::Cell<usize>);
    impl CredentialStore for Count {
        fn read(&self, _: &str) -> Result<Option<String>, String> {
            self.0.set(self.0.get() + 1);
            Ok(Some("fake".into()))
        }
        fn create(&self, _: &str) -> Result<String, String> {
            unreachable!()
        }
        fn delete(&self, _: &str) -> Result<(), String> {
            unreachable!()
        }
    }
    for count in [5, 140, 500] {
        let mut document: ConfigFile =
            serde_json::from_str(include_str!("../../config.example.json")).unwrap();
        let mut service = document.models.services["deepseek"].clone();
        service.backend = crate::app_config::ServiceBackend::OpenaiSdk;
        service.base_url.clear();
        service.extra_body = serde_json::json!({});
        service.auth = Authentication::LocalCredential {
            reference: "fixture-key".into(),
        };
        let mut profile = document.models.profiles["deepseek"].clone();
        profile.protocol = "responses".into();
        profile.reasoning = clew::ReasoningPolicy::ServiceDefault;
        document.models.services = BTreeMap::from([("deepseek".into(), service)]);
        document.models.profiles.clear();
        document.models.default_profile = None;
        for index in 0..count {
            let mut p = profile.clone();
            p.model = format!("fixture-{index}");
            document.models.profiles.insert(format!("model-{index}"), p);
        }
        let fixture = Fixture::new(Some(&serde_json::to_string(&document).unwrap()));
        let manager = fixture.management();
        let credentials = Count(std::cell::Cell::new(0));
        let started = std::time::Instant::now();
        let view = manager.view_with_credentials(&credentials);
        assert_eq!(view.rows.len(), count);
        eprintln!(
            "view profiles={count} elapsed_us={} credential_reads={} rows={}",
            started.elapsed().as_micros(),
            credentials.0.get(),
            view.rows.len()
        );
        assert_eq!(
            credentials.0.get(),
            2,
            "availability and catalog scope each resolve once per service"
        );
    }
}
impl CredentialStore for FakeCredentials {
    fn read(&self, reference: &str) -> Result<Option<String>, String> {
        Ok(self.0.borrow().get(reference).cloned())
    }
    fn create(&self, secret: &str) -> Result<String, String> {
        let id = format!("new-test-key-{}", self.0.borrow().len());
        self.0.borrow_mut().insert(id.clone(), secret.to_owned());
        Ok(id)
    }
    fn delete(&self, reference: &str) -> Result<(), String> {
        self.0.borrow_mut().remove(reference);
        Ok(())
    }
}
fn configure_default(manager: &mut ModelManagement, id: &str) -> Result<(), Text> {
    let mut document = manager.document()?;
    document.models.default_profile = Some(id.to_owned());
    manager.save_document(&document)
}
fn provider_from_model(edit: ModelEdit) -> ProviderEdit {
    ProviderEdit {
        service: ServiceEdit {
            expected_version: edit.expected_version,
            id: edit.service_id,
            service: edit.service,
            secret: edit.secret,
            confirm_shared: edit.confirm_shared,
        },
        model: Some((edit.profile_id, edit.profile)),
    }
}
fn edit(manager: &ModelManagement, id: &str) -> ModelEdit {
    let view = manager.view();
    let document = view.document.unwrap();
    let profile = document.models.profiles[id].clone();
    ModelEdit {
        expected_version: view.version,
        profile_id: Some(id.to_owned()),
        service_id: Some(profile.service.clone()),
        service: document.models.services[&profile.service].clone(),
        profile,
        secret: None,
        confirm_shared: false,
    }
}

#[test]
fn provider_save_updates_custom_target_and_preserves_other_profiles() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let original = manager.document().unwrap();
    let old = edit(&manager, "strata");
    let mut profile = old.profile;
    profile.model = "updated-model".to_owned();
    let effect = manager
        .execute_with_credentials(
            Command::SaveProvider(Box::new(ProviderEdit {
                service: ServiceEdit {
                    expected_version: old.expected_version,
                    id: old.service_id,
                    service: old.service,
                    secret: None,
                    confirm_shared: false,
                },
                model: Some((old.profile_id, profile)),
            })),
            &FakeCredentials::default(),
        )
        .ok();
    assert!(matches!(effect, Some(Effect::ProviderSaved)));
    let saved = manager.document().unwrap();
    assert_eq!(saved.models.profiles["strata"].model, "updated-model");
    assert_eq!(
        saved.models.default_profile,
        original.models.default_profile
    );
    assert!(saved.models.profiles["deepseek"] == original.models.profiles["deepseek"]);
    assert!(manager.current_id.is_none());
}

fn provider_edit(manager: &ModelManagement) -> ProviderEdit {
    let old = edit(manager, "strata");
    ProviderEdit {
        service: ServiceEdit {
            expected_version: old.expected_version,
            id: old.service_id,
            service: old.service,
            secret: None,
            confirm_shared: false,
        },
        model: Some((old.profile_id, old.profile)),
    }
}

#[test]
fn provider_target_and_failed_secret_save_leave_all_configuration_untouched() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let before = fs::read(&fixture.path).unwrap();
    let credentials = FakeCredentials::default();
    let mut draft = provider_edit(&manager);
    draft.model.as_mut().unwrap().0 = Some("deepseek".to_owned());
    assert!(
        manager
            .execute_with_credentials(Command::SaveProvider(Box::new(draft)), &credentials)
            .is_err()
    );
    let mut draft = provider_edit(&manager);
    draft.service.secret = Some("ephemeral-fake-key".to_owned());
    draft.service.service.auth = Authentication::LocalCredential {
        reference: "pending".to_owned(),
    };
    draft.model.as_mut().unwrap().1.max_output_tokens = 0;
    assert!(
        manager
            .execute_with_credentials(Command::SaveProvider(Box::new(draft)), &credentials)
            .is_err()
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
    assert!(credentials.0.borrow().is_empty());
}

#[test]
fn automatic_budget_adoption_refresh_and_reload_preserve_manual_and_frozen_values() {
    use crate::app_config::BudgetMode;
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    credentials
        .0
        .borrow_mut()
        .insert("budget-key".into(), "fake-budget-key".into());
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::OpenaiSdk;
    service.base_url.clear();
    service.extra_body = serde_json::json!({});
    service.auth = Authentication::LocalCredential {
        reference: "budget-key".into(),
    };
    let profile = document.models.profiles.get_mut("deepseek").unwrap();
    profile.model = "gpt-6.1-sol".into();
    profile.protocol = "responses".into();
    manager.save_document(&document).unwrap();
    let frozen = manager.resolve("deepseek").unwrap();
    let legacy = manager.document().unwrap().models.profiles["deepseek"].clone();
    let missing =
        crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"gpt-6.1-sol"}]})).unwrap();
    manager
        .populate_sdk_profiles("deepseek", &missing, "budget-scope")
        .unwrap();
    assert!(manager.document().unwrap().models.profiles["deepseek"] == legacy);
    manager
        .execute_with_credentials(Command::UseAutomaticBudget("deepseek".into()), &credentials)
        .unwrap();
    let adopted = manager.document().unwrap().models.profiles["deepseek"].clone();
    assert_eq!(adopted.context_window_tokens, 1_050_000);
    assert_eq!(adopted.context_mode, BudgetMode::Auto);
    assert_eq!(adopted.compact_threshold_mode, BudgetMode::Auto);
    let mut reopened = fixture.management();
    reopened
        .execute_with_credentials(Command::UseAutomaticBudget("deepseek".into()), &credentials)
        .unwrap();
    assert!(reopened.document().unwrap().models.profiles["deepseek"] == adopted);
    manager.reload_file().unwrap();
    assert_eq!(adopted.max_output_tokens, legacy.max_output_tokens);
    assert_eq!(frozen.context_window_tokens, legacy.context_window_tokens);
    let metadata = crate::model_catalog::parse(
        &serde_json::json!({"data":[{"id":"gpt-6.1-sol","context_length":900000}]}),
    )
    .unwrap();
    manager
        .populate_sdk_profiles("deepseek", &metadata, "budget-scope")
        .unwrap();
    manager
        .populate_sdk_profiles("deepseek", &missing, "budget-scope")
        .unwrap();
    let updated = manager.document().unwrap().models.profiles["deepseek"].clone();
    assert_eq!(updated.context_window_tokens, 900_000);
    assert_eq!(
        updated.compact_threshold_tokens,
        (900_000 - updated.output_reserve_tokens) * 4 / 5
    );
    let restored = fixture.management();
    assert!(restored.document().unwrap().models.profiles["deepseek"] == updated);
    assert_eq!(
        manager.resolve("deepseek").unwrap().context_window_tokens,
        900_000
    );
}

#[test]
fn openai_working_policy_repairs_legacy_off_without_rewriting_saved_profile() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::OpenaiSdk;
    service.base_url.clear();
    service.extra_body = serde_json::json!({});
    let profile = document.models.profiles.get_mut("deepseek").unwrap();
    profile.protocol = "responses".into();
    profile.model = "gpt-6.1-sol".into();
    manager.save_document(&document).unwrap();
    assert_eq!(
        manager.resolve_working("deepseek").unwrap().reasoning,
        clew::ReasoningPolicy::ServiceDefault
    );
    let view = manager.view_with_credentials(&FakeCredentials::default());
    let row = view.rows.iter().find(|row| row.id == "deepseek").unwrap();
    assert!(row.reasoning_available);
    assert_eq!(row.working_reasoning, clew::ReasoningPolicy::ServiceDefault);
    assert_eq!(
        manager.document().unwrap().models.profiles["deepseek"].reasoning,
        clew::ReasoningPolicy::Off
    );
    let mut document = manager.document().unwrap();
    let profile = document.models.profiles.get_mut("deepseek").unwrap();
    profile.model = "unknown-openai-model".into();
    profile.reasoning = clew::ReasoningPolicy::ServiceDefault;
    manager.save_document(&document).unwrap();
    let view = manager.view_with_credentials(&FakeCredentials::default());
    let row = view.rows.iter().find(|row| row.id == "deepseek").unwrap();
    assert!(row.reasoning_available);
    assert_eq!(row.working_reasoning, clew::ReasoningPolicy::ServiceDefault);
    assert!(view.capabilities["deepseek"].levels.is_empty());
}

#[test]
fn glm_minimax_sdk_profiles_default_to_service_and_keep_unknown_catalog_members() {
    for (backend, model) in [
        ("glm_sdk", "glm-5.3"),
        ("minimax_sdk", "MiniMax-M3.1-Flash"),
    ] {
        let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
        let mut manager = fixture.management();
        let before = manager.document().unwrap();
        let mut document = before.clone();
        document.models.services.insert(
            "sdk".into(),
            serde_json::from_value(serde_json::json!({
                "backend":backend,"auth":{"type":"bearer_env","variable":"SDK_FIXTURE_KEY"}
            }))
            .unwrap(),
        );
        manager.save_document(&document).unwrap();
        let models = crate::model_catalog::parse(
            &serde_json::json!({"data":[{"id":model},{"id":"unknown-text-id"}]}),
        )
        .unwrap();
        manager
            .populate_sdk_profiles("sdk", &models, "sdk-fixture")
            .unwrap();
        let after = manager.document().unwrap();
        assert!(
            before
                .models
                .profiles
                .iter()
                .all(|(id, p)| *p == after.models.profiles[id])
        );
        let profiles: Vec<_> = after
            .models
            .profiles
            .values()
            .filter(|p| p.service == "sdk")
            .collect();
        assert_eq!(profiles.len(), 2);
        assert!(profiles.iter().all(|p| p.protocol == "auto"
            && p.effective_protocol_label(&after.models.services["sdk"]) == "chat_completions"
            && p.reasoning == clew::ReasoningPolicy::ServiceDefault));
    }
}

#[test]
fn kimi_sdk_profiles_keep_new_models_and_use_service_default() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let before = manager.document().unwrap();
    let mut document = before.clone();
    document.models.services.insert(
        "kimi".into(),
        serde_json::from_value(serde_json::json!({
            "backend":"kimi_sdk","auth":{"type":"bearer_env","variable":"KIMI_TEST_KEY"}
        }))
        .unwrap(),
    );
    manager.save_document(&document).unwrap();
    let models = crate::model_catalog::parse(&serde_json::json!({"data":[
        {"id":"kimi-k3.1-pro"},{"id":"kimi-k3.1-pro-highspeed"},{"id":"kimi-k3"},
        {"id":"unknown-kimi"}
    ]}))
    .unwrap();
    manager
        .populate_sdk_profiles("kimi", &models, "kimi-fixture")
        .unwrap();
    let after = manager.document().unwrap();
    assert!(
        before
            .models
            .profiles
            .iter()
            .all(|(id, p)| *p == after.models.profiles[id])
    );
    let profiles: Vec<_> = after
        .models
        .profiles
        .values()
        .filter(|p| p.service == "kimi")
        .collect();
    assert_eq!(profiles.len(), 4);
    assert!(profiles.iter().all(|p| p.protocol == "auto"
        && p.effective_protocol_label(&after.models.services["kimi"]) == "responses"
        && p.reasoning == clew::ReasoningPolicy::ServiceDefault));
}

#[test]
fn opencode_go_profiles_follow_catalog_and_preserve_other_services() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let before = manager.document().unwrap();
    let mut document = before.clone();
    document.models.services.insert(
        "go".into(),
        serde_json::from_value(serde_json::json!({
            "backend":"opencode_go", "auth":{"type":"local_credential","reference":"go-fixture"}
        }))
        .unwrap(),
    );
    manager.save_document(&document).unwrap();
    let models = crate::model_catalog::parse(&serde_json::json!({"data":[
        {"id":"catalog-dynamic-text-model"},
        {"id":"catalog-audio-model","input_modalities":["audio"]}
    ]}))
    .unwrap();
    manager
        .populate_sdk_profiles("go", &models, "go-test-scope")
        .unwrap();
    let after = manager.document().unwrap();
    assert!(
        before
            .models
            .profiles
            .iter()
            .all(|(id, profile)| *profile == after.models.profiles[id])
    );
    assert_eq!(before.models.default_profile, after.models.default_profile);
    let profile = after
        .models
        .profiles
        .values()
        .find(|p| p.service == "go" && p.model == "catalog-dynamic-text-model")
        .unwrap();
    assert_eq!(profile.model, "catalog-dynamic-text-model");
    assert_eq!(profile.protocol, "auto");
    assert_eq!(
        profile.effective_protocol_label(&after.models.services[&profile.service]),
        "responses"
    );
    assert_eq!(profile.reasoning, clew::ReasoningPolicy::ServiceDefault);
    assert_eq!(
        after
            .models
            .profiles
            .values()
            .filter(|p| p.service == "go")
            .count(),
        2
    );
    let credentials = FakeCredentials::default();
    credentials
        .0
        .borrow_mut()
        .insert("go-fixture".into(), "fake-go-key".into());
    let view = manager.view_with_credentials(&credentials);
    let row = view.rows.iter().find(|row| row.service_id == "go").unwrap();
    assert!(row.unavailable.is_none());
    assert!(row.reasoning_available);
    assert_eq!(
        row.metadata.thinking.state,
        crate::model_metadata::Support::Unknown
    );
    assert!(view.capabilities[&row.id].levels.is_empty());
}

#[test]
fn opencode_go_explicit_no_thinking_overrules_contradictory_effort() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let manager = fixture.management();
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::OpencodeGo;
    service.base_url.clear();
    let profile = document.models.profiles.get_mut("deepseek").unwrap();
    profile.protocol = "responses".into();
    let reported = crate::model_catalog::parse_go(&serde_json::json!({"data":[{
        "id":profile.model,
        "capabilities":{"reasoning":{"supported":false,"effort":["high"]}}
    }]}))
    .unwrap();
    let capability = ModelManagement::capability_for(service, profile, Some(&reported[0]));
    assert!(!capability.available);
    assert!(capability.levels.is_empty());
    assert!(capability.default_level.is_none());
}

#[test]
fn mimo_responses_new_profiles_preserve_chat_unknown_models_and_override_defaults() {
    use crate::app_config::ServiceBackend;
    for backend in [ServiceBackend::MimoApiSdk, ServiceBackend::MimoTokenPlanSdk] {
        let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
        let mut manager = fixture.management();
        let mut document = manager.document().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = backend;
        service.base_url.clear();
        service.auth = Authentication::LocalCredential {
            reference: "mimo-responses-fixture".into(),
        };
        document.models.profiles.get_mut("deepseek").unwrap().model = "mimo-v2.6-pro".into();
        manager.save_document(&document).unwrap();
        let before = manager.document().unwrap();
        let models = crate::model_catalog::parse(&serde_json::json!({"data":[
            {"id":"mimo-v2.6-pro"}, {"id":"mimo-v2.6-flash"}, {"id":"mimo-v2.6-pro-ultraspeed"},
            {"id":"future-mimo-model"}, {"id":"mimo-v2.5"}
        ]}))
        .unwrap();
        manager
            .populate_sdk_profiles("deepseek", &models, "test-scope")
            .unwrap();
        let after = manager.document().unwrap();
        assert!(before.models.profiles["deepseek"] == after.models.profiles["deepseek"]);
        for model in ["mimo-v2.6-flash", "mimo-v2.6-pro-ultraspeed"] {
            let profile = after
                .models
                .profiles
                .values()
                .find(|p| p.model == model)
                .unwrap();
            assert_eq!(profile.protocol, "auto");
            assert_eq!(
                profile.effective_protocol_label(&after.models.services[&profile.service]),
                "responses"
            );
            assert_eq!(profile.reasoning, clew::ReasoningPolicy::ServiceDefault);
            let reported = crate::model_catalog::parse(&serde_json::json!({"data":[{
                "id":model, "effort":{"supported_levels":["none","low","high"],"default_level":"high"}
            }]})).unwrap();
            let capability = ModelManagement::capability_for(
                &after.models.services["deepseek"],
                profile,
                Some(&reported[0]),
            );
            assert!(capability.available);
            assert_eq!(capability.levels, ["none", "low", "high"]);
            assert_eq!(capability.default_level.as_deref(), Some("high"));
        }
        for model in ["future-mimo-model", "mimo-v2.5"] {
            assert_eq!(
                after
                    .models
                    .profiles
                    .values()
                    .find(|p| p.model == model)
                    .unwrap()
                    .effective_protocol_label(&after.models.services["deepseek"]),
                "chat_completions"
            );
        }
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("mimo-responses-fixture".into(), "fake-mimo-key".into());
        assert!(
            manager
                .view_with_credentials(&credentials)
                .rows
                .iter()
                .find(|row| row.label == "mimo-v2.6-flash")
                .unwrap()
                .reasoning_available
        );
        let mut document = after;
        document
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .base_url = "https://example.org/v1".into();
        document
            .models
            .profiles
            .retain(|_, profile| profile.model != "mimo-v2.6-flash");
        manager.save_document(&document).unwrap();
        manager
            .populate_sdk_profiles("deepseek", &models, "override-scope")
            .unwrap();
        let after = manager.document().unwrap();
        assert_eq!(
            after
                .models
                .profiles
                .values()
                .find(|p| p.model == "mimo-v2.6-flash")
                .unwrap()
                .effective_protocol_label(&after.models.services["deepseek"]),
            "chat_completions"
        );
    }
}

#[test]
fn deepseek_responses_new_profiles_preserve_explicit_chat_and_unknown_defaults() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    service.base_url.clear();
    service.auth = Authentication::LocalCredential {
        reference: "deepseek-responses-fixture".into(),
    };
    document.models.profiles.get_mut("deepseek").unwrap().model = "deepseek-v4-pro".into();
    manager.save_document(&document).unwrap();
    let before = manager.document().unwrap();
    let models = crate::model_catalog::parse(&serde_json::json!({"data":[
        {"id":"deepseek-v4-pro"}, {"id":"deepseek-flash"}, {"id":"unknown-deepseek-model"}
    ]}))
    .unwrap();
    manager
        .populate_sdk_profiles("deepseek", &models, "test-scope")
        .unwrap();
    let after = manager.document().unwrap();
    assert!(before.models.profiles["deepseek"] == after.models.profiles["deepseek"]);
    let profile = after
        .models
        .profiles
        .values()
        .find(|p| p.model == "deepseek-flash")
        .unwrap();
    assert_eq!(profile.protocol, "auto");
    assert_eq!(
        profile.effective_protocol_label(&after.models.services[&profile.service]),
        "responses"
    );
    assert_eq!(profile.reasoning, clew::ReasoningPolicy::ServiceDefault);
    assert_eq!(
        after
            .models
            .profiles
            .values()
            .find(|p| p.model == "unknown-deepseek-model")
            .unwrap()
            .effective_protocol_label(&after.models.services["deepseek"]),
        "chat_completions"
    );
    let capability =
        ModelManagement::capability_for(&after.models.services["deepseek"], profile, None);
    assert_eq!(capability.levels, ["none", "low", "high", "max"]);
    let reported = crate::model_catalog::parse(&serde_json::json!({"data":[{
        "id":"deepseek-flash", "effort":{"supported_levels":["medium","high"],"default_level":"medium"}
    }]})).unwrap();
    let capability = ModelManagement::capability_for(
        &after.models.services["deepseek"],
        profile,
        Some(&reported[0]),
    );
    assert_eq!(capability.levels, ["none", "medium", "high"]);
    assert_eq!(capability.default_level.as_deref(), Some("medium"));
    let mut chat = profile.clone();
    chat.protocol = "chat_completions".into();
    assert_eq!(
        ModelManagement::capability_for(&after.models.services["deepseek"], &chat, None,).levels,
        ["low", "high", "max"]
    );
    let credentials = FakeCredentials::default();
    credentials.0.borrow_mut().insert(
        "deepseek-responses-fixture".into(),
        "fake-deepseek-key".into(),
    );
    let view = manager.view_with_credentials(&credentials);
    assert!(
        view.rows
            .iter()
            .find(|row| row.label == "deepseek-flash")
            .unwrap()
            .reasoning_available
    );

    let mut document = after;
    document
        .models
        .services
        .get_mut("deepseek")
        .unwrap()
        .base_url = "https://example.org/v1".into();
    document
        .models
        .profiles
        .retain(|_, profile| profile.model != "deepseek-flash");
    manager.save_document(&document).unwrap();
    manager
        .populate_sdk_profiles("deepseek", &models, "other-scope")
        .unwrap();
    let after = manager.document().unwrap();
    assert_eq!(
        after
            .models
            .profiles
            .values()
            .find(|p| p.model == "deepseek-flash")
            .unwrap()
            .effective_protocol_label(&after.models.services["deepseek"]),
        "chat_completions"
    );
}

#[test]
fn openai_sdk_catalog_profiles_use_responses_and_preserve_existing_settings() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::OpenaiSdk;
    service.base_url.clear();
    service.extra_body = serde_json::json!({});
    let profile = document.models.profiles.get_mut("deepseek").unwrap();
    profile.protocol = "responses".to_owned();
    profile.model = "gpt-5.4".to_owned();
    manager.save_document(&document).unwrap();
    let before = manager.document().unwrap();
    let models = crate::model_catalog::parse(&serde_json::json!({"data":[
        {"id":"gpt-5.4", "context_window":8192},
        {"id":"gpt-4.1"},
        {"id":"text-embedding-3-small"},
        {"id":"unknown-openai-model"},
        {"id":"audio-only", "input_modalities":["audio"]}
    ]}))
    .unwrap();
    manager
        .populate_sdk_profiles("deepseek", &models, "test-scope")
        .unwrap();
    let after = manager.document().unwrap();
    assert!(before.models.profiles["deepseek"] == after.models.profiles["deepseek"]);
    assert_eq!(before.models.default_profile, after.models.default_profile);
    for id in ["text-embedding-3-small", "audio-only"] {
        assert!(after.models.profiles.values().any(|p| p.model == id));
    }
    let added = after
        .models
        .profiles
        .values()
        .find(|p| p.model == "gpt-4.1")
        .unwrap();
    assert_eq!(added.protocol, "auto");
    assert_eq!(
        added.effective_protocol_label(&after.models.services[&added.service]),
        "responses"
    );
    assert_eq!(added.context_window_tokens, 1_047_576);
    assert_eq!(added.max_output_tokens, 8192);
    assert_eq!(added.reasoning, clew::ReasoningPolicy::ServiceDefault);
    let unknown = after
        .models
        .profiles
        .values()
        .find(|p| p.model == "unknown-openai-model")
        .unwrap();
    assert_eq!(unknown.protocol, "auto");
    assert_eq!(
        unknown.effective_protocol_label(&after.models.services[&unknown.service]),
        "responses"
    );
    assert_eq!(unknown.reasoning, clew::ReasoningPolicy::ServiceDefault);
    assert_eq!(unknown.context_window_tokens, 262144);
    assert_eq!(
        crate::model_metadata::project(&after.models.services["deepseek"], &unknown.model, None)
            .applicability_for("responses"),
        crate::model_metadata::Support::Unknown
    );
}

#[test]
fn sdk_initial_budgets_use_limits_without_overwriting_existing_defaults() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    service.base_url.clear();
    // The old profile's default-looking values remain user-owned.
    let old = document.models.profiles.get_mut("deepseek").unwrap();
    old.context_window_tokens = DEFAULT_CONTEXT_TOKENS;
    old.max_output_tokens = DEFAULT_OUTPUT_TOKENS;
    old.output_reserve_tokens = DEFAULT_OUTPUT_TOKENS;
    old.compact_threshold_tokens = (DEFAULT_CONTEXT_TOKENS - DEFAULT_OUTPUT_TOKENS) * 4 / 5;
    manager.save_document(&document).unwrap();
    let before = manager.document().unwrap();
    let models = crate::model_catalog::parse(&serde_json::json!({"data":[
        {"id":before.models.profiles["deepseek"].model, "context_window":8192, "max_output_tokens":2048},
        {"id":"deepseek-flash"},
        {"id":"small-text", "context_window":8192, "max_output_tokens":2048},
        {"id":"large-text", "context_window":1048576, "max_output_tokens":393216}
    ]})).unwrap();
    manager
        .populate_sdk_profiles("deepseek", &models, "test-scope")
        .unwrap();
    let after = manager.document().unwrap();
    assert!(before.models.profiles["deepseek"] == after.models.profiles["deepseek"]);
    assert_eq!(before.models.default_profile, after.models.default_profile);
    for (id, context, output) in [
        ("deepseek-flash", 1_048_576, 8192),
        ("small-text", 8192, 2048),
        ("large-text", 1_048_576, 8192),
    ] {
        let profile = after
            .models
            .profiles
            .values()
            .find(|p| p.model == id)
            .unwrap();
        assert_eq!(
            (profile.context_window_tokens, profile.max_output_tokens),
            (context, output)
        );
        assert_eq!(profile.output_reserve_tokens, output);
        assert_eq!(profile.compact_threshold_tokens, (context - output) * 4 / 5);
    }
    let row = manager
        .view()
        .rows
        .into_iter()
        .find(|row| row.label == "deepseek-flash")
        .unwrap();
    assert_eq!(row.capacity.context, Some(1048576));
    assert!(row.capacity.context_source.contains("官方参考"));
}

#[test]
fn sdk_profile_preparation_uses_catalog_metadata_then_defaults_and_preserves_existing() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    service.base_url.clear();
    service.extra_body = serde_json::json!({});
    manager.save_document(&document).unwrap();
    let before = manager.document().unwrap();
    let models = crate::model_catalog::parse(&serde_json::json!({"data":[
        {"id": before.models.profiles["deepseek"].model, "context_length":999999, "max_output_tokens":1},
        {"id":"catalog-metadata","context_length":131072,"max_output_tokens":8192},
        {"id":"catalog-defaults"}
    ]})).unwrap();
    let service = before.models.profiles["deepseek"].service.clone();
    manager
        .populate_sdk_profiles(&service, &models, "test-scope")
        .unwrap();
    let after = manager.document().unwrap();
    assert!(after.models.profiles["deepseek"] == before.models.profiles["deepseek"]);
    assert_eq!(after.models.default_profile, before.models.default_profile);
    let metadata = after
        .models
        .profiles
        .values()
        .find(|p| p.model == "catalog-metadata")
        .unwrap();
    assert_eq!(
        (metadata.context_window_tokens, metadata.max_output_tokens),
        (131072, 8192)
    );
    let defaults = after
        .models
        .profiles
        .values()
        .find(|p| p.model == "catalog-defaults")
        .unwrap();
    assert_eq!(
        (defaults.context_window_tokens, defaults.max_output_tokens),
        (262144, 8192)
    );
    assert_eq!(defaults.compact_threshold_tokens, (262144 - 8192) * 4 / 5);
    assert_eq!(metadata.compact_threshold_tokens, (131072 - 8192) * 4 / 5);
    assert!(defaults.visible);
    assert_eq!(defaults.reasoning, clew::ReasoningPolicy::ServiceDefault);
    assert!(manager.current_id.is_none());
    let bytes = fs::read(&fixture.path).unwrap();
    let invalid = crate::model_catalog::parse(
        &serde_json::json!({"data":[{"id":"invalid","context_length":1,"max_output_tokens":200}]}),
    )
    .unwrap();
    assert!(
        manager
            .populate_sdk_profiles(&service, &invalid, "test-scope")
            .is_ok()
    );
    assert!(
        !manager
            .document()
            .unwrap()
            .models
            .profiles
            .values()
            .any(|profile| profile.model == "invalid")
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
}

fn local_response(
    body: String,
    content_type: &'static str,
) -> (String, std::thread::JoinHandle<String>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut bytes = Vec::new();
        loop {
            let mut buffer = [0; 4096];
            let count = stream.read(&mut buffer).unwrap();
            assert!(count > 0);
            bytes.extend_from_slice(&buffer[..count]);
            if let Some(offset) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&bytes[..offset]);
                let length = headers
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                if bytes.len() >= offset + 4 + length {
                    break;
                }
            }
        }
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(response.as_bytes()).unwrap();
        String::from_utf8(bytes).unwrap()
    });
    (url, handle)
}

#[tokio::test]
async fn draft_probe_uses_ephemeral_key_and_leaves_configuration_and_credentials_untouched() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let before = fs::read(&fixture.path).unwrap();
    let credentials = FakeCredentials::default();
    let answer = format!(
        "data: {}\n\ndata: [DONE]\n\n",
        serde_json::json!({"choices":[{"index":0,"delta":{"content":"391"},"finish_reason":"stop"}]})
    );
    let (url, server) = local_response(answer, "text/event-stream");
    let mut draft = provider_edit(&manager);
    draft.service.service.base_url = url;
    draft.service.service.auth = Authentication::LocalCredential {
        reference: "pending".to_owned(),
    };
    draft.service.secret = Some("only-memory-key".to_owned());
    assert!(
        manager
            .execute_with_credentials(
                Command::ProbeProvider {
                    edit: Box::new(draft),
                    revision: 42
                },
                &credentials
            )
            .is_ok()
    );
    assert!(manager.view().draft_probe.unwrap().running);
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        if manager.collect_draft_probe_with_credentials(&credentials) {
            break;
        }
    }
    let result = manager.view().draft_probe.unwrap();
    assert_eq!(result.revision, 42);
    assert!(!result.running);
    assert!(
        clew::i18n::LocaleSnapshot::new("zh-Hans")
            .unwrap()
            .text(result.result.as_ref().unwrap())
            .contains("通过"),
        "{:?}",
        result.result
    );
    let request = server.join().unwrap();
    assert!(request.contains("only-memory-key"));
    assert!(!request.contains("read_file"));
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
    assert!(credentials.0.borrow().is_empty());
    assert!(manager.current_id.is_none());
    manager.execute(Command::CancelActivity).unwrap();
    assert!(manager.view().draft_probe.is_none());
}

#[tokio::test]
async fn sdk_provider_save_runs_background_directory_and_adds_profiles_without_apply() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    let (url, server) = local_response(
        serde_json::json!({"data":[{"id":"real-directory-id"}]}).to_string(),
        "application/json",
    );
    let mut service = manager.document().unwrap().models.services["deepseek"].clone();
    service.base_url = url;
    service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    service.auth = Authentication::LocalCredential {
        reference: "pending".to_owned(),
    };
    assert!(matches!(
        manager
            .execute_with_credentials(
                Command::SaveProvider(Box::new(ProviderEdit {
                    service: ServiceEdit {
                        expected_version: manager.snapshot.version(),
                        id: Some("deepseek".to_owned()),
                        service,
                        secret: Some("sdk-fake-key".to_owned()),
                        confirm_shared: true
                    },
                    model: None,
                })),
                &credentials
            )
            .unwrap(),
        Effect::ProviderSaved
    ));
    assert!(manager.view_with_credentials(&credentials).catalogs["deepseek"].loading);
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        if manager.collect_catalog_with_credentials(&credentials) {
            break;
        }
    }
    assert!(server.join().unwrap().starts_with("GET /v1/models"));
    assert!(
        manager
            .document()
            .unwrap()
            .models
            .profiles
            .values()
            .any(|p| p.model == "real-directory-id")
    );
    assert!(manager.current_id.is_none());
}

#[test]
fn draft_probe_queued_result_is_rejected_after_cancel_version_or_credential_change() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    for change in ["cancel", "version", "credential"] {
        let mut service = manager.document().unwrap().models.services["strata"].clone();
        service.auth = Authentication::LocalCredential {
            reference: "probe-scope".to_owned(),
        };
        credentials
            .0
            .borrow_mut()
            .insert("probe-scope".to_owned(), "captured-key".to_owned());
        let (sender, receiver) = tokio::sync::oneshot::channel();
        sender.send(Ok("测试通过".into())).unwrap();
        manager.draft_probe = Some(DraftProbeView {
            revision: 99,
            running: true,
            result: None,
        });
        manager.draft_probe_job = Some(DraftProbeJob {
            span: tracing::Span::current(),
            auth_service: service,
            auth: clew::ModelAuth::Bearer("captured-key".to_owned()),
            draft_secret: false,
            saved_service: Some((
                "strata".into(),
                manager.document().unwrap().models.services["strata"].clone(),
            )),
            revision: 99,
            cancellation: TurnCancellation::new(),
            receiver,
        });
        match change {
            "cancel" => {
                manager.execute(Command::CancelActivity).unwrap();
                assert!(manager.draft_probe.is_none());
                assert!(!manager.collect_draft_probe_with_credentials(&credentials));
            }
            "version" => {
                let mut document = manager.document().unwrap();
                document
                    .models
                    .profiles
                    .get_mut("strata")
                    .unwrap()
                    .display_name = Some("new name".to_owned());
                manager.save_document(&document).unwrap();
                assert!(manager.collect_draft_probe_with_credentials(&credentials));
                assert!(
                    clew::i18n::LocaleSnapshot::new("zh-Hans")
                        .unwrap()
                        .text(
                            manager
                                .draft_probe
                                .as_ref()
                                .unwrap()
                                .result
                                .as_ref()
                                .unwrap()
                        )
                        .contains("测试通过")
                );
            }
            _ => {
                credentials
                    .0
                    .borrow_mut()
                    .insert("probe-scope".to_owned(), "replacement-key".to_owned());
                assert!(manager.collect_draft_probe_with_credentials(&credentials));
                assert!(
                    clew::i18n::LocaleSnapshot::new("zh-Hans")
                        .unwrap()
                        .text(
                            manager
                                .draft_probe
                                .as_ref()
                                .unwrap()
                                .result
                                .as_ref()
                                .unwrap()
                        )
                        .contains("过期")
                );
            }
        }
    }
}

#[test]
fn background_sdk_directory_accepts_unrelated_label_change_and_preserves_saved_service() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    service.auth = Authentication::LocalCredential {
        reference: "sdk-scope".to_owned(),
    };
    credentials
        .0
        .borrow_mut()
        .insert("sdk-scope".to_owned(), "fake-key".to_owned());
    manager.save_document(&document).unwrap();
    let scope =
        crate::model_catalog::CatalogScope::of(&document.models.services["deepseek"], &credentials)
            .unwrap();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    sender
        .send(Ok(crate::model_catalog::parse(
            &serde_json::json!({"data":[{"id":"late-directory-model"}]}),
        )
        .unwrap()))
        .ok()
        .unwrap();
    manager.background_catalogs.push(CatalogJob {
        span: tracing::Span::current(),
        populate: true,
        service: "deepseek".to_owned(),
        version: manager.snapshot.version(),
        scope,
        cancellation: TurnCancellation::new(),
        receiver,
    });
    document
        .models
        .profiles
        .get_mut("strata")
        .unwrap()
        .display_name = Some("outside-update".to_owned());
    manager.save_document(&document).unwrap();
    assert!(manager.collect_catalog_with_credentials(&credentials));
    assert!(
        manager
            .document()
            .unwrap()
            .models
            .profiles
            .values()
            .any(|p| p.model == "late-directory-model")
    );
    assert!(!manager.catalog_errors.contains_key("deepseek"));
    assert_eq!(
        manager.memory.catalogs["deepseek"].models[0].id,
        "late-directory-model"
    );
    assert!(
        manager.document().unwrap().models.profiles["strata"] == document.models.profiles["strata"]
    );
    assert!(
        manager.document().unwrap().models.services["deepseek"]
            == document.models.services["deepseek"]
    );
}

#[tokio::test]
async fn draft_probe_freezes_credentials_once_and_binds_scope_to_the_wire_key() {
    struct RotatingCredentials(std::cell::Cell<u32>);
    impl CredentialStore for RotatingCredentials {
        fn read(&self, _: &str) -> Result<Option<String>, String> {
            let count = self.0.get() + 1;
            self.0.set(count);
            Ok(Some(format!("wire-key-{count}")))
        }
        fn create(&self, _: &str) -> Result<String, String> {
            panic!("probe must not persist");
        }
        fn delete(&self, _: &str) -> Result<(), String> {
            panic!("probe must not persist");
        }
    }
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = RotatingCredentials(std::cell::Cell::new(0));
    let answer = format!(
        "data: {}\n\ndata: [DONE]\n\n",
        serde_json::json!({"choices":[{"index":0,"delta":{"content":"391"},"finish_reason":"stop"}]})
    );
    let (url, server) = local_response(answer, "text/event-stream");
    let mut draft = provider_edit(&manager);
    draft.service.service.base_url = url;
    draft.service.service.auth = Authentication::LocalCredential {
        reference: "rotating".to_owned(),
    };
    manager
        .execute_with_credentials(
            Command::ProbeProvider {
                edit: Box::new(draft),
                revision: 10,
            },
            &credentials,
        )
        .unwrap();
    assert_eq!(credentials.0.get(), 1);
    assert!(
        manager.draft_probe_job.as_ref().unwrap().auth
            == clew::ModelAuth::Bearer("wire-key-1".to_owned())
    );
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        if manager.collect_draft_probe_with_credentials(&credentials) {
            break;
        }
    }
    assert!(server.join().unwrap().contains("wire-key-1"));
    assert!(
        clew::i18n::LocaleSnapshot::new("zh-Hans")
            .unwrap()
            .text(
                manager
                    .draft_probe
                    .as_ref()
                    .unwrap()
                    .result
                    .as_ref()
                    .unwrap()
            )
            .contains("过期")
    );
}

#[test]
fn draft_probe_refuses_external_file_change_before_network_start() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let draft = provider_edit(&manager);
    let mut changed = manager.document().unwrap();
    changed
        .models
        .profiles
        .get_mut("strata")
        .unwrap()
        .display_name = Some("external change".to_owned());
    fs::write(&fixture.path, serde_json::to_vec(&changed).unwrap()).unwrap();
    assert!(
        manager
            .execute_with_credentials(
                Command::ProbeProvider {
                    edit: Box::new(draft),
                    revision: 5
                },
                &FakeCredentials::default()
            )
            .is_err()
    );
    assert!(manager.draft_probe_job.is_none());
}

#[tokio::test]
async fn explicit_sdk_directory_retry_adds_profiles_without_configuration_overlay() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    let (url, server) = local_response(
        serde_json::json!({"data":[{"id":"retry-real-model"}]}).to_string(),
        "application/json",
    );
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    service.base_url = url;
    service.auth = Authentication::LocalCredential {
        reference: "retry-key".to_owned(),
    };
    credentials
        .0
        .borrow_mut()
        .insert("retry-key".to_owned(), "fake-sdk-key".to_owned());
    document
        .models
        .profiles
        .retain(|_, profile| profile.service != "deepseek");
    document.models.default_profile = None;
    manager.save_document(&document).unwrap();
    assert!(
        !manager
            .document()
            .unwrap()
            .models
            .profiles
            .values()
            .any(|profile| profile.service == "deepseek")
    );
    manager
        .execute_with_credentials(
            Command::DiscoverService("deepseek".to_owned()),
            &credentials,
        )
        .unwrap();
    assert!(manager.catalog_job.as_ref().unwrap().populate);
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        if manager.collect_catalog_with_credentials(&credentials) {
            break;
        }
    }
    assert!(server.join().unwrap().starts_with("GET /v1/models"));
    assert!(
        manager
            .document()
            .unwrap()
            .models
            .profiles
            .values()
            .any(|profile| profile.model == "retry-real-model")
    );
    assert!(manager.current_id.is_none());
    assert!(manager.document().unwrap().models.default_profile.is_none());
}

#[test]
fn startup_restores_last_success_without_default_but_explicit_and_default_have_priority() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut document = manager.accepted.clone().unwrap();
    document.models.default_profile = None;
    manager.save_document(&document).unwrap();
    assert!(manager.selection(None).unwrap().is_none());
    let snapshot = ModelSnapshot::prepare_with_credentials(
        manager.resolve("strata").unwrap(),
        &FakeCredentials::default(),
    )
    .unwrap();
    manager.remember_selection(&snapshot);
    let bytes = fs::read(&fixture.path).unwrap();
    drop(manager);
    let mut restored = fixture.management();
    assert_eq!(
        restored.selection(None).unwrap().unwrap().profile_name,
        "strata"
    );
    assert_eq!(
        restored
            .selection(Some("deepseek"))
            .unwrap()
            .unwrap()
            .profile_name,
        "deepseek"
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
    configure_default(&mut restored, "deepseek").unwrap();
    assert_eq!(
        restored.selection(None).unwrap().unwrap().profile_name,
        "deepseek"
    );
    document.models.profiles.remove("strata");
    restored.save_document(&document).unwrap();
    assert!(restored.selection(None).unwrap().is_none());
}
#[test]
fn custom_responses_capability_prefers_catalog_then_model_declaration_and_keeps_unknown() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let manager = fixture.management();
    let document = manager.accepted.as_ref().unwrap();
    let service = &document.models.services["strata"];
    let mut profile = document.models.profiles["strata-responses"].clone();
    let unknown = ModelManagement::capability_for(service, &profile, None);
    assert!(unknown.available);
    assert!(unknown.levels.is_empty());
    assert!(unknown.note.is_some());
    profile.responses_reasoning_levels = vec!["medium".into(), "high".into()];
    let declared = ModelManagement::capability_for(service, &profile, None);
    assert_eq!(declared.levels, ["medium", "high"]);
    assert!(declared.default_level.is_none());
    let actual = crate::model_catalog::parse(&serde_json::json!({"data":[{
        "id":profile.model, "effort":{"supported_levels":["low","xhigh"],"default_level":"low"}
    }]}))
    .unwrap();
    let catalog = ModelManagement::capability_for(service, &profile, Some(&actual[0]));
    assert_eq!(catalog.levels, ["low", "xhigh"]);
    assert_eq!(catalog.default_level.as_deref(), Some("low"));
    let chat = &document.models.profiles["strata"];
    assert!(!ModelManagement::capability_for(service, chat, None).available);
}

#[test]
fn memory_survives_restart_but_scopes_key_endpoint_backend_source_and_model_identity() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let credentials = FakeCredentials::default();
    credentials
        .0
        .borrow_mut()
        .insert("memory-ref".to_owned(), "fake-memory-secret-123".to_owned());
    let mut manager = fixture.management();
    let mut document = manager.accepted.clone().unwrap();
    let service = document.models.services.get_mut("strata").unwrap();
    service.auth = Authentication::LocalCredential {
        reference: "memory-ref".to_owned(),
    };
    service.reasoning = Some(clew::ReasoningDeclaration {
        dialect: clew::ReasoningDialect::Mimo,
        supported_levels: Vec::new(),
    });
    manager.save_document(&document).unwrap();
    let config_bytes = fs::read(&fixture.path).unwrap();
    let mut model = manager.resolve("strata").unwrap();
    model.reasoning = clew::ReasoningPolicy::Enabled { effort: None };
    let snapshot = ModelSnapshot::prepare_with_credentials(model.clone(), &credentials).unwrap();
    manager.remember_selection(&snapshot);
    let scope =
        crate::model_catalog::CatalogScope::of(&document.models.services["strata"], &credentials)
            .unwrap();
    let models=crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"cached-after-restart","context_length":131072,"max_output_tokens":8192}]})).unwrap();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    manager.catalog_job = Some(CatalogJob {
        span: tracing::Span::current(),
        populate: false,
        service: "strata".to_owned(),
        version: manager.snapshot.version(),
        scope,
        cancellation: TurnCancellation::new(),
        receiver,
    });
    sender.send(Ok(models)).ok();
    assert!(manager.collect_catalog_with_credentials(&credentials));
    let bytes = manager.store.load_model_state().unwrap().unwrap();
    let encoded = String::from_utf8(bytes.clone()).unwrap();
    assert!(
        !encoded.contains("fake-memory-secret-123")
            && !encoded.contains("memory-ref")
            && !encoded.contains("Bearer")
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), config_bytes);
    drop(manager);
    let mut restarted = fixture.management();
    assert_eq!(
        restarted.remembered_policy("strata", &credentials),
        Some(model.reasoning.clone())
    );
    assert_eq!(
        restarted.memory.catalogs["strata"].models[0].id,
        "cached-after-restart"
    );
    restarted.publish_current(
        Some(&restarted.resolve("strata").unwrap()),
        false,
        Some(&"mock assembly failure".into()),
    );
    assert_eq!(restarted.store.load_model_state().unwrap().unwrap(), bytes);
    let failed = ModelChoice {
        profile: "strata".to_owned(),
        version: restarted.snapshot.version(),
        reasoning: clew::ReasoningPolicy::Enabled {
            effort: Some("high".to_owned()),
        },
        new_thread: false,
    };
    assert!(restarted.resolve_choice(&failed).is_err());
    assert_eq!(restarted.store.load_model_state().unwrap().unwrap(), bytes);
    let scope =
        crate::model_catalog::CatalogScope::of(&document.models.services["strata"], &credentials)
            .unwrap();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let cancellation = TurnCancellation::new();
    cancellation.cancel();
    restarted.catalog_job = Some(CatalogJob {
        span: tracing::Span::current(),
        populate: false,
        service: "strata".to_owned(),
        version: restarted.snapshot.version(),
        scope,
        cancellation,
        receiver,
    });
    sender.send(Ok(Vec::new())).ok();
    assert!(restarted.collect_catalog_with_credentials(&credentials));
    assert_eq!(restarted.store.load_model_state().unwrap().unwrap(), bytes);
    credentials
        .0
        .borrow_mut()
        .insert("memory-ref".to_owned(), "rotated-fake-key".to_owned());
    assert!(
        restarted
            .remembered_policy("strata", &credentials)
            .is_none()
    );
    let rotated_scope =
        crate::model_catalog::CatalogScope::of(&document.models.services["strata"], &credentials)
            .unwrap();
    assert_ne!(
        restarted.memory.catalogs["strata"].scope,
        restarted
            .memory
            .catalog_scope(restarted.store.path(), "strata", &rotated_scope)
    );
    credentials
        .0
        .borrow_mut()
        .insert("memory-ref".to_owned(), "fake-memory-secret-123".to_owned());
    for variant in 0..6 {
        let mut changed = document.clone();
        match variant {
            0 => changed
                .models
                .services
                .get_mut("strata")
                .unwrap()
                .base_url
                .push_str("/other"),
            1 => {
                changed.models.services.get_mut("strata").unwrap().backend =
                    crate::app_config::ServiceBackend::MimoTokenPlanSdk
            }
            2 => changed
                .models
                .profiles
                .get_mut("strata")
                .unwrap()
                .model
                .push_str("-other"),
            3 => {
                let profile = changed.models.profiles.remove("strata").unwrap();
                changed
                    .models
                    .profiles
                    .insert("renamed-profile".to_owned(), profile);
            }
            4 => {
                let service = changed.models.services.remove("strata").unwrap();
                changed
                    .models
                    .services
                    .insert("renamed-service".to_owned(), service);
                for profile in changed.models.profiles.values_mut() {
                    if profile.service == "strata" {
                        profile.service = "renamed-service".to_owned();
                    }
                }
            }
            _ => {
                changed.models.profiles.get_mut("strata").unwrap().reasoning =
                    clew::ReasoningPolicy::ServiceDefault
            }
        }
        if variant == 1 {
            changed.models.services.get_mut("strata").unwrap().reasoning = None;
            changed
                .models
                .services
                .get_mut("strata")
                .unwrap()
                .extra_body = serde_json::json!({});
            for profile in changed
                .models
                .profiles
                .values_mut()
                .filter(|profile| profile.service == "strata")
            {
                profile.protocol = "chat_completions".to_owned();
            }
        }
        let mut candidate = fixture.management();
        candidate.save_document(&changed).unwrap();
        assert!(
            candidate
                .remembered_policy(
                    if variant == 3 {
                        "renamed-profile"
                    } else {
                        "strata"
                    },
                    &credentials
                )
                .is_none()
        );
        candidate.save_document(&document).unwrap();
    }
    let other = Fixture::new(Some(std::str::from_utf8(&config_bytes).unwrap()));
    let other_store = ConfigStore::new(&other.path, None).unwrap();
    other_store
        .save_model_state(&other_store.load().unwrap(), None, &bytes)
        .unwrap();
    assert!(
        other
            .management()
            .remembered_policy("strata", &credentials)
            .is_none()
    );
    let mut renamed = document.clone();
    renamed
        .models
        .profiles
        .get_mut("strata")
        .unwrap()
        .display_name = Some("新展示名".to_owned());
    renamed
        .models
        .services
        .get_mut("strata")
        .unwrap()
        .display_name = Some("新接入名称".to_owned());
    let mut candidate = fixture.management();
    candidate.save_document(&renamed).unwrap();
    assert_eq!(
        candidate.remembered_policy("strata", &credentials),
        Some(model.reasoning)
    );
}
#[test]
fn custom_deletion_rebuilds_corrupt_cache_without_losing_unrelated_state() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    manager.memory.preferences.insert(
        "deepseek".into(),
        crate::model_memory::Preference {
            scope: "scope".into(),
            policy: clew::ReasoningPolicy::Off,
        },
    );
    manager.persist_memory();
    manager
        .store
        .save_model_cache(&manager.snapshot, None, b"broken cache")
        .unwrap();
    manager
        .execute(Command::DisconnectService {
            service: "strata".into(),
        })
        .unwrap();
    assert!(manager.pending_memory_cleanup.is_empty());
    assert!(manager.memory_notice.is_none());
    let restored = fixture.management();
    assert!(restored.memory.preferences.contains_key("deepseek"));
    assert!(restored.memory.catalogs.is_empty());
    assert!(restored.memory_notice.is_none());
}
#[test]
fn catalog_cache_without_its_state_is_not_adopted() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    manager.memory.catalogs.insert(
        "strata".into(),
        crate::model_memory::Catalog {
            scope: "old-salt-scope".into(),
            models: Vec::new(),
            updated_at_unix_seconds: None,
        },
    );
    manager.persist_cache();
    let old_state = manager.memory.encode().unwrap();
    fs::remove_file(fixture.path.with_file_name("config.json.model-state.json")).unwrap();
    let restored = fixture.management();
    assert!(restored.memory.catalogs.is_empty());
    assert_ne!(restored.memory.encode().unwrap(), old_state);
}
#[test]
fn corrupt_or_missing_catalog_cache_preserves_model_state_and_salt() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    manager.memory.preferences.insert(
        "strata".into(),
        crate::model_memory::Preference {
            scope: "scope".into(),
            policy: clew::ReasoningPolicy::Off,
        },
    );
    manager.memory.last_selection = Some(crate::model_memory::LastSelection {
        profile: "strata".into(),
        scope: "scope".into(),
    });
    manager.persist_memory();
    let state = manager.memory.encode().unwrap();
    let value: serde_json::Value = serde_json::from_slice(&state).unwrap();
    assert!(value.get("catalogs").is_none());
    let cache: serde_json::Value =
        serde_json::from_slice(&manager.memory.encode_cache().unwrap()).unwrap();
    assert!(cache.get("salt").is_none());
    assert!(cache.get("preferences").is_none());
    assert!(cache.get("last_selection").is_none());
    manager
        .store
        .save_model_cache(&manager.snapshot, None, b"broken cache")
        .unwrap();
    let restored = fixture.management();
    assert_eq!(restored.memory.encode().unwrap(), state);
    assert!(restored.memory.catalogs.is_empty());
    assert!(restored.memory_notice.is_some());
    fs::remove_file(fixture.path.with_file_name("config.json.model-cache.json")).unwrap();
    let restored = fixture.management();
    assert_eq!(restored.memory.encode().unwrap(), state);
    assert!(restored.memory_notice.is_none());
}
#[test]
fn memory_corruption_and_write_failure_do_not_break_configuration_or_model_selection() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let manager = fixture.management();
    let config = fs::read(&fixture.path).unwrap();
    manager
        .store
        .save_model_state(&manager.snapshot, None, b"broken cache")
        .unwrap();
    drop(manager);
    let mut manager = fixture.management();
    assert!(
        manager
            .view()
            .memory_notice
            .as_ref()
            .map(test_text)
            .as_deref()
            .unwrap()
            .contains("损坏")
    );
    let snapshot = ModelSnapshot::prepare_with_credentials(
        manager.resolve("strata").unwrap(),
        &FakeCredentials::default(),
    )
    .unwrap();
    manager.remember_selection(&snapshot);
    assert!(manager.memory_notice.is_none());
    assert_eq!(fs::read(&fixture.path).unwrap(), config);
    fs::write(
        fixture.path.with_file_name("config.json.model-state.json"),
        b"another instance changed cache",
    )
    .unwrap();
    manager.remember_selection(&snapshot);
    assert_eq!(
        manager.memory_notice.as_ref().map(test_text),
        Some(test_text(messages::management_memory_unsaved()))
    );
    assert!(manager.resolve("strata").is_ok());
    assert_eq!(fs::read(&fixture.path).unwrap(), config);
    let bound = ConfigStore::new(&fixture.path, Some(&fixture.directory)).unwrap();
    let mut readonly = ModelManagement::new(bound, manager.snapshot.clone());
    readonly.remember_selection(&snapshot);
    assert!(readonly.memory_notice.is_some());
    assert!(readonly.resolve("strata").is_ok());
}

#[test]
fn working_thinking_is_committed_only_with_current_and_never_changes_startup_default() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut document = manager.accepted.clone().unwrap();
    document
        .models
        .services
        .get_mut("strata")
        .unwrap()
        .reasoning = Some(clew::ReasoningDeclaration {
        dialect: clew::ReasoningDialect::Mimo,
        supported_levels: Vec::new(),
    });
    manager.save_document(&document).unwrap();
    let original = fs::read(&fixture.path).unwrap();
    let default = manager
        .accepted
        .as_ref()
        .unwrap()
        .models
        .default_profile
        .clone();
    let choice = ModelChoice {
        profile: "strata".to_owned(),
        version: manager.snapshot.version(),
        reasoning: clew::ReasoningPolicy::Enabled { effort: None },
        new_thread: false,
    };
    let model = manager.resolve_choice(&choice).unwrap();
    assert!(!manager.memory.preferences.contains_key("strata"));
    let snapshot =
        ModelSnapshot::prepare_with_credentials(model.clone(), &FakeCredentials::default())
            .unwrap();
    manager.remember_selection(&snapshot);
    manager.publish_current(Some(&model), false, None);
    assert_eq!(
        manager
            .view()
            .rows
            .iter()
            .find(|row| row.id == "strata")
            .unwrap()
            .working_reasoning,
        choice.reasoning
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert_eq!(
        manager.accepted.as_ref().unwrap().models.default_profile,
        default
    );
    configure_default(&mut manager, "strata").unwrap();
    assert!(
        manager
            .resolve_choice(&choice)
            .err()
            .map(test_text)
            .unwrap()
            .contains("变化")
    );
}

#[test]
fn sdk_catalog_effort_drives_selector_and_rejects_obsolete_remembered_levels() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    credentials
        .0
        .borrow_mut()
        .insert("sdk-key".to_owned(), "fake-sdk-key".to_owned());
    let mut document = manager.document().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    service.auth = Authentication::LocalCredential {
        reference: "sdk-key".to_owned(),
    };
    service.base_url.clear();
    document.models.profiles.get_mut("deepseek").unwrap().model = "deepseek-flash".to_owned();
    manager.save_document(&document).unwrap();
    let mut model = manager.resolve("deepseek").unwrap();
    model.reasoning = clew::ReasoningPolicy::Enabled {
        effort: Some("high".to_owned()),
    };
    let snapshot = ModelSnapshot::prepare_with_credentials(model, &credentials).unwrap();
    manager.remember_selection(&snapshot);
    assert!(
        manager
            .remembered_policy("deepseek", &credentials)
            .is_some()
    );
    let scope =
        crate::model_catalog::CatalogScope::of(&document.models.services["deepseek"], &credentials)
            .unwrap();
    let models = crate::model_catalog::parse(&serde_json::json!({"data":[{
        "id": document.models.profiles["deepseek"].model,
        "effort": {"supported_levels":["max","low"],"default_level":"low"}
    }]}))
    .unwrap();
    manager.memory.catalogs.insert(
        "deepseek".to_owned(),
        crate::model_memory::Catalog {
            updated_at_unix_seconds: None,
            scope: manager
                .memory
                .catalog_scope(manager.store.path(), "deepseek", &scope),
            models,
        },
    );
    let view = manager.view_with_credentials(&credentials);
    assert_eq!(view.capabilities["deepseek"].levels, ["max", "low"]);
    assert_eq!(
        view.capabilities["deepseek"].default_level.as_deref(),
        Some("low")
    );
    assert!(test_text(&view.capabilities["deepseek"].source).contains("实际effort"));
    assert!(
        manager
            .remembered_policy("deepseek", &credentials)
            .is_none()
    );
    credentials
        .0
        .borrow_mut()
        .insert("sdk-key".to_owned(), "rotated-fake-key".to_owned());
    let view = manager.view_with_credentials(&credentials);
    assert_eq!(view.capabilities["deepseek"].levels, ["low", "high", "max"]);
    assert!(test_text(&view.capabilities["deepseek"].source).contains("文档回退"));
}

#[test]
fn catalog_failure_keeps_cache_and_cancellation_key_endpoint_version_reject_late_results() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    let original_service = manager.accepted.as_ref().unwrap().models.services["strata"].clone();
    let scope = crate::model_catalog::CatalogScope::of(&original_service, &credentials).unwrap();
    let models = crate::model_catalog::parse(
        &serde_json::json!({"data":[{"id":"cached","context_length":90000}]}),
    )
    .unwrap();
    manager.memory.catalogs.insert(
        "strata".to_owned(),
        crate::model_memory::Catalog {
            updated_at_unix_seconds: Some(123),
            scope: manager
                .memory
                .catalog_scope(manager.store.path(), "strata", &scope),
            models: models.clone(),
        },
    );
    for variant in 0..4 {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let token = TurnCancellation::new();
        let mut captured = scope.clone();
        let version = manager.snapshot.version();
        match variant {
            0 => {}
            1 => token.cancel(),
            2 => captured.endpoint.push_str("other"),
            3 => captured.auth = clew::ModelAuth::Bearer("changed-fake-key".to_owned()),
            _ => {
                configure_default(&mut manager, "strata").unwrap();
            }
        }
        manager.catalog_job = Some(CatalogJob {
            span: tracing::Span::current(),
            populate: false,
            service: "strata".to_owned(),
            version,
            scope: captured,
            cancellation: token,
            receiver,
        });
        sender
            .send(if variant == 0 {
                Err(Text::from("mock network unavailable").into())
            } else {
                Ok(Vec::new())
            })
            .ok();
        assert!(manager.collect_catalog_with_credentials(&credentials));
        assert_eq!(manager.memory.catalogs["strata"].models[0].id, "cached");
        assert!(manager.catalog_errors.contains_key("strata"));
        assert_eq!(
            manager.memory.catalogs["strata"].updated_at_unix_seconds,
            Some(123)
        );
    }
    assert_eq!(
        manager.memory.catalogs["strata"].models[0].context,
        Some(90000)
    );
}

#[test]
fn absent_or_broken_configuration_has_no_implicit_cloud_selection() {
    for contents in [None, Some("broken")] {
        let fixture = Fixture::new(contents);
        let mut manager = fixture.management();
        assert!(manager.selection(None).unwrap().is_none());
        assert!(manager.view().rows.is_empty());
        assert!(manager.current_id.is_none());
        assert!(configure_default(&mut manager, "missing").is_err());
        if contents.is_some() {
            assert!(manager.view().file_error.is_some());
            assert_eq!(fs::read_to_string(&fixture.path).unwrap(), "broken");
        } else {
            assert!(!fixture.path.exists());
        }
    }
}

#[test]
fn global_permission_default_save_preserves_configuration_and_rejects_external_changes() {
    use clew::approvals::ApprovalMode;
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    manager.set_current(Some("strata".to_owned()));
    let before = manager.document().unwrap();
    manager.set_permission_default(ApprovalMode::Auto).unwrap();
    let saved = fixture.management().document().unwrap();
    let mut expected = before;
    expected.permissions.mode = ApprovalMode::Auto;
    assert_eq!(
        serde_json::to_value(saved).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
    assert_eq!(manager.current_id.as_deref(), Some("strata"));
    fs::write(&fixture.path, "external change").unwrap();
    assert!(
        manager
            .set_permission_default(ApprovalMode::FullAccess)
            .is_err()
    );
    assert_eq!(
        manager.document().unwrap().permissions.mode,
        ApprovalMode::Auto
    );
    assert_eq!(
        fs::read_to_string(&fixture.path).unwrap(),
        "external change"
    );
}

#[test]
fn save_and_default_do_not_publish_current_and_rename_preserves_stable_references() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    manager.set_current(Some("strata".to_owned()));
    let mut draft = edit(&manager, "strata");
    draft.profile.display_name = Some("中文重命名 🚀".to_owned());
    manager
        .execute(Command::SaveProvider(Box::new(provider_from_model(draft))))
        .unwrap();
    configure_default(&mut manager, "deepseek").unwrap();
    let view = manager.view();
    let current = view.rows.iter().find(|row| row.current).unwrap();
    assert_eq!(current.id, "strata");
    assert_eq!(current.label, "中文重命名 🚀");
    assert_eq!(
        view.document
            .as_ref()
            .unwrap()
            .models
            .default_profile
            .as_deref(),
        Some("deepseek")
    );
    assert_eq!(
        view.document.unwrap().models.profiles["strata"].service,
        "strata"
    );
}

#[test]
fn shared_credential_replacement_requires_confirmation_even_when_service_fields_match() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut document = manager.accepted.clone().unwrap();
    document.models.services.get_mut("strata").unwrap().auth = Authentication::LocalCredential {
        reference: "old-key".to_owned(),
    };
    manager.save_document(&document).unwrap();
    let mut draft = edit(&manager, "strata");
    draft.secret = Some("fake-replacement-key".to_owned());
    let credentials = FakeCredentials::default();
    credentials
        .0
        .borrow_mut()
        .insert("old-key".to_owned(), "old-fake-key".to_owned());
    assert!(
        manager
            .execute_with_credentials(
                Command::SaveProvider(Box::new(provider_from_model(draft))),
                &credentials
            )
            .err()
            .unwrap()
            .kind()
            == ManagementErrorKind::SharedConfirmation
    );
    assert_eq!(credentials.0.borrow().len(), 1);
    let mut draft = edit(&manager, "strata");
    draft.secret = Some("fake-replacement-key".to_owned());
    draft.confirm_shared = true;
    manager
        .execute_with_credentials(
            Command::SaveProvider(Box::new(provider_from_model(draft))),
            &credentials,
        )
        .unwrap();
    assert_eq!(credentials.0.borrow().len(), 2);
    assert!(
        !fs::read_to_string(&fixture.path)
            .unwrap()
            .contains("fake-replacement")
    );
}

#[test]
fn switching_mimo_api_and_token_plan_requires_an_explicit_new_credential() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut document = manager.accepted.clone().unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::MimoApiSdk;
    service.base_url = String::new();
    service.auth = Authentication::LocalCredential {
        reference: "old-api-key-ref".to_owned(),
    };
    manager.save_document(&document).unwrap();
    let credentials = FakeCredentials::default();
    credentials
        .0
        .borrow_mut()
        .insert("old-api-key-ref".to_owned(), "fake-api-key".to_owned());
    let mut draft = edit(&manager, "deepseek");
    draft.service.backend = crate::app_config::ServiceBackend::MimoTokenPlanSdk;
    let mut provider = provider_from_model(draft);
    provider.model = None;
    assert!(
        manager
            .execute_with_credentials(Command::SaveProvider(Box::new(provider)), &credentials)
            .err()
            .unwrap()
            .kind()
            == ManagementErrorKind::InvalidConfiguration
    );
    assert_eq!(credentials.0.borrow().len(), 1);
    let mut draft = edit(&manager, "deepseek");
    draft.service.backend = crate::app_config::ServiceBackend::MimoTokenPlanSdk;
    draft.secret = Some("fake-token-plan-key".to_owned());
    let mut provider = provider_from_model(draft);
    provider.model = None;
    provider.service.confirm_shared = true;
    manager
        .execute_with_credentials(Command::SaveProvider(Box::new(provider)), &credentials)
        .unwrap();
    assert!(
        manager.accepted.as_ref().unwrap().models.services["deepseek"].backend
            == crate::app_config::ServiceBackend::MimoTokenPlanSdk
    );
    assert!(
        manager.accepted.as_ref().unwrap().models.services["deepseek"].auth
            != Authentication::LocalCredential {
                reference: "old-api-key-ref".to_owned()
            }
    );
}

#[test]
fn old_form_cannot_overwrite_a_background_accepted_version_and_auth_source_remains_explicit() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut draft = edit(&manager, "strata");
    draft.profile.display_name = Some("my draft".to_owned());
    let external = include_str!("../../config.example.json")
        .replace("qwen3.8-flash-next-iq2_xs", "external-model");
    fs::write(&fixture.path, &external).unwrap();
    manager.execute(Command::Reload).unwrap();
    assert!(
        manager
            .execute(Command::SaveProvider(Box::new(provider_from_model(draft))))
            .err()
            .unwrap()
            .kind()
            == ManagementErrorKind::VersionConflict
    );
    assert_eq!(fs::read_to_string(&fixture.path).unwrap(), external);
    let mut draft = edit(&manager, "strata");
    draft.service.auth = Authentication::BearerEnv {
        variable: "EXPLICIT_ENV".to_owned(),
    };
    draft.secret = Some("residual-fake-key".to_owned());
    assert!(
        manager
            .execute(Command::SaveProvider(Box::new(provider_from_model(draft))))
            .err()
            .unwrap()
            .kind()
            == ManagementErrorKind::InvalidConfiguration
    );
    assert_eq!(fs::read_to_string(&fixture.path).unwrap(), external);
}

#[test]
fn malformed_reload_preserves_accepted_settings_and_bound_repo_external_editor_is_rejected() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    fs::write(&fixture.path, "bad external change").unwrap();
    assert!(manager.execute(Command::Reload).is_err());
    assert_eq!(
        manager.resolve("strata").unwrap().model,
        "qwen3.8-flash-next-iq2_xs"
    );
    assert!(manager.view().file_error.is_some());
    let store = ConfigStore::new(&fixture.path, Some(&fixture.directory)).unwrap();
    let mut manager = ModelManagement::new(store, fixture.management().snapshot.clone());
    assert!(
        manager.execute(Command::OpenConfig).err().unwrap().kind()
            == ManagementErrorKind::WriteProtected
    );
    assert_eq!(
        fs::read_to_string(&fixture.path).unwrap(),
        "bad external change"
    );
}

#[test]
fn add_custom_model_reuses_schema_without_changing_default_current_or_tool_settings() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    manager.set_current(Some("strata".to_owned()));
    let mut draft = edit(&manager, "deepseek");
    draft.profile_id = None;
    draft.service_id = None;
    draft.profile.display_name = Some("通用自定义".to_owned());
    draft.profile.model = "any-vendor-model".to_owned();
    draft.service.base_url = "https://example.test/v1".to_owned();
    draft.service.auth = Authentication::BearerEnv {
        variable: "CUSTOM_PROVIDER_MISSING_KEY".to_owned(),
    };
    manager
        .execute(Command::SaveProvider(Box::new(provider_from_model(draft))))
        .unwrap();
    let view = manager.view();
    let added = view
        .rows
        .iter()
        .find(|row| row.label == "通用自定义")
        .unwrap();
    assert!(added.unavailable.is_some());
    assert!(!added.current);
    assert_eq!(manager.current_id.as_deref(), Some("strata"));
    assert_eq!(
        view.document
            .as_ref()
            .unwrap()
            .models
            .default_profile
            .as_deref(),
        Some("deepseek")
    );
    assert_eq!(manager.config().unwrap().parallel_tools(), None);
    assert_eq!(manager.config().unwrap().execution_capacity(), None);
}

#[test]
fn unreadable_reload_retains_old_view_but_requires_successful_reload_before_any_commit() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    fs::remove_file(&fixture.path).unwrap();
    fs::create_dir(&fixture.path).unwrap();
    assert!(manager.execute(Command::Reload).is_err());
    assert!(
        manager
            .view()
            .file_error
            .as_ref()
            .map(test_text)
            .as_deref()
            .unwrap()
            .contains("无法读取")
    );
    assert_eq!(
        manager.resolve("strata").unwrap().model,
        "qwen3.8-flash-next-iq2_xs"
    );
    assert!(manager.execute(Command::CreateEmpty).is_err());
    assert!(!fixture.path.with_extension("json.lock").exists());
    fs::remove_dir(&fixture.path).unwrap();
    fs::write(&fixture.path, include_str!("../../config.example.json")).unwrap();
    assert!(configure_default(&mut manager, "strata").is_err());
    manager.execute(Command::Reload).unwrap();
    configure_default(&mut manager, "strata").unwrap();
    assert!(manager.view().file_error.is_none());
}

#[test]
fn file_poll_accepts_new_valid_settings_without_publishing_a_new_running_model() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let active = manager.resolve("strata").unwrap();
    manager.publish_current(Some(&active), true, None);
    let external = include_str!("../../config.example.json")
        .replace("qwen3.8-flash-next-iq2_xs", "saved-new-model");
    fs::write(&fixture.path, external).unwrap();
    assert!(manager.poll());
    assert!(
        !manager
            .current_model
            .as_ref()
            .unwrap()
            .same_runtime_settings(&manager.resolve_working("strata").unwrap())
    );
    assert!(
        manager
            .current_model
            .as_ref()
            .unwrap()
            .model
            .contains("qwen3.8-flash-next-iq2_xs")
    );
    assert_eq!(manager.resolve("strata").unwrap().model, "saved-new-model");
}

#[test]
fn formatting_display_only_and_debug_policy_do_not_mark_runtime_pending() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    manager.set_debug_compact(true);
    let current = manager.resolve("strata").unwrap();
    assert_eq!(current.max_output_tokens, 4096);
    manager.publish_current(Some(&current), true, None);
    assert!(
        manager
            .current_model
            .as_ref()
            .unwrap()
            .same_runtime_settings(&manager.resolve_working("strata").unwrap())
    );
    let mut document = manager.accepted.clone().unwrap();
    document
        .models
        .profiles
        .get_mut("strata")
        .unwrap()
        .display_name = Some("new display name".to_owned());
    document.models.default_profile = Some("strata-responses".to_owned());
    fs::write(&fixture.path, serde_json::to_vec(&document).unwrap()).unwrap();
    assert!(manager.poll());
    let view = manager.view();
    assert!(
        manager
            .current_model
            .as_ref()
            .unwrap()
            .same_runtime_settings(&manager.resolve_working("strata").unwrap())
    );
    assert!(
        view.current_presentation
            .unwrap()
            .name
            .starts_with("new display name")
    );
}

#[test]
fn external_deletion_blocks_next_question_and_stale_confirmation_checks_the_actual_file() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let active = manager.resolve("strata").unwrap();
    manager.publish_current(Some(&active), true, None);
    let version = manager.view().version;
    let mut document = manager.accepted.clone().unwrap();
    document.models.profiles.remove("strata");
    fs::write(&fixture.path, serde_json::to_vec(&document).unwrap()).unwrap();
    assert!(
        manager
            .resolve_choice(&ModelChoice {
                profile: "strata-responses".to_owned(),
                version,
                reasoning: clew::ReasoningPolicy::Off,
                new_thread: false,
            })
            .is_err()
    );
    assert!(manager.can_submit().is_err());
    assert!(manager.view().current_invalid);
    assert!(
        manager
            .current_model
            .as_ref()
            .unwrap()
            .model
            .contains("qwen3.8")
    );
}

#[tokio::test]
async fn refresh_stale_catalogs_respects_ttl_deduplicates_and_keeps_errors_silent() {
    let fixture = Fixture::new(Some(
        r#"{
            "models": {
                "services": {
                    "glm": {
                        "backend": "glm_sdk",
                        "auth": { "type": "local_credential", "reference": "glm-ref" }
                    },
                    "custom": {
                        "backend": "custom",
                        "base_url": "https://example.invalid/v1",
                        "auth": { "type": "none" }
                    }
                },
                "profiles": {}
            }
        }"#,
    ));
    let credentials = FakeCredentials::default();
    credentials
        .0
        .borrow_mut()
        .insert("glm-ref".to_owned(), "sk-test".to_owned());
    let mut manager = fixture.management();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let service = manager.accepted.as_ref().unwrap().models.services["glm"].clone();
    let scope_obj = crate::model_catalog::CatalogScope::of(&service, &credentials).unwrap();
    let scope = manager
        .memory
        .catalog_scope(manager.store.path(), "glm", &scope_obj);

    // Fresh cache (< TTL) should not trigger refresh.
    manager.memory.catalogs.insert(
        "glm".to_owned(),
        crate::model_memory::Catalog {
            updated_at_unix_seconds: Some(now),
            scope: scope.clone(),
            models: Vec::new(),
        },
    );
    assert_eq!(
        manager.refresh_stale_catalogs_with_credentials(CATALOG_REFRESH_TTL, &credentials),
        0
    );

    // Expired cache (>= TTL) triggers one silent background refresh and deduplicates.
    manager
        .memory
        .catalogs
        .get_mut("glm")
        .unwrap()
        .updated_at_unix_seconds = Some(now.saturating_sub(CATALOG_REFRESH_TTL.as_secs() + 10));
    assert_eq!(
        manager.refresh_stale_catalogs_with_credentials(CATALOG_REFRESH_TTL, &credentials),
        1
    );
    assert_eq!(
        manager.refresh_stale_catalogs_with_credentials(CATALOG_REFRESH_TTL, &credentials),
        0
    );
    assert!(manager.silent_catalog_services.contains("glm"));

    // Wait for GLM bundled catalog job to complete and populate profiles.
    for _ in 0..50 {
        if manager.collect_catalog_with_credentials(&credentials) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(!manager.silent_catalog_services.contains("glm"));
    assert!(manager.catalog_errors.is_empty());
    assert!(
        !manager
            .accepted
            .as_ref()
            .unwrap()
            .models
            .profiles
            .is_empty()
    );

    // Silent failure does not populate catalog_errors.
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(Err(crate::access_diagnostics::RequestFailure::new(
        "network down",
        "model_access_network",
    )));
    manager.silent_catalog_services.insert("glm".to_owned());
    manager.background_catalogs.push(CatalogJob {
        span: tracing::Span::none(),
        populate: true,
        service: "glm".to_owned(),
        version: manager.snapshot.version(),
        scope: scope_obj,
        cancellation: TurnCancellation::new(),
        receiver: rx,
    });
    assert!(manager.collect_catalog_with_credentials(&credentials));
    assert!(manager.catalog_errors.is_empty());
}

#[test]
fn foundation_custom_rename_keeps_identity_and_native_models_can_be_added() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let original = manager.document().unwrap();
    let mut draft = edit(&manager, "strata");
    draft.service.display_name = Some("Renamed local endpoint".into());
    draft.confirm_shared = true;
    manager
        .execute(Command::SaveProvider(Box::new(provider_from_model(draft))))
        .unwrap();
    let doc = manager.document().unwrap();
    assert_eq!(doc.models.profiles["strata"].service, "strata");
    assert_eq!(
        doc.models.services["strata"].display_name.as_deref(),
        Some("Renamed local endpoint")
    );
    assert!(doc.models.services["strata"].auth == original.models.services["strata"].auth);
    // Configure a real fixed SDK; the example deepseek service is Custom.
    let mut doc = doc;
    let service = doc.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    service.base_url.clear();
    service.extra_body = serde_json::json!({});
    manager.save_document(&doc).unwrap();
    let mut draft = edit(&manager, "deepseek");
    draft.profile_id = None;
    draft.profile.model = "future-official-model".into();
    draft.profile.reasoning = clew::ReasoningPolicy::ServiceDefault;
    manager
        .execute(Command::SaveProvider(Box::new(provider_from_model(draft))))
        .unwrap();
    assert!(
        manager
            .document()
            .unwrap()
            .models
            .profiles
            .values()
            .any(|p| p.model == "future-official-model")
    );
}

#[test]
fn foundation_catalog_accepts_unrelated_config_change_and_retains_unsaved_memory() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let credentials = FakeCredentials::default();
    let scope = crate::model_catalog::CatalogScope::of(
        &manager.document().unwrap().models.services["strata"],
        &credentials,
    )
    .unwrap();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    manager.catalog_job = Some(CatalogJob {
        span: tracing::Span::current(),
        populate: false,
        service: "strata".into(),
        version: manager.snapshot.version(),
        scope,
        cancellation: TurnCancellation::new(),
        receiver,
    });
    let mut doc = manager.document().unwrap();
    doc.models
        .services
        .get_mut("deepseek")
        .unwrap()
        .display_name = Some("Unrelated edit".into());
    manager.save_document(&doc).unwrap();
    // A valid in-memory result survives an unavailable cache path.
    let cache = fixture.path.with_file_name("config.json.model-cache.json");
    if cache.exists() {
        fs::remove_file(&cache).unwrap();
    }
    fs::create_dir(&cache).unwrap();
    sender
        .send(Ok(crate::model_catalog::parse(
            &serde_json::json!({"data":[{"id":"new-model"}]}),
        )
        .unwrap()))
        .ok();
    assert!(manager.collect_catalog_with_credentials(&credentials));
    assert_eq!(manager.memory.catalogs["strata"].models[0].id, "new-model");
    assert!(!manager.catalog_errors.contains_key("strata"));
    assert!(manager.memory_notice.is_some());
    manager.reload_committed_catalogs();
    assert_eq!(manager.memory.catalogs["strata"].models[0].id, "new-model");
}

#[tokio::test]
async fn foundation_discovery_is_exclusive_per_service_not_global() {
    let (endpoint1, worker1) = local_response(
        r#"{"data":[{"id":"first-model"}]}"#.to_owned(),
        "application/json",
    );
    let (endpoint2, worker2) = local_response(
        r#"{"data":[{"id":"second-model"}]}"#.to_owned(),
        "application/json",
    );
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    let mut doc = manager.document().unwrap();
    let original = doc.models.services["strata"].clone();
    for (id, endpoint) in [("strata", endpoint1), ("second", endpoint2)] {
        let mut service = original.clone();
        service.base_url = endpoint;
        service.auth = Authentication::None;
        doc.models.services.insert(id.into(), service);
    }
    manager.save_document(&doc).unwrap();
    manager
        .execute(Command::DiscoverService("strata".into()))
        .unwrap();
    manager
        .execute(Command::DiscoverService("second".into()))
        .unwrap();
    for _ in 0..100 {
        manager.poll();
        if manager.catalog_job.is_none() && manager.background_catalogs.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    worker1.join().unwrap();
    worker2.join().unwrap();
    assert_eq!(
        manager.memory.catalogs["strata"].models[0].id,
        "first-model"
    );
    assert_eq!(
        manager.memory.catalogs["second"].models[0].id,
        "second-model"
    );
}

#[tokio::test]
async fn foundation_existing_oauth_login_does_not_resurrect_removed_binding() {
    let fixture = Fixture::new(Some(include_str!("../../config.example.json")));
    let mut manager = fixture.management();
    // An existing registration was selected, but its service was deleted while OAuth ran.
    manager.account_registration = Some("removed-registration".into());
    let before = manager.document().unwrap();
    manager.accounts.inject_login_result(
        "removed-registration",
        clew::siwc_auth::ConnectionStatus::Ready,
    );
    manager.collect_accounts();
    assert!(manager.document().unwrap().models.services == before.models.services);
    assert!(manager.background_catalogs.is_empty());
}
