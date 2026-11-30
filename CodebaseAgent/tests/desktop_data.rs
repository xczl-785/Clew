//! Real one-shot process; never inherit a real CBA home or provider credentials.
use codebase_agent::{ConversationCatalog, RepositoryBinding, local_data_root::LocalDataRoot};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

struct Case {
    dir: PathBuf,
    repo: PathBuf,
    other: PathBuf,
    root: LocalDataRoot,
}
impl Case {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cba-desktop-data-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        for name in ["home", "repo", "other"] {
            fs::create_dir_all(dir.join(name)).unwrap();
        }
        let dir = dir.canonicalize().unwrap();
        Self {
            repo: dir.join("repo"),
            other: dir.join("other"),
            root: LocalDataRoot::new(dir.join("home/.cba")),
            dir,
        }
    }
    fn call(&self, req: Value, success: bool) -> Value {
        self.call_with_env(req, success, &[])
    }
    fn call_with_env(&self, req: Value, success: bool, extra: &[(&str, &str)]) -> Value {
        let mut c = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
            .arg("desktop-data")
            .env_clear()
            .env("HOME", self.dir.join("home"))
            .env("USERPROFILE", self.dir.join("home"))
            .envs(extra.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        write!(c.stdin.take().unwrap(), "{req}").unwrap();
        let o = c.wait_with_output().unwrap();
        let data: Value =
            serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("bad JSON {e}: {:?}", o));
        assert_eq!(
            o.status.success(),
            success,
            "request={req}, response={data}"
        );
        data
    }
    fn cat(&self) -> ConversationCatalog {
        ConversationCatalog::with_data_root(&self.root, RepositoryBinding::new(&self.repo).unwrap())
            .unwrap()
    }
}
impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn append_rows(path: &std::path::Path, id: &str) {
    let mut f = fs::OpenOptions::new().append(true).open(path).unwrap();
    for (i, event) in [
        json!({"event":"turn_started"}),
        json!({"event":"user_message","content":"Original question"}),
        json!({"event":"assistant_message_committed","content":"Original answer"}),
        json!({"event":"turn_completed"}),
    ]
    .into_iter()
    .enumerate()
    {
        let mut row = event;
        for (k, v) in [
            ("schema_version", json!(1)),
            ("sequence", json!(i + 2)),
            ("thread_id", json!(id)),
            ("session_id", json!("s")),
            ("turn_id", json!(1)),
        ] {
            row[k] = v;
        }
        writeln!(f, "{row}").unwrap();
    }
}

#[test]
fn empty_project_and_settings_inspection_are_non_mutating() {
    let c = Case::new();
    assert_eq!(
        c.call(json!({"op":"projects"}), true),
        json!({"projects":[]})
    );
    assert_eq!(
        c.call(json!({"op":"list","repo":c.repo}), true),
        json!({"threads":[],"nextOffset":null})
    );
    assert_eq!(
        c.call(json!({"op":"owns","repo":c.repo,"id":"not-here"}), true)["exists"],
        false
    );
    assert_eq!(
        c.call(json!({"op":"settings","repo":c.repo}), true)["profiles"],
        json!([])
    );
    assert!(!c.root.path().exists());
}

