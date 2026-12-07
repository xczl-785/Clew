//! Per-thread immutable image bytes. Durable events own references; this module
//! never inserts image bytes into JSONL or hydrates ordinary history reads.
use super::*;
use crate::user_image::{
    MAX_IMAGE_BYTES, MAX_IMAGES_PER_INPUT, MAX_INPUT_IMAGE_BYTES, PreparedUserImage,
};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) fn directory(thread: &Path) -> PathBuf {
    thread.with_extension("images")
}
fn io(error: std::io::Error) -> ThreadStoreError {
    ThreadStoreError::Io(error.kind())
}

fn valid_refs(refs: &[ImageAttachmentRef]) -> bool {
    !refs.is_empty()
        && refs.len() <= MAX_IMAGES_PER_INPUT
        && refs.iter().all(ImageAttachmentRef::is_valid)
        && refs.iter().map(|r| r.byte_len).sum::<usize>() <= MAX_INPUT_IMAGE_BYTES
}

pub(super) fn validate_event(event: &ThreadEvent) -> Result<(), ThreadStoreError> {
    let valid = match event {
        ThreadEvent::ImageUserMessageSubmitted {
            input_id,
            image_attachments,
            ..
        } => !input_id.trim().is_empty() && valid_refs(image_attachments),
        ThreadEvent::InputReplacement {
            image_attachments, ..
        } => image_attachments.is_empty() || valid_refs(image_attachments),
        ThreadEvent::ImageCompactionCheckpoint {
            model_context,
            pending_collaboration,
            skill_usage,
            world_state,
            preserved_images,
            ..
        } => {
            let mut ids = HashSet::new();
            *model_context != Some(ModelContextTransition::PreSamplingDownshift)
                && skill_usage.is_valid()
                && world_state
                    .as_ref()
                    .is_none_or(|s| s.full_update().is_valid())
                && pending_collaboration
                    .iter()
                    .all(|m| m.is_valid() && ids.insert(&m.id))
                && !preserved_images.is_empty()
                && preserved_images.len() <= MAX_IMAGES_PER_INPUT
                && preserved_images.iter().all(|m| valid_refs(&m.attachments))
                && preserved_images
                    .iter()
                    .map(|m| m.attachments.len())
                    .sum::<usize>()
                    <= MAX_IMAGES_PER_INPUT
                && preserved_images
                    .iter()
                    .flat_map(|m| &m.attachments)
                    .map(|r| r.byte_len)
                    .sum::<usize>()
                    <= MAX_INPUT_IMAGE_BYTES
        }
        _ => true,
    };
    if valid {
        Ok(())
    } else {
        Err(ThreadStoreError::InvalidRecord)
    }
}

// Only the exact sibling directory is owned. In particular, never follow a
// symlink supplied in app data to read, create or recursively remove elsewhere.
fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes()
            & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
            != 0
        {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

fn checked_directory(thread: &Path) -> Result<PathBuf, ThreadStoreError> {
    let dir = directory(thread);
    let meta = fs::symlink_metadata(&dir).map_err(io)?;
    if !meta.is_dir() || linked(&meta) {
        return Err(ThreadStoreError::InvalidRecord);
    }
    let parent = thread
        .parent()
        .ok_or(ThreadStoreError::InvalidRecord)?
        .canonicalize()
        .map_err(io)?;
    let actual = dir.canonicalize().map_err(io)?;
    if actual.parent() != Some(parent.as_path()) {
        return Err(ThreadStoreError::InvalidRecord);
    }
    Ok(actual)
}

fn ensure_directory(thread: &Path) -> Result<PathBuf, ThreadStoreError> {
    let dir = directory(thread);
    match fs::symlink_metadata(&dir) {
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(&dir).map_err(io)?;
            sync_directory(dir.parent().ok_or(ThreadStoreError::InvalidRecord)?)?;
        }
        Err(e) => return Err(io(e)),
    }
    checked_directory(thread)
}

