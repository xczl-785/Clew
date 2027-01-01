use super::*;
use crate::user_image::PreparedUserImage;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "cba-image-store-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("repo")).unwrap();
        Self(root)
    }
    fn store(&self) -> JsonlThreadStore {
        JsonlThreadStore::create(
            self.0.join("thread.jsonl"),
            "thread",
            &RepositoryBinding::new(self.0.join("repo")).unwrap(),
        )
        .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn image() -> PreparedUserImage {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[255, 0, 0, 255, 0, 0, 0, 255])
            .unwrap();
    }
    PreparedUserImage::prepare(&bytes).unwrap()
}
fn start(store: &mut JsonlThreadStore) {
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        )
        .unwrap();
}
fn submit(
    store: &mut JsonlThreadStore,
    refs: Vec<ImageAttachmentRef>,
) -> Result<(), ThreadStoreError> {
    store.append(
        "s",
        1,
        None,
        ThreadEvent::ImageUserMessageSubmitted {
            input_id: "input".into(),
            content: "retain text".into(),
            image_attachments: refs,
            selections: vec![],
        },
    )
}

#[test]
fn images_store_small_refs_and_explicitly_load_only_committed_owned_image() {
    let f = Fixture::new();
    let mut store = f.store();
    start(&mut store);
    let img = image();
    let refs = store.stage_user_images(std::slice::from_ref(&img)).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(images::directory(store.path()))
                .unwrap()
                .permissions()
                .mode()
                & 0o077,
            0
        );
        assert_eq!(
            fs::metadata(images::directory(store.path()).join(&refs[0].id))
                .unwrap()
                .permissions()
                .mode()
                & 0o077,
            0
        );
    }
    assert!(
        JsonlThreadStore::read_image_attachment(
            store.path(),
            store.repository(),
            "thread",
            &refs[0].id
        )
        .is_err()
    );
    submit(&mut store, refs.clone()).unwrap();
    let loaded = JsonlThreadStore::read_image_attachment(
        store.path(),
        store.repository(),
        "thread",
        &refs[0].id,
    )
    .unwrap();
    assert_eq!(loaded.bytes(), img.bytes());
    assert!(
        JsonlThreadStore::read_image_attachment(
            store.path(),
            store.repository(),
            "other",
            &refs[0].id
        )
        .is_err()
    );
    assert!(
        JsonlThreadStore::read_image_attachment(
            store.path(),
            store.repository(),
            "thread",
            "../outside"
        )
        .is_err()
    );
    fs::create_dir(f.0.join("other-repo")).unwrap();
    let other_repo = RepositoryBinding::new(f.0.join("other-repo")).unwrap();
    assert!(
        JsonlThreadStore::read_image_attachment(store.path(), &other_repo, "thread", &refs[0].id)
            .is_err()
    );
    let log = fs::read_to_string(store.path()).unwrap();
    assert!(log.contains("image_attachments"));
    assert!(!log.contains("data:image"));
    assert!(log.len() < 2048);
    let snapshot = store.read_handle().snapshot().unwrap();
    assert!(snapshot.entries.iter().any(|e|matches!(e,ThreadDisplayEntry::UserMessageWithImages{content,attachments} if content=="retain text"&&attachments==&refs)));
}

#[test]
fn images_missing_or_corrupt_blob_does_not_erase_text_or_lock_recovery() {
    for corrupt in [false, true] {
        let f = Fixture::new();
        let mut store = f.store();
        start(&mut store);
        let refs = store.stage_user_images(&[image()]).unwrap();
        submit(&mut store, refs.clone()).unwrap();
        store
            .append(
                "s",
                1,
                None,
                ThreadEvent::TurnCompleted { elapsed_ms: None },
            )
            .unwrap();
        let path = store.path().to_owned();
        let repo = store.repository().clone();
        drop(store);
        let blob = images::directory(&path).join(&refs[0].id);
        if corrupt {
            let mut bytes = fs::read(&blob).unwrap();
            let last = bytes.len() - 1;
            bytes[last] ^= 1;
            fs::write(&blob, bytes).unwrap()
        } else {
            fs::remove_file(&blob).unwrap()
        }
        assert!(
            JsonlThreadStore::read_image_attachment(&path, &repo, "thread", &refs[0].id).is_err()
        );
        let store = JsonlThreadStore::open(&path).unwrap();
        assert!(store.restored_history().entries().iter().any(|e| matches!(e,crate::history::HistoryEntry::UserMessageWithImages{content,..} if content=="retain text")));
    }
}