#[test]
fn cwd_is_not_authority_read_while_writer_active_and_rename_use_native_title() {
    let c = Case::new();
    let cat = c.cat();
    let store = cat.create("desk-thread").unwrap();
    let path = store.path();
    append_rows(path, "desk-thread");
    let bytes = fs::read(path).unwrap();
    let time = fs::metadata(path).unwrap().modified().unwrap();
    assert_eq!(
        c.call(json!({"op":"projects"}), true),
        json!({"projects":[{"repo":c.repo}]})
    );
    assert_eq!(
        c.call(json!({"op":"list","repo":c.repo}), true)["threads"][0]["title"],
        "Original question"
    );
    assert_eq!(
        c.call(json!({"op":"owns","repo":c.repo,"id":"desk-thread"}), true)["exists"],
        true
    );
    assert_eq!(
        c.call(json!({"op":"owns","repo":c.other,"id":"desk-thread"}), true)["exists"],
        false
    );
    assert_eq!(
        c.call(
            json!({"op":"read","repo":c.other,"id":"desk-thread"}),
            false
        )["error"]["code"],
        "thread_not_found"
    );
    assert_eq!(
        c.call(
            json!({"op":"read","repo":c.repo,"id":"../desk-thread"}),
            false
        )["error"]["code"],
        "protected_path"
    );
    assert_eq!(
        c.call(
            json!({"op":"rename","repo":c.repo,"id":"desk-thread","title":"改名   后"}),
            true
        )["title"],
        "改名 后"
    );
    assert_eq!(cat.title(path).unwrap().as_deref(), Some("改名 后"));
    assert_eq!(
        c.call(
            json!({"op":"rename","repo":c.repo,"id":"desk-thread","title":""}),
            true
        )["title"],
        "Original question"
    );
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), time);
    let mut cursor = Value::Null;
    let mut pages = Vec::new();
    loop {
        let page = c.call(
            json!({"op":"read","repo":c.repo,"id":"desk-thread","before":cursor,"limit":1}),
            true,
        );
        assert_eq!(page["partialTail"], false);
        let mut rows = page["entries"].as_array().unwrap().clone();
        assert_eq!(rows.len(), 1);
        pages.push(rows.pop().unwrap());
        cursor = page["before"].clone();
        if cursor.is_null() {
            break;
        }
    }
    pages.reverse();
    assert!(
        pages
            .iter()
            .any(|e| e["kind"] == "user" && e["text"] == "Original question")
    );
    assert!(
        pages
            .iter()
            .any(|e| e["kind"] == "assistant" && e["text"] == "Original answer")
    );
    let mut tail = fs::OpenOptions::new().append(true).open(path).unwrap();
    tail.write_all(b"{\"event\":").unwrap();
    assert_eq!(
        c.call(json!({"op":"read","repo":c.repo,"id":"desk-thread"}), true)["partialTail"],
        true
    );
    assert!(fs::read(path).unwrap().ends_with(b"{\"event\":"));
}

#[test]
fn damaged_body_is_not_scanned_for_sidebar_and_bad_headers_are_not_imported() {
    let c = Case::new();
    let cat = c.cat();
    let store = cat.create("good-header").unwrap();
    cat.rename(store.path(), "Display only").unwrap();
    let mut f = fs::OpenOptions::new()
        .append(true)
        .open(store.path())
        .unwrap();
    writeln!(f, "not-json").unwrap();
    fs::write(
        cat.workspace_dir().join("malformed.jsonl"),
        vec![b'x'; 200_000],
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(store.path(), cat.workspace_dir().join("external.jsonl")).unwrap();
    let listed = c.call(json!({"op":"list","repo":c.repo}), true);
    let threads = listed["threads"].as_array().unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0]["title"], "Display only");
    assert_eq!(
        c.call(json!({"op":"read","repo":c.repo,"id":"good-header"}), false)["error"]["code"],
        "history_unavailable"
    );
    assert_eq!(
        c.call(json!({"op":"list","repo":c.repo,"limit":0}), false)["error"]["code"],
        "invalid_limit"
    );
}