fn sync_directory(path: &Path) -> Result<(), ThreadStoreError> {
    #[cfg(unix)]
    {
        File::open(path).map_err(io)?.sync_all().map_err(io)?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

pub(super) fn read_blob(
    thread: &Path,
    reference: &ImageAttachmentRef,
) -> Result<PreparedUserImage, ThreadStoreError> {
    if !reference.is_valid() {
        return Err(ThreadStoreError::InvalidRecord);
    }
    let dir = checked_directory(thread)?;
    let path = dir.join(&reference.id);
    let meta = fs::symlink_metadata(&path).map_err(io)?;
    if !meta.is_file() || linked(&meta) || meta.len() != reference.byte_len as u64 {
        return Err(ThreadStoreError::InvalidRecord);
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(&path).map_err(io)?;
    let opened = file.metadata().map_err(io)?;
    if !opened.is_file() || linked(&opened) || opened.len() != reference.byte_len as u64 {
        return Err(ThreadStoreError::InvalidRecord);
    }
    if path.canonicalize().map_err(io)?.parent() != Some(dir.as_path()) {
        return Err(ThreadStoreError::InvalidRecord);
    }
    let mut bytes = Vec::with_capacity(reference.byte_len);
    file.take(MAX_IMAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    let prepared =
        PreparedUserImage::from_prepared(&bytes).map_err(|_| ThreadStoreError::InvalidRecord)?;
    if prepared.reference() != reference {
        return Err(ThreadStoreError::InvalidRecord);
    }
    Ok(prepared)
}

impl JsonlThreadStore {
    /// Stage and sync under the existing single-writer lease. It is safe for a
    /// failed/uncertain subsequent message commit to retain these immutable blobs.
    pub(crate) fn stage_user_images(
        &mut self,
        images: &[PreparedUserImage],
    ) -> Result<Vec<ImageAttachmentRef>, ThreadStoreError> {
        if self.writer.is_none() {
            return Err(ThreadStoreError::Io(ErrorKind::BrokenPipe));
        }
        let refs = images
            .iter()
            .map(|i| i.reference().clone())
            .collect::<Vec<_>>();
        if !valid_refs(&refs) {
            return Err(ThreadStoreError::InvalidRecord);
        }
        let dir = ensure_directory(&self.path)?;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        for image in images {
            let reference = image.reference();
            let target = dir.join(&reference.id);
            if fs::symlink_metadata(&target).is_ok() {
                read_blob(&self.path, reference)?;
                continue;
            }
            let temporary = dir.join(format!(
                ".stage-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let result = (|| {
                let mut options = OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                let mut file = options.open(&temporary).map_err(io)?;
                file.write_all(image.bytes()).map_err(io)?;
                file.sync_all().map_err(io)?;
                drop(file);
                fs::rename(&temporary, &target).map_err(io)?;
                sync_directory(&dir)
            })();
            // The temporary path was never referenced. Do not delete final names
            // on an uncertain directory or later JSONL sync outcome.
            if result.is_err() {
                let _ = fs::remove_file(&temporary);
            }
            result?;
        }
        // Reaffirm entry durability even when this stage reused a file from a
        // previous attempt whose final directory sync was uncertain.
        sync_directory(&dir)?;
        Ok(refs)
    }

    /// Explicit one-image viewing. Scope is revalidated from the selected
    /// durable thread; knowing a hash/path is not sufficient to access bytes.
    pub fn read_image_attachment(
        path: impl AsRef<Path>,
        repository: &RepositoryBinding,
        thread_id: &str,
        ref_id: &str,
    ) -> Result<PreparedUserImage, ThreadStoreError> {
        let path = path.as_ref();
        const MAX_HISTORY_BYTES: u64 = 64 * 1024 * 1024;
        let mut bytes = Vec::new();
        File::open(path)
            .map_err(io)?
            .take(MAX_HISTORY_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(io)?;
        if bytes.len() as u64 > MAX_HISTORY_BYTES {
            return Err(ThreadStoreError::InvalidRecord);
        }
        // Validate scope and history against these same bytes. The current
        // display excludes a replaced input, but its original committed image
        // remains owned by this thread and viewable as historical evidence.
        let snapshot = read::display_snapshot(path, &bytes)?;
        if snapshot.thread_id != thread_id || &snapshot.repository != repository {
            return Err(ThreadStoreError::ThreadMismatch);
        }
        let (records, _) = parse_records(&bytes)?;
        let reference = records
            .iter()
            .find_map(|record| match &record.event {
                ThreadEvent::ImageUserMessageSubmitted {
                    image_attachments, ..
                }
                | ThreadEvent::InputReplacement {
                    image_attachments, ..
                } => image_attachments.iter().find(|r| r.id == ref_id),
                _ => None,
            })
            .ok_or(ThreadStoreError::NotFound)?;
        read_blob(path, reference)
    }
}

/// Called only under a thread writer lease after fully validated recovery.
/// Work is capped, and errors never turn readable text into a broken thread.
pub(super) fn cleanup_orphans(thread: &Path, records: &[ThreadRecord]) {
    let Ok(dir) = checked_directory(thread) else {
        return;
    };
    let referenced = records
        .iter()
        .flat_map(|r| match &r.event {
            ThreadEvent::ImageUserMessageSubmitted {
                image_attachments, ..
            }
            | ThreadEvent::InputReplacement {
                image_attachments, ..
            } => image_attachments
                .iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        })
        .collect::<HashSet<_>>();
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.take(256).flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let owned_name = (name.len() == 64
            && name
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
            || name.starts_with(".stage-");
        if owned_name && !referenced.contains(name) && entry.file_type().is_ok_and(|t| t.is_file())
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

pub(crate) fn delete_owned(thread: &Path) -> std::io::Result<()> {
    let dir = directory(thread);
    match fs::symlink_metadata(&dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
        Ok(m) if linked(&m) => {
            if m.is_dir() {
                fs::remove_dir(dir)
            } else {
                fs::remove_file(dir)
            }
        }
        Ok(_) => {
            checked_directory(thread).map_err(|_| std::io::Error::from(ErrorKind::InvalidData))?;
            fs::remove_dir_all(dir)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ConversationCatalog, TaskKind};

    fn image(color: u8) -> PreparedUserImage {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[color, 0, 0, 255])
                .unwrap();
        }
        PreparedUserImage::prepare(&bytes).unwrap()
    }

    #[test]
    fn image_checkpoint_preserves_multiple_inputs_without_expanding_turn_budget() {
        let input = |count| PreservedImageInput {
            content: "same text".into(),
            attachments: vec![image(1).reference().clone(); count],
        };
        let event = |preserved_images| ThreadEvent::ImageCompactionCheckpoint {
            compacted_through_sequence: 1,
            summary: "summary".into(),
            model_context: None,
            pending_collaboration: vec![],
            skill_usage: Default::default(),
            world_state: None,
            preserved_images,
        };
        assert!(validate_event(&event(vec![input(1), input(3)])).is_ok());
        assert!(validate_event(&event(vec![input(2), input(3)])).is_err());
        assert!(validate_event(&event(vec![])).is_err());
    }

    #[test]
    fn edited_images_keep_original_and_replacement_refs_but_not_uncommitted_blobs() {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let repository = RepositoryBinding::new(repo).unwrap();
        let catalog =
            ConversationCatalog::at(root.path().join("state"), repository.clone()).unwrap();
        let mut store = catalog.create("pictures").unwrap();
        let old = store.stage_user_images(&[image(10)]).unwrap();
        let new = store.stage_user_images(&[image(20)]).unwrap();
        let orphan = store.stage_user_images(&[image(30)]).unwrap();
        store
            .append(
                "s",
                1,
                None,
                ThreadEvent::TurnStarted {
                    task_kind: TaskKind::Regular,
                    sampled_model_context: None,
                },
            )
            .unwrap();
        store
            .append(
                "s",
                1,
                None,
                ThreadEvent::ImageUserMessageSubmitted {
                    input_id: "old-image".into(),
                    content: "".into(),
                    image_attachments: old.clone(),
                    selections: vec![],
                },
            )
            .unwrap();
        let anchor = EditInputAnchor {
            sequence: store.next_sequence - 1,
            input_id: "old-image".into(),
            session_id: "s".into(),
            turn_id: 1,
        };
        store
            .append(
                "s",
                1,
                None,
                ThreadEvent::TurnCompleted { elapsed_ms: None },
            )
            .unwrap();
        store
            .append(
                "s",
                2,
                None,
                ThreadEvent::InputReplacement {
                    anchor,
                    operation_id: "replace-image".into(),
                    input_id: "new-image".into(),
                    content: "".into(),
                    sampled_model_context: None,
                    image_attachments: new.clone(),
                    selections: vec![],
                },
            )
            .unwrap();
        store
            .append(
                "s",
                2,
                None,
                ThreadEvent::TurnCompleted { elapsed_ms: None },
            )
            .unwrap();
        let path = store.path().to_path_buf();
        assert_eq!(
            JsonlThreadStore::read_image_attachment(&path, &repository, "pictures", &orphan[0].id)
                .unwrap_err(),
            ThreadStoreError::NotFound
        );
        assert_eq!(
            JsonlThreadStore::read_image_attachment(&path, &repository, "peer", &old[0].id)
                .unwrap_err(),
            ThreadStoreError::ThreadMismatch
        );
        drop(store);
        // Cold open runs orphan cleanup against physical, not effective, ownership.
        let _reopened = JsonlThreadStore::open(&path).unwrap();
        for reference in [&old[0], &new[0]] {
            assert!(directory(&path).join(&reference.id).exists());
            assert_eq!(
                JsonlThreadStore::read_image_attachment(
                    &path,
                    &repository,
                    "pictures",
                    &reference.id
                )
                .unwrap()
                .reference(),
                reference
            );
        }
        assert!(!directory(&path).join(&orphan[0].id).exists());
    }

    #[test]
    fn replacement_ref_validation_allows_text_but_rejects_invalid_image() {
        let event = |image_attachments| ThreadEvent::InputReplacement {
            anchor: EditInputAnchor {
                sequence: 3,
                input_id: "old".into(),
                session_id: "s".into(),
                turn_id: 1,
            },
            operation_id: "edit".into(),
            input_id: "new".into(),
            content: "edited".into(),
            sampled_model_context: None,
            image_attachments,
            selections: vec![],
        };
        assert!(validate_event(&event(vec![])).is_ok());
        let mut reference = image(40).reference().clone();
        reference.id = "not-a-content-hash".into();
        assert_eq!(
            validate_event(&event(vec![reference])),
            Err(ThreadStoreError::InvalidRecord)
        );
    }
}