#[test]
fn images_uncertain_log_commit_keeps_blob_and_recovery_fact() {
    let f = Fixture::new();
    let mut store = f.store();
    start(&mut store);
    let refs = store.stage_user_images(&[image()]).unwrap();
    let path = store.path().to_owned();
    let handle = store.read_handle();
    let before = handle.snapshot().unwrap().sequence;
    store.inject_io_failure(0, fault_injection::IoFault::Sync);
    assert!(submit(&mut store, refs.clone()).is_err());
    assert_eq!(handle.snapshot().unwrap().sequence, before);
    assert!(store.stage_user_images(&[image()]).is_err());
    assert!(images::directory(&path).join(&refs[0].id).is_file());
    drop(store);
    let store = JsonlThreadStore::open(&path).unwrap();
    assert!(
        store
            .display_history()
            .iter()
            .any(|e| matches!(e, ThreadDisplayEntry::UserMessageWithImages { .. }))
    );
    assert!(images::directory(&path).join(&refs[0].id).is_file());
}

#[test]
fn images_append_rejects_unstaged_or_malformed_reference_and_old_text_stays_valid() {
    let f = Fixture::new();
    let mut store = f.store();
    start(&mut store);
    let mut reference = image().reference().clone();
    assert!(submit(&mut store, vec![reference.clone()]).is_err());
    reference.id = "../private".into();
    assert!(submit(&mut store, vec![reference]).is_err());
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::UserMessageSubmitted {
                input_id: "old".into(),
                content: "old text".into(),
            },
        )
        .unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    let path = store.path().to_owned();
    drop(store);
    assert!(
        JsonlThreadStore::open(path)
            .unwrap()
            .restored_history()
            .entries()
            .iter()
            .any(|e| matches!(e,crate::history::HistoryEntry::UserMessage(t) if t=="old text"))
    );
}

#[test]
fn images_archive_retains_and_permanent_delete_removes_owned_blobs() {
    let f = Fixture::new();
    let repo = RepositoryBinding::new(f.0.join("repo")).unwrap();
    let root = crate::local_data_root::LocalDataRoot::new(f.0.join("data"));
    let catalog = crate::ConversationCatalog::with_data_root(&root, repo.clone()).unwrap();
    let mut store = catalog.create("image-thread").unwrap();
    start(&mut store);
    let refs = store.stage_user_images(&[image()]).unwrap();
    submit(&mut store, refs.clone()).unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    let path = store.path().to_owned();
    drop(store);
    catalog.archive(&path).unwrap();
    assert!(
        JsonlThreadStore::read_image_attachment(&path, &repo, "image-thread", &refs[0].id).is_ok()
    );
    assert!(images::directory(&path).is_dir());
    assert_eq!(catalog.delete_archived(&path).unwrap(), None);
    assert!(!path.exists());
    assert!(!images::directory(&path).exists());
}

#[test]
fn images_checkpoint_preserves_only_small_current_input_and_missing_blob_is_degraded() {
    let f = Fixture::new();
    let mut store = f.store();
    start(&mut store);
    let refs = store.stage_user_images(&[image()]).unwrap();
    submit(&mut store, refs.clone()).unwrap();
    store
        .compact_with_skills_world_state_and_images(
            "summary".into(),
            true,
            vec![],
            Default::default(),
            None,
            vec![PreservedImageInput {
                content: "retain text".into(),
                attachments: refs.clone(),
            }],
        )
        .unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    let path = store.path().to_owned();
    drop(store);
    fs::remove_file(images::directory(&path).join(&refs[0].id)).unwrap();
    let store = JsonlThreadStore::open(&path).unwrap();
    assert!(
        matches!(store.restored_history().entries(),[crate::history::HistoryEntry::CompactionSummary(s),crate::history::HistoryEntry::UserMessageWithImages{content,attachments}] if s=="summary"&&content=="retain text"&&attachments==&refs)
    );
    assert!(!fs::read_to_string(&path).unwrap().contains("base64"));
}

#[test]
fn images_uncommitted_staged_blob_is_unavailable_then_pruned_on_safe_reopen() {
    let f = Fixture::new();
    let mut store = f.store();
    start(&mut store);
    let refs = store.stage_user_images(&[image()]).unwrap();
    store.fail_after_successful_appends(0);
    assert!(submit(&mut store, refs.clone()).is_err());
    let path = store.path().to_owned();
    drop(store);
    assert!(images::directory(&path).join(&refs[0].id).exists());
    let store = JsonlThreadStore::open(&path).unwrap();
    assert!(!images::directory(&path).join(&refs[0].id).exists());
    assert!(
        !store
            .display_history()
            .iter()
            .any(|e| matches!(e, ThreadDisplayEntry::UserMessageWithImages { .. }))
    );
}