#[test]
fn settings_are_allowlisted_cas_and_do_not_incidentally_apply_to_other_profiles() {
    let c = Case::new();
    fs::create_dir_all(c.root.path()).unwrap();
    let mut doc: Value = serde_json::from_str(include_str!("../config.example.json")).unwrap();
    doc["models"]["profiles"]["strata-responses"]["responses_reasoning_levels"] =
        json!(["low", "high"]);
    doc["models"]["profiles"]["strata"]["visible"] = json!(false);
    fs::write(c.root.config_path(), doc.to_string()).unwrap();
    let initial = c.call(json!({"op":"settings","repo":c.repo}), true);
    assert_eq!(initial["profiles"].as_array().unwrap().len(), 2);
    let text = initial.to_string();
    for omitted in [
        "DEEPSEEK_API_KEY",
        "127.0.0.1",
        "extra_body",
        "https://",
        "auth",
        "workspace_write",
    ] {
        assert!(!text.contains(omitted), "{omitted}");
    }
    let v = &initial["version"];
    assert_eq!(
        c.call(
            json!({"op":"setProfile","repo":c.repo,"profile":"strata","version":v}),
            false
        )["error"]["code"],
        "invalid_profile"
    );
    assert_eq!(c.call(json!({"op":"setReasoning","repo":c.repo,"profile":"strata-responses","effort":"max","version":v}),false)["error"]["code"],"undeclared_effort");
    let changed = c.call(
        json!({"op":"setProfile","repo":c.repo,"profile":"strata-responses","version":v}),
        true,
    );
    assert_eq!(changed["defaultProfile"], "strata-responses");
    assert_eq!(
        c.call(
            json!({"op":"setPermission","repo":c.repo,"mode":"auto","version":v}),
            false
        )["error"]["code"],
        "version_conflict"
    );
    let mode = c.call(
        json!({"op":"setPermission","repo":c.repo,"mode":"auto","version":changed["version"]}),
        true,
    );
    assert_eq!(mode["permission"], "auto");
    let r=c.call(json!({"op":"setReasoning","repo":c.repo,"profile":"strata-responses","effort":"high","version":mode["version"]}),true);
    let p = r["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "strata-responses")
        .unwrap();
    assert_eq!(p["reasoning"], json!({"mode":"enabled","effort":"high"}));
    assert_eq!(p["reasoningLevels"], json!(["low", "high"]));
    let disk: Value = serde_json::from_slice(&fs::read(c.root.config_path()).unwrap()).unwrap();
    assert_eq!(
        disk["models"]["services"]["deepseek"]["auth"],
        doc["models"]["services"]["deepseek"]["auth"]
    );
}

#[test]
fn sidebar_pages_cursor_and_limited_detail_never_return_the_whole_large_output() {
    use std::collections::HashSet;
    let c = Case::new();
    let cat = c.cat();
    for i in 0..65 {
        drop(cat.create(&format!("session-{i:02}")).unwrap());
    }
    let id = "session-00";
    let path = cat.workspace_dir().join(format!("{id}.jsonl"));
    let f = fs::OpenOptions::new().append(true).open(&path).unwrap();
    let mut out = std::io::BufWriter::new(f);
    let mut sequence = 1;
    for turn in 1..=96u64 {
        for row in [
            json!({"event":"turn_started"}),
            json!({"event":"user_message","content":format!("turn {turn}")}),
            json!({"event":"assistant_message_committed","content":if turn==96{"中".repeat(20_000)}else{"A".repeat(32768)}}),
            json!({"event":"turn_completed"}),
        ] {
            sequence += 1;
            let mut record = row;
            for (k, v) in [
                ("schema_version", json!(1)),
                ("sequence", json!(sequence)),
                ("thread_id", json!(id)),
                ("session_id", json!("fixture")),
                ("turn_id", json!(turn)),
            ] {
                record[k] = v;
            }
            writeln!(out, "{record}").unwrap();
        }
    }
    drop(out);
    let t = std::time::Instant::now();
    let first = c.call(json!({"op":"list","repo":c.repo,"limit":60}), true);
    let next = c.call(
        json!({"op":"list","repo":c.repo,"limit":60,"offset":first["nextOffset"]}),
        true,
    );
    assert_eq!(next["nextOffset"], Value::Null);
    let ids: HashSet<_> = first["threads"]
        .as_array()
        .unwrap()
        .iter()
        .chain(next["threads"].as_array().unwrap())
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 65);
    let list_ms = t.elapsed().as_millis();
    let t = std::time::Instant::now();
    let page = c.call(json!({"op":"read","repo":c.repo,"id":id,"limit":3}), true);
    assert!(page["before"].is_u64());
    assert_eq!(page["entries"].as_array().unwrap().len(), 3);
    let assistant = page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "assistant")
        .unwrap()["text"]
        .as_str()
        .unwrap();
    assert!(assistant.starts_with('中'));
    assert!(assistant.ends_with("[… truncated in preview]"));
    assert!(page.to_string().len() < 34_000);
    assert_eq!(page["sequence"], 1 + 96 * 4);
    eprintln!(
        "desktop-data synthetic: 65 thread headers, 2 list processes {list_ms}ms; {} bytes, selected tail {}ms, returned {} bytes",
        fs::metadata(path).unwrap().len(),
        t.elapsed().as_millis(),
        page.to_string().len()
    );
}

#[test]
fn credential_diagnostics_report_only_local_presence_not_account_or_service_readiness() {
    let c = Case::new();
    let req = json!({"op":"settings","repo":c.repo});
    let empty = c.call(req.clone(), true);
    assert_eq!(empty["diagnostic"], "no_visible_profile");
    assert_eq!(empty["profiles"], json!([]));
    assert!(!c.root.path().exists());
    fs::create_dir_all(c.root.path()).unwrap();
    let mut doc: Value = serde_json::from_str(include_str!("../config.example.json")).unwrap();
    const NAME: &str = "DESKTOP_TEST_FAKE_KEY";
    const VALUE: &str = "desktop-fixture-not-a-secret";
    const REF: &str = "reference-that-must-not-appear";
    doc["models"]["services"]["deepseek"]["auth"] = json!({"type":"bearer_env","variable":NAME});
    doc["models"]["services"]["keychain"] = json!({
        "base_url":"http://127.0.0.1:1/v1", "auth":{"type":"local_credential","reference":REF}
    });
    let mut secure = doc["models"]["profiles"]["strata"].clone();
    secure["service"] = json!("keychain");
    doc["models"]["profiles"]["secure"] = secure;
    fs::write(c.root.config_path(), doc.to_string()).unwrap();
    let status = |doc: &Value, id: &str| -> Value {
        doc["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()["credentialStatus"]
            .clone()
    };
    let absent = c.call(req.clone(), true);
    assert_eq!(absent["diagnostic"], "configured");
    assert_eq!(status(&absent, "deepseek"), "env_missing");
    assert_eq!(status(&absent, "strata"), "not_required");
    assert_eq!(status(&absent, "secure"), "unknown");
    assert_eq!(
        status(
            &c.call_with_env(req.clone(), true, &[(NAME, "   ")]),
            "deepseek"
        ),
        "env_missing"
    );
    let present = c.call_with_env(req, true, &[(NAME, VALUE)]);
    assert_eq!(status(&present, "deepseek"), "unverified");
    assert_eq!(present["version"], absent["version"]);
    let text = present.to_string();
    for field in [NAME, VALUE, REF, "base_url", "127.0.0.1", "ready", "auth"] {
        assert!(!text.contains(field), "unexpected projection of {field}");
    }
    assert_eq!(
        fs::read_to_string(c.root.config_path()).unwrap(),
        doc.to_string()
    );
}

#[test]
fn usage_projects_existing_main_thread_facts_without_mutating_or_joining_sessions() {
    let c = Case::new();
    let cat = c.cat();
    let s = cat.create("usage-root").unwrap();
    let path = s.path();
    let selected = json!({"op":"usage","repo":c.repo,"id":"usage-root"});
    let empty = c.call(selected.clone(), true);
    assert_eq!(empty["requests"], "0");
    assert_eq!(empty["last"], Value::Null);

    let mut f = fs::OpenOptions::new().append(true).open(path).unwrap();
    let mut seq = 1;
    for (session, cache) in [("first", Some(40)), ("after-resume", None)] {
        let sample = json!({
            "model": {"model": session, "service":"fixture"},
            "input_tokens":100,
            "cached_input_tokens":cache,
            "cache_write_input_tokens":10,
            "output_tokens": 5,
        });
        for (mut row, step) in [
            (json!({"event":"turn_started"}), None),
            (
                json!({"event":"model_usage_recorded","sample":sample}),
                Some(1),
            ),
            (json!({"event":"turn_completed"}), None),
        ] {
            seq += 1;
            for (key, value) in [
                ("schema_version", json!(1)),
                ("sequence", json!(seq)),
                ("thread_id", json!("usage-root")),
                ("session_id", json!(session)),
                ("turn_id", json!(1)),
            ] {
                row[key] = value;
            }
            if let Some(step) = step {
                row["step_id"] = json!(step);
            }
            writeln!(f, "{row}").unwrap();
        }
    }
    // A write in progress is not committed usage and must never be repaired.
    write!(f, "{{\"event\":\"model_usage_recorded\"").unwrap();
    drop(f);
    let original = fs::read(path).unwrap();
    let stats = c.call(selected, true);
    assert_eq!(
        stats,
        json!({
            "requests":"2","input":"200","cached":null,"cacheWrite":"20","output":"10",
            "last":{"model":"after-resume","input":"100","cached":null,"cacheWrite":"10","output":"5"},
            "historyIncomplete":false,"partialTail":true
        })
    );
    assert_eq!(fs::read(path).unwrap(), original);
    assert_eq!(
        c.call(
            json!({"op":"usage","repo":c.other,"id":"usage-root"}),
            false
        )["error"]["code"],
        "thread_not_found"
    );
    drop(cat.create("usage-sibling").unwrap());
    assert_eq!(
        c.call(
            json!({"op":"usage","repo":c.repo,"id":"usage-sibling"}),
            true
        )["requests"],
        "0"
    );
    let child = cat.workspace_dir().join("subagents/usage-child.jsonl");
    fs::create_dir(child.parent().unwrap()).unwrap();
    drop(
        codebase_agent::JsonlThreadStore::create_subagent(
            &child,
            "usage-child",
            cat.repository(),
            codebase_agent::subagent_context::SubagentOrigin::from_history(
                "usage-root",
                "fixture-reader",
                codebase_agent::subagent_context::ForkHistory::None,
                &[],
            )
            .unwrap(),
        )
        .unwrap(),
    );
    assert_eq!(
        c.call(
            json!({"op":"usage","repo":c.repo,"id":"usage-child"}),
            false
        )["error"]["code"],
        "thread_not_found"
    );
    let s = cat.create("usage-legacy").unwrap();
    let legacy = s.path().to_owned();
    drop(s);
    let mut header: Value = serde_json::from_slice(&fs::read(&legacy).unwrap()).unwrap();
    header.as_object_mut().unwrap().remove("usage_tracking");
    fs::write(&legacy, format!("{header}\n")).unwrap();
    let report = c.call(
        json!({"op":"usage","repo":c.repo,"id":"usage-legacy"}),
        true,
    );
    assert_eq!(report["historyIncomplete"], true);
    assert_eq!(report["last"], Value::Null);
}

#[test]
fn archive_bridge_respects_writer_and_can_preview_then_restore_original_history() {
    let c = Case::new();
    let cat = c.cat();
    let id = "archive-original";
    let writer = cat.create(id).unwrap();
    let path = writer.path().to_owned();
    append_rows(&path, id);
    let bytes = fs::read(&path).unwrap();
    let time = fs::metadata(&path).unwrap().modified().unwrap();
    let marker = path.with_extension("archive.json");
    let archive = json!({"op":"archive","repo":c.repo,"id":id});
    let restore = json!({"op":"restore","repo":c.repo,"id":id});

    assert_eq!(
        c.call(archive.clone(), false)["error"]["code"],
        "thread_active"
    );
    assert!(!marker.exists());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    drop(writer);

    for op in ["archive", "restore"] {
        assert_eq!(
            c.call(json!({"op":op,"repo":c.other,"id":id}), false)["error"]["code"],
            "thread_not_found"
        );
    }
    assert!(!marker.exists());
    assert_eq!(c.call(archive, true), json!({"id":id,"archived":true}));
    assert_eq!(cat.archived(&path), Ok(true));
    assert_eq!(
        c.call(json!({"op":"owns","repo":c.repo,"id":id}), false)["error"]["code"],
        "thread_archived"
    );
    let history = c.call(json!({"op":"read","repo":c.repo,"id":id}), true);
    assert_eq!(history["authority"], "read_only_snapshot");
    assert_eq!(history["archiveState"], "archived");
    assert!(
        history["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["text"] == "Original question")
    );
    assert_eq!(
        c.call(json!({"op":"projects"}), true),
        json!({"projects":[{"repo":c.repo}]})
    );
    assert_eq!(
        c.call(json!({"op":"list","repo":c.repo}), true),
        json!({"threads":[],"nextOffset":null})
    );

    // Real separate-process denial even if an older user-side client acquired
    // the original writer lock without understanding archive metadata.
    let legacy_writer = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path.with_extension("jsonl.lock"))
        .unwrap();
    legacy_writer.try_lock().unwrap();
    assert_eq!(
        c.call(restore.clone(), false)["error"]["code"],
        "thread_active"
    );
    assert_eq!(cat.archived(&path), Ok(true));
    drop(legacy_writer);
    assert_eq!(c.call(restore, true), json!({"id":id,"archived":false}));
    assert_eq!(
        c.call(json!({"op":"owns","repo":c.repo,"id":id}), true),
        json!({"exists":true})
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), time);
    let read = json!({"op":"read","repo":c.repo,"id":id});
    assert_eq!(c.call(read.clone(), true)["archiveState"], "active");
    assert!(codebase_agent::JsonlThreadStore::open(&path).is_ok());
    fs::write(&marker, b"bad marker").unwrap();
    let available_read = c.call(read, true);
    assert_eq!(available_read["archiveState"], "unavailable");
    assert_eq!(available_read["entries"], history["entries"]);
    assert_eq!(
        c.call(json!({"op":"owns","repo":c.repo,"id":id}), false)["error"]["code"],
        "invalid_archive_state"
    );
}