#[cfg(unix)]
#[test]
fn images_allow_linked_storage_but_cleanup_never_deletes_its_target() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let mut store = f.store();
    start(&mut store);
    let outside = f.0.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("sentinel"), b"keep").unwrap();
    symlink(&outside, images::directory(store.path())).unwrap();
    let refs = store.stage_user_images(&[image()]).unwrap();
    assert!(images::read_blob(store.path(), &refs[0]).is_ok());
    images::cleanup_orphans(store.path(), &[]);
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 2);
    images::delete_owned(store.path()).unwrap();
    assert_eq!(fs::read(outside.join("sentinel")).unwrap(), b"keep");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 2);
}

#[test]
fn images_checkpoint_cannot_manufacture_an_unsubmitted_image_input() {
    let f = Fixture::new();
    let mut store = f.store();
    start(&mut store);
    let refs = store.stage_user_images(&[image()]).unwrap();
    let result = store.compact_with_skills_world_state_and_images(
        "summary".into(),
        true,
        vec![],
        Default::default(),
        None,
        vec![PreservedImageInput {
            content: "never submitted".into(),
            attachments: refs,
        }],
    );
    assert_eq!(result, Err(ThreadStoreError::InvalidRecord));
    assert!(
        !fs::read_to_string(store.path())
            .unwrap()
            .contains("image_compaction_checkpoint")
    );
}

#[test]
fn image_input_downshift_recovers_one_exact_input_and_old_sample_on_interruption() {
    use crate::history::HistoryEntry;
    use crate::skills::{SkillContext, SkillUse};

    let f = Fixture::new();
    let mut store = f.store();
    let old = SampledModelContext {
        model: crate::subagent_catalog::SavedModelIdentity {
            profile_name: "large-model-profile".into(),
            service_id: "fixture-service".into(),
            model: "large".into(),
            protocol: crate::model::ModelProtocol::Responses,
            reasoning: crate::model::ReasoningPolicy::Off,
        },
        input_capacity: 16_000,
    };
    let mut new = old.clone();
    new.model.profile_name = "small-model-profile".into();
    new.model.model = "small".into();
    new.input_capacity = 2_000;
    store
        .append(
            "old",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: Some(old.clone()),
            },
        )
        .unwrap();
    store
        .append(
            "old",
            1,
            Some(1),
            ThreadEvent::AssistantMessageCommitted {
                content: "previous sample".into(),
                assistant_state: Default::default(),
            },
        )
        .unwrap();
    store
        .append(
            "old",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: Some(new),
            },
        )
        .unwrap();
    let img = image();
    let refs = store.stage_user_images(std::slice::from_ref(&img)).unwrap();
    submit(&mut store, refs.clone()).unwrap();
    let skill = SkillContext {
        usage: SkillUse {
            id: "/fixture/method/SKILL.md".into(),
            name: "method".into(),
            source: "user".into(),
        },
        content: "selected skill".into(),
    };
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::SkillContexts {
                contexts: vec![skill.clone()],
            },
        )
        .unwrap();
    let retained = vec![
        HistoryEntry::UserMessageWithImages {
            content: "retain text".into(),
            attachments: refs.clone(),
        },
        HistoryEntry::SkillContext(skill.clone()),
    ];
    let path = store.path().to_owned();
    let before = fs::read(&path).unwrap();
    let mut invalid = retained.clone();
    invalid[0] = HistoryEntry::UserMessage("retain text".into());
    assert_eq!(
        store.compact_downshift("summary".into(), vec![], Default::default(), None, invalid),
        Err(ThreadStoreError::InvalidRecord)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(store.last_sampled_model(), Some(&old));

    store
        .compact_downshift(
            "summary".into(),
            vec![],
            Default::default(),
            None,
            retained.clone(),
        )
        .unwrap();
    assert_eq!(&store.restored_history().entries()[1..], &retained);
    assert_eq!(store.last_sampled_model(), Some(&old));
    let log = fs::read_to_string(&path).unwrap();
    assert_eq!(
        log.matches("\"event\":\"image_user_message_submitted\"")
            .count(),
        1
    );
    assert_eq!(
        log.matches("\"model_context\":\"pre_sampling_downshift\"")
            .count(),
        1
    );
    assert!(!log.contains("image_compaction_checkpoint") && !log.contains("base64"));

    // The new model did not sample. Reopening repairs only the interrupted turn,
    // keeps the exact input, and doesn't turn the selected small model into authority.
    drop(store);
    let reopened = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(&reopened.restored_history().entries()[1..], &retained);
    assert_eq!(reopened.last_sampled_model(), Some(&old));
    assert_eq!(
        reopened.recovery_events(),
        &[ThreadRecoveryEvent::InterruptedRecorded {
            interrupted_session_id: "s".into(),
            interrupted_turn_id: 1,
        }]
    );
    assert_eq!(
        JsonlThreadStore::read_image_attachment(
            &path,
            reopened.repository(),
            "thread",
            &refs[0].id,
        )
        .unwrap()
        .bytes(),
        img.bytes(),
    );
}