#[test]
fn archive_filter_pages_only_selected_headers_and_excludes_invalid_state() {
    let c = Case::new();
    let cat = c.cat();
    for (id, archived) in [
        ("active-1", false),
        ("active-2", false),
        ("archived-1", true),
        ("archived-2", true),
        ("bad-marker", false),
    ] {
        let s = cat.create(id).unwrap();
        let path = s.path().to_owned();
        drop(s);
        if archived {
            cat.archive(&path).unwrap();
        }
        // This deliberately unusable body must not degrade the list into a
        // history read. One native title makes the bounded title path evident.
        cat.rename(&path, id).unwrap();
        writeln!(
            fs::OpenOptions::new().append(true).open(&path).unwrap(),
            "broken body"
        )
        .unwrap();
        if id == "bad-marker" {
            fs::write(
                path.with_extension("archive.json"),
                br#"{"version":2,"thread_id":"bad-marker","archived":false}"#,
            )
            .unwrap();
        }
    }
    for selected in [false, true] {
        let first = c.call(
            json!({"op":"list","repo":c.repo,"archived":selected,"limit":1}),
            true,
        );
        assert_eq!(first["nextOffset"], 1);
        let second = c.call(json!({"op":"list","repo":c.repo,"archived":selected,"limit":1,"offset":first["nextOffset"]}), true);
        assert_eq!(second["nextOffset"], Value::Null);
        let a = first["threads"][0]["id"].as_str().unwrap();
        let b = second["threads"][0]["id"].as_str().unwrap();
        assert_ne!(a, b);
        let prefix = if selected { "archived-" } else { "active-" };
        assert!(a.starts_with(prefix) && b.starts_with(prefix));
    }
    for op in ["owns", "archive", "restore"] {
        assert_eq!(
            c.call(json!({"op":op,"repo":c.repo,"id":"bad-marker"}), false)["error"]["code"],
            "invalid_archive_state"
        );
    }
    assert_eq!(
        c.call(json!({"op":"list","repo":c.repo,"archived":"yes"}), false)["error"]["code"],
        "invalid_request"
    );
}

#[test]
fn archive_operations_do_not_initialize_a_missing_project() {
    let c = Case::new();
    for op in ["archive", "restore"] {
        assert_eq!(
            c.call(json!({"op":op,"repo":c.repo,"id":"not-found"}), false)["error"]["code"],
            "thread_not_found"
        );
    }
    assert_eq!(
        c.call(json!({"op":"list","repo":c.repo,"archived":true}), true),
        json!({"threads":[],"nextOffset":null})
    );
    assert!(!c.root.path().exists());
}

#[test]
fn catalog_revisions_detect_first_thread_and_metadata_without_reading_journals() {
    let c = Case::new();
    let mut request = json!({"op":"catalogRevision","repo":c.repo});
    let absent = c.call(request.clone(), true);
    assert!(absent["catalog"].as_str().is_some_and(|s| {
        s.len() == 64
            && s.bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
    }));
    assert_eq!(absent["project"], Value::Null);
    assert!(!c.root.path().exists());
    let global = c.call(json!({"op":"catalogRevision"}), true);
    assert_eq!(global["catalog"], absent["catalog"]);
    assert_eq!(global["project"], Value::Null);

    // A real TUI may create the application and project directories before
    // it writes the first thread. Unicode repository paths use the same binding.
    let unicode = c.dir.join("项目 for tools");
    fs::create_dir(&unicode).unwrap();
    request["repo"] = json!(unicode);
    let cat =
        ConversationCatalog::with_data_root(&c.root, RepositoryBinding::new(&unicode).unwrap())
            .unwrap();
    let empty = c.call(request.clone(), true);
    assert!(empty["project"].is_string());
    assert_eq!(empty, c.call(request.clone(), true));
    let threads_time = fs::metadata(c.root.threads_dir())
        .unwrap()
        .modified()
        .unwrap();

    let store = cat.create("first").unwrap();
    let thread = store.path().to_owned();
    drop(store);
    let first = c.call(request.clone(), true);
    assert_ne!(empty["catalog"], first["catalog"]);
    assert_ne!(empty["project"], first["project"]);
    assert_eq!(
        threads_time,
        fs::metadata(c.root.threads_dir())
            .unwrap()
            .modified()
            .unwrap()
    );
    cat.rename(&thread, "First title").unwrap();
    let titled = c.call(request.clone(), true);
    assert_ne!(first["project"], titled["project"]);
    cat.rename(&thread, "Same length").unwrap();
    let retitled = c.call(request.clone(), true);
    assert_ne!(titled["project"], retitled["project"]);
    cat.archive(&thread).unwrap();
    let archived = c.call(request.clone(), true);
    assert_ne!(retitled["project"], archived["project"]);
    cat.restore(&thread).unwrap();
    let restored = c.call(request.clone(), true);
    assert_ne!(archived["project"], restored["project"]);

    // A revision is deliberately about discoverable directory state; it is
    // not a stream/tail follower and cannot inspect this invalid JSON body.
    writeln!(
        fs::OpenOptions::new().append(true).open(&thread).unwrap(),
        "not JSON"
    )
    .unwrap();
    assert_eq!(restored, c.call(request, true));
}

#[test]
fn revision_scan_bounds_backpressure_instead_of_returning_a_partial_token() {
    let c = Case::new();
    fs::create_dir_all(c.root.threads_dir()).unwrap();
    for i in 0..=1024 {
        fs::create_dir(c.root.threads_dir().join(format!("{i:016x}"))).unwrap();
    }
    assert_eq!(
        c.call(json!({"op":"catalogRevision"}), false)["error"]["code"],
        "revision_limit"
    );
}

#[cfg(unix)]
#[test]
fn revision_ignores_untrusted_partition_links_and_rejects_linked_state_roots() {
    use std::os::unix::fs::symlink;
    let c = Case::new();
    fs::create_dir_all(c.root.threads_dir()).unwrap();
    let baseline = c.call(json!({"op":"catalogRevision"}), true);
    symlink(&c.other, c.root.threads_dir().join("0123456789abcdef")).unwrap();
    // A foreign linked partition is excluded entirely.
    assert_eq!(baseline, c.call(json!({"op":"catalogRevision"}), true));
    let real = c.dir.join("unused-threads");
    fs::rename(c.root.threads_dir(), &real).unwrap();
    symlink(&real, c.root.threads_dir()).unwrap();
    assert_eq!(
        c.call(json!({"op":"catalogRevision"}), false)["error"]["code"],
        "protected_path"
    );
}

#[test]
fn desktop_reasoning_enumerates_known_policies_and_uses_the_same_allowlist_for_cas() {
    let c = Case::new();
    fs::create_dir_all(c.root.path()).unwrap();
    let mut cfg: Value = serde_json::from_str(include_str!("../config.example.json")).unwrap();
    let template = cfg["models"]["profiles"]["strata-responses"].clone();
    let mut add = |id: &str, backend, model, initial, endpoint: Option<&str>| {
        let mut service = json!({"backend":backend,"auth":{"type":"none"}});
        if let Some(url) = endpoint {
            service["base_url"] = json!(url);
        }
        cfg["models"]["services"][id] = service;
        let mut profile = template.clone();
        profile["model"] = json!(model);
        profile["service"] = json!(id);
        profile["reasoning"] = initial;
        cfg["models"]["profiles"][id] = profile;
    };
    add(
        "native-openai",
        "openai_sdk",
        "gpt-6.1-sol",
        json!({"mode":"service_default"}),
        None,
    );
    add(
        "mimo-switch",
        "mimo_api_sdk",
        "mimo-v2.6-flash",
        json!({"mode":"off"}),
        None,
    );
    add(
        "kimi-forced",
        "kimi_sdk",
        "kimi-k3",
        json!({"mode":"service_default"}),
        None,
    );
    add(
        "unknown-openai",
        "openai_sdk",
        "unverified-model",
        json!({"mode":"service_default"}),
        None,
    );
    add(
        "other-endpoint",
        "openai_sdk",
        "gpt-6.1-sol",
        json!({"mode":"service_default"}),
        Some("https://fixture.invalid/v1"),
    );
    cfg["models"]["profiles"]["strata-responses"]["responses_reasoning_levels"] =
        json!(["low", "high"]);
    fs::write(c.root.config_path(), cfg.to_string()).unwrap();
    let snapshot = || c.call(json!({"op":"settings","repo":c.repo}), true);
    fn profile<'a>(snapshot: &'a Value, name: &str) -> &'a Value {
        snapshot["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == name)
            .unwrap()
    }
    fn choices(profile: &Value) -> Vec<&str> {
        profile["reasoningChoices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["value"].as_str().unwrap())
            .collect()
    }
    let ready = snapshot();
    assert_eq!(
        profile(&ready, "native-openai")["reasoningSource"],
        "official_reference"
    );
    assert_eq!(
        choices(profile(&ready, "native-openai")),
        vec!["service_default", "low", "medium", "high", "xhigh", "max"]
    );
    assert_eq!(
        choices(profile(&ready, "mimo-switch")),
        vec!["service_default", "none", "enabled"]
    );
    assert!(choices(profile(&ready, "kimi-forced")).contains(&"high"));
    assert!(!choices(profile(&ready, "kimi-forced")).contains(&"none"));
    assert_eq!(
        profile(&ready, "strata-responses")["reasoningSource"],
        "declared"
    );
    assert_eq!(
        choices(profile(&ready, "strata-responses")),
        vec!["service_default", "low", "high"]
    );
    for unknown in ["unknown-openai", "other-endpoint", "strata"] {
        assert_eq!(profile(&ready, unknown)["reasoningSource"], "unknown");
        assert!(choices(profile(&ready, unknown)).is_empty());
    }
    let original = fs::read(c.root.config_path()).unwrap();
    for (id, value) in [
        ("mimo-switch", "high"),
        ("kimi-forced", "none"),
        ("unknown-openai", "service_default"),
        ("other-endpoint", "xhigh"),
        ("native-openai", "4096"),
        ("strata-responses", "none"),
    ] {
        assert_eq!(c.call(json!({"op":"setReasoning","repo":c.repo,"profile":id,"effort":value,"version":ready["version"]}),false)["error"]["code"],"undeclared_effort");
        assert_eq!(fs::read(c.root.config_path()).unwrap(), original);
    }
    let enabled=c.call(json!({"op":"setReasoning","repo":c.repo,"profile":"mimo-switch","effort":"enabled","version":ready["version"]}),true);
    assert_eq!(
        profile(&enabled, "mimo-switch")["reasoning"],
        json!({"mode":"enabled"})
    );
    let high=c.call(json!({"op":"setReasoning","repo":c.repo,"profile":"native-openai","effort":"xhigh","version":enabled["version"]}),true);
    assert_eq!(
        profile(&high, "native-openai")["reasoning"],
        json!({"mode":"enabled","effort":"xhigh"})
    );
    let defaults=c.call(json!({"op":"setReasoning","repo":c.repo,"profile":"native-openai","effort":"service_default","version":high["version"]}),true);
    assert_eq!(
        profile(&defaults, "native-openai")["reasoning"],
        json!({"mode":"service_default"})
    );
    assert_eq!(defaults["defaultProfile"], ready["defaultProfile"]);
    assert_eq!(
        profile(&defaults, "strata-responses")["reasoning"],
        profile(&ready, "strata-responses")["reasoning"]
    );
}
