//! Real one-shot process; never inherit a real Clew home or provider credentials.
use clew::{ConversationCatalog, RepositoryBinding, local_data_root::LocalDataRoot};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};

struct Case {
    dir: PathBuf,
    repo: PathBuf,
    other: PathBuf,
    root: LocalDataRoot,
}
impl Case {
    fn new() -> Self {
        static CASE_SEQUENCE: AtomicU64 = AtomicU64::new(0);
        // Multiple tests on macOS may observe the same wall-clock nanosecond.
        let dir = std::env::temp_dir().join(format!(
            "clew-desktop-data-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            CASE_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        for name in ["home", "repo", "other"] {
            fs::create_dir_all(dir.join(name)).unwrap();
        }
        let dir = dir.canonicalize().unwrap();
        Self {
            repo: dir.join("repo"),
            other: dir.join("other"),
            root: LocalDataRoot::new(dir.join("home/.clew")),
            dir,
        }
    }
    fn call(&self, req: Value, success: bool) -> Value {
        self.call_with_env(req, success, &[])
    }
    fn command(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_clew"));
        c.env_clear()
            .env("HOME", self.dir.join("home"))
            .env("USERPROFILE", self.dir.join("home"))
            .env("CLEW_CREDENTIAL_STORE", "file")
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1");
        #[cfg(windows)]
        if let Some(root) = std::env::var_os("SystemRoot") {
            c.env("SystemRoot", root);
        }
        c
    }
    fn call_with_env(&self, req: Value, success: bool, extra: &[(&str, &str)]) -> Value {
        let mut c = self
            .command()
            .arg("desktop-data")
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
fn project_file_completion_is_read_only_before_a_session() {
    let c = Case::new();
    fs::create_dir_all(c.root.path()).unwrap();
    fs::write(
        c.root.config_path(),
        json!({"permissions":{"denied":[c.repo.join("target-protected.txt")]}}).to_string(),
    )
    .unwrap();
    fs::write(c.repo.join(".gitignore"), "target-ignored.txt\n").unwrap();
    for file in [
        "target-visible.txt",
        "target-ignored.txt",
        "target-protected.txt",
    ] {
        fs::write(c.repo.join(file), "file contents should not be returned").unwrap();
    }
    let paths = |include_ignored| {
        let reply = c.call(json!({
            "op":"projectFileCandidates", "repo":c.repo, "query":"target", "includeIgnored":include_ignored
        }), true);
        reply["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["path"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(paths(false), ["target-visible.txt"]);
    assert_eq!(paths(true), ["target-ignored.txt", "target-visible.txt"]);
    assert!(!c.root.threads_dir().exists());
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
    let damaged = fs::read(store.path()).unwrap();
    let history = c.call(json!({"op":"read","repo":c.repo,"id":"good-header"}), true);
    assert_eq!(history["authority"], "read_only_snapshot");
    assert_eq!(history["compatibilityWarning"], true);
    assert_eq!(history["partialTail"], true);
    assert_eq!(history["sequence"], 1);
    assert_eq!(history["entries"], json!([]));
    assert_eq!(history["occupied"], true);
    assert_eq!(
        fs::read(store.path()).unwrap(),
        damaged,
        "read-only inspection must not truncate"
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
    assert_eq!(
        status(&absent, "secure"),
        if cfg!(any(windows, target_os = "macos")) {
            "protected_configured"
        } else {
            "unknown"
        }
    );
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
        let mut sample = json!({
            "model": {"model": session, "service":"fixture"},
            "input_tokens":100,
            "cached_input_tokens":cache,
            "cache_write_input_tokens":10,
            "output_tokens": 5,
        });
        if session == "after-resume" {
            sample["context"] = json!({
                "estimate": {"rules": 10, "tools": 20, "images": 30, "history": 40},
                "prefix": {"rules":"opaque-rules", "tools":"opaque-tools", "skills":"opaque-skills", "route":null,"checkpoint":"opaque-checkpoint"},
                "changes": ["tools", "checkpoint"]
            });
        }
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
            "historyIncomplete":false,"partialTail":true,
            "recent":[
              {"input":"100","cached":"40","cacheWrite":"10","output":"5","changes":null},
              {"input":"100","cached":null,"cacheWrite":"10","output":"5","changes":["tools","checkpoint"]}
            ],
            "context":{"rules":"10","tools":"20","images":"30","history":"40"}
        })
    );
    assert!(!stats.to_string().contains("opaque-"));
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
        clew::JsonlThreadStore::create_subagent(
            &child,
            "usage-child",
            cat.repository(),
            clew::subagent_context::SubagentOrigin::from_history(
                "usage-root",
                "fixture-reader",
                clew::subagent_context::ForkHistory::None,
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
    assert!(clew::JsonlThreadStore::open(&path).is_ok());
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
                br#"{"version":2,"thread_id":"wrong-thread","archived":false}"#,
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

#[test]
fn standalone_model_setup_bootstraps_without_project_preserves_scope_and_restores_backup() {
    let c = Case::new();
    let first = c.call(json!({"op":"modelSettings"}), true);
    assert_eq!(first["status"], "empty");
    assert_eq!(first["profiles"], json!([]));
    assert_eq!(first["canRestore"], false);
    assert_eq!(
        first["protectedStorage"],
        cfg!(any(windows, target_os = "macos"))
    );
    assert!(
        first["providers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["backend"] == "openai_sdk")
    );
    let providers = first["providers"].as_array().unwrap();
    for (backend, protocols, automatic) in [
        (
            "custom",
            json!(["chat_completions", "responses", "anthropic_messages"]),
            false,
        ),
        ("anthropic_sdk", json!(["anthropic_messages"]), false),
        (
            "gemini_developer",
            json!(["gemini_generate_content"]),
            false,
        ),
        (
            "deepseek_sdk",
            json!(["responses", "chat_completions"]),
            true,
        ),
    ] {
        let provider = providers
            .iter()
            .find(|provider| provider["backend"] == backend)
            .unwrap();
        assert_eq!(provider["protocols"], protocols, "{backend}");
        assert_eq!(provider["protocolAutomatic"], automatic, "{backend}");
    }
    assert!(
        !c.root.path().exists(),
        "reading setup on first launch is non-mutating"
    );

    let custom = json!({"backend":"custom","baseUrl":"http://127.0.0.1:49123/v1","model":"fixture-generate",
        "displayName":"First local fixture","protocol":"responses","auth":{"kind":"none"},"reasoningLevels":["low","high"]});
    let created = c.call(
        json!({"op":"saveModelSetup","version":first["version"],"draft":custom}),
        true,
    );
    let id = created["savedProfileId"].as_str().unwrap();
    let service = created["services"][0]["id"].as_str().unwrap();
    assert!(
        created["defaultProfile"].is_null(),
        "first save must not set a default"
    );
    let unselected = c.call(json!({"op":"settings","repo":c.repo}), true);
    assert!(
        unselected["workingModel"].is_null(),
        "an available model is not an implicit choice"
    );
    assert_eq!(unselected["profiles"][0]["id"], id);
    assert_eq!(created["services"][0]["authKind"], "none");
    assert_eq!(
        created["profiles"][0]["reasoning"],
        json!({"mode":"service_default"})
    );
    assert_eq!(
        created["profiles"][0]["reasoningLevels"],
        json!(["low", "high"])
    );
    assert_eq!(created["profiles"][0]["contextWindowTokens"], 262_144);
    assert_eq!(created["profiles"][0]["maxOutputTokens"], 32768);
    let old = fs::read(c.root.config_path()).unwrap();
    assert_eq!(
        c.call(
            json!({"op":"saveModelSetup","version":first["version"],"draft":custom}),
            false
        )["error"]["code"],
        "version_conflict"
    );
    assert_eq!(old, fs::read(c.root.config_path()).unwrap());

    let chosen = c.call(json!({"op":"saveModelSetup","version":created["version"],"draft":{
        "profileId":id,"serviceId":service,"model":"fixture-generate","protocol":"responses","auth":{"kind":"keep"},"makeDefault":true
    }}), true);
    assert_eq!(chosen["defaultProfile"], id);
    assert_eq!(
        c.call(json!({"op":"settings","repo":c.repo}), true)["workingModel"]["profile"],
        id
    );
    let extra = json!({"serviceId":service,"model":"other-fixture","protocol":"chat_completions","auth":{"kind":"keep"},
        "contextWindowTokens":32768,"maxOutputTokens":2048,"displayName":"Other profile"});
    let extra = c.call(
        json!({"op":"saveModelSetup","version":chosen["version"],"draft":extra}),
        true,
    );
    let second = extra["savedProfileId"].as_str().unwrap();
    assert_eq!(extra["profiles"].as_array().unwrap().len(), 2);
    assert_eq!(extra["defaultProfile"], id);
    let bytes = fs::read(c.root.config_path()).unwrap();
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    let budget = &document["models"]["profiles"][second];
    assert_eq!(budget["context_window_tokens"], 32768);
    assert_eq!(budget["max_output_tokens"], 2048);
    assert_eq!(budget["output_reserve_tokens"], 2048);
    assert_eq!(budget["compact_threshold_tokens"], 24576);
    // A genuine zero-input budget remains invalid and cannot replace the
    // previously accepted configuration.
    assert_eq!(
        c.call(
            json!({"op":"saveModelSetup","version":extra["version"],"draft":{
                "profileId":second,"serviceId":service,"model":"other-fixture",
                "protocol":"chat_completions","auth":{"kind":"keep"},
                "contextWindowTokens":2048,"maxOutputTokens":2048
            }}),
            false
        )["error"]["code"],
        "invalid_model_setup"
    );
    assert_eq!(fs::read(c.root.config_path()).unwrap(), bytes);
    let change_shared = json!({"profileId":second,"serviceId":service,"baseUrl":"http://127.0.0.1:49124/v1",
        "model":"other-fixture","protocol":"chat_completions","auth":{"kind":"keep"}});
    assert_eq!(
        c.call(
            json!({"op":"saveModelSetup","version":extra["version"],"draft":change_shared}),
            false
        )["error"]["code"],
        "shared_service_confirmation"
    );
    let edited_extra = c.call(json!({"op":"saveModelSetup","version":extra["version"],"draft":{
        "profileId":second,"serviceId":service,"model":"other-fixture","displayName":"Updated other profile",
        "protocol":"chat_completions","auth":{"kind":"keep"},"makeDefault":false,
        "contextWindowTokens":2048,"maxOutputTokens":1024
    }}), true);
    assert_eq!(
        edited_extra["defaultProfile"], id,
        "editing B must preserve A"
    );
    // Reserve previously tracked output, so editing to a smaller valid budget
    // must not leave the former reserve consuming the new entire context.
    let document: Value = serde_json::from_slice(&fs::read(c.root.config_path()).unwrap()).unwrap();
    let budget = &document["models"]["profiles"][second];
    assert_eq!(budget["context_window_tokens"], 2048);
    assert_eq!(budget["max_output_tokens"], 1024);
    assert_eq!(budget["output_reserve_tokens"], 1024);
    assert_eq!(budget["compact_threshold_tokens"], 819);
    let reason = c.call(
        json!({"op":"setReasoning","version":edited_extra["version"],"profile":id,"effort":"high"}),
        true,
    );
    assert_eq!(
        reason["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap()["reasoning"],
        json!({"mode":"enabled","effort":"high"})
    );
    let change = c.call(
        json!({"op":"setProfile","version":reason["version"],"profile":second}),
        true,
    );
    assert_eq!(change["defaultProfile"], second);
    assert_eq!(
        change["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == second)
            .unwrap()["maxOutputTokens"],
        1024
    );
    assert!(!c.root.threads_dir().exists(), "setup cannot open a writer");

    fs::write(c.root.config_path(), b"synthetic corruption").unwrap();
    let damaged = c.call(json!({"op":"modelSettings"}), true);
    assert_eq!(damaged["status"], "invalid");
    assert_eq!(damaged["canRestore"], true);
    assert!(!damaged.to_string().contains("synthetic corruption"));
    assert_eq!(
        c.call(
            json!({"op":"restoreModelConfig","version":change["version"]}),
            false
        )["error"]["code"],
        "version_conflict"
    );
    let restored = c.call(
        json!({"op":"restoreModelConfig","version":damaged["version"]}),
        true,
    );
    assert_eq!(restored["status"], "configured");
    assert_eq!(restored["defaultProfile"], id);
    assert_eq!(
        fs::read(c.root.path().join("config.json.rejected")).unwrap(),
        b"synthetic corruption"
    );
}

#[test]
fn standalone_provider_forms_allow_env_reference_but_never_reveal_secret_or_move_saved_auth() {
    let c = Case::new();
    let first = c.call(json!({"op":"modelSettings"}), true);
    let raw = "synthetic-secret-never-echo-this";
    let cfg = c.call_with_env(
        json!({"op":"saveModelSetup","version":first["version"],"draft":{
            "backend":"openai_sdk","model":"gpt-6.1-sol","protocol":"responses",
            "auth":{"kind":"environment","variable":"CLEW_FAKE_AUTH_ENV"}
        }}),
        true,
        &[("CLEW_FAKE_AUTH_ENV", raw)],
    );
    assert_eq!(cfg["services"][0]["baseUrl"], "https://api.openai.com/v1/");
    assert_eq!(cfg["services"][0]["authKind"], "environment");
    assert_eq!(cfg["profiles"][0]["credentialStatus"], "unverified");
    for undisclosed in [raw, "CLEW_FAKE_AUTH_ENV"] {
        assert!(!cfg.to_string().contains(undisclosed));
    }
    let old = fs::read(c.root.config_path()).unwrap();
    assert!(!String::from_utf8_lossy(&old).contains(raw));
    let wrong=c.call(json!({"op":"saveModelSetup","version":cfg["version"],"draft":{
        "backend":"openai_sdk","baseUrl":"https://not-the-official.invalid/v1","model":"gpt-6.1-sol","protocol":"responses",
        "auth":{"kind":"environment","variable":"CLEW_FAKE_AUTH_ENV"}
    }}),false);
    assert_eq!(wrong["error"]["code"], "invalid_model_setup");
    let custom=c.call(json!({"op":"saveModelSetup","version":cfg["version"],"draft":{
        "backend":"custom","baseUrl":"https://existing.invalid/v1","model":"custom-local-label","protocol":"responses",
        "auth":{"kind":"environment","variable":"CLEW_FAKE_AUTH_ENV"}
    }}),true);
    let edit = |base_url: &str, protocol: &str| {
        json!({"op":"saveModelSetup","version":custom["version"],"draft":{
            "profileId":custom["savedProfileId"],"baseUrl":base_url,"model":"custom-local-label","protocol":protocol,
            "auth":{"kind":"keep"}
        }})
    };
    for rejected in [
        edit("https://different.invalid/v1", "responses"),
        edit("https://existing.invalid/v1", "chat_completions"),
    ] {
        assert_eq!(
            c.call(rejected, false)["error"]["code"],
            "invalid_model_setup"
        );
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let before = fs::read(c.root.config_path()).unwrap();
        let reject=c.call(json!({"op":"saveModelSetup","version":custom["version"],"draft":{
            "backend":"custom","baseUrl":"https://proposed.invalid/v1","model":"protected-unavailable","protocol":"responses",
            "auth":{"kind":"protected","secret":raw}
        }}),false);
        assert_eq!(reject["error"]["code"], "protected_credential_unsupported");
        assert!(!reject.to_string().contains(raw));
        assert_eq!(fs::read(c.root.config_path()).unwrap(), before);
    }
    assert!(!c.root.threads_dir().exists());
}

#[test]
fn standalone_projection_does_not_open_protected_store_or_reveal_unsafe_legacy_endpoints() {
    let c = Case::new();
    let first = c.call(json!({"op":"modelSettings"}), true);
    let created = c.call(json!({"op":"saveModelSetup","version":first["version"],"draft":{
        "backend":"custom","baseUrl":"https://temporary.invalid/v1","model":"legacy","protocol":"responses","auth":{"kind":"none"}
    }}),true);
    let service = created["services"][0]["id"].as_str().unwrap();
    let id = created["savedProfileId"].as_str().unwrap();
    let mut raw: Value = serde_json::from_slice(&fs::read(c.root.config_path()).unwrap()).unwrap();
    let reference = "synthetic-unused-protected-dto-reference";
    raw["models"]["services"][service]["auth"] =
        json!({"type":"local_credential","reference":reference});
    raw["models"]["services"][service]["base_url"] = json!("http://localhost:49123/v1");
    let bytes = serde_json::to_vec(&raw).unwrap();
    fs::write(c.root.config_path(), &bytes).unwrap();
    let state = c.call(json!({"op":"modelSettings"}), true);
    assert_eq!(state["status"], "configured");
    assert_eq!(state["services"][0]["baseUrl"], "");
    assert_eq!(state["services"][0]["probeAvailable"], false);
    let expected = if cfg!(any(windows, target_os = "macos")) {
        "protected_configured"
    } else {
        "unknown"
    };
    assert_eq!(state["profiles"][0]["credentialStatus"], expected);
    assert!(!state.to_string().contains(reference));
    assert_eq!(
        c.call(
            json!({"op":"probeModel","version":state["version"],"profileId":id}),
            false
        )["error"]["code"],
        "probe_destination"
    );
    assert_eq!(fs::read(c.root.config_path()).unwrap(), bytes);
    for endpoint in [
        "http://localhost:49123/v1",
        "http://127.1:49123/v1",
        "http://192.168.1.5/v1",
        "https://legacy.invalid/private?token=synthetic-never-show-this",
    ] {
        let save = c.call(json!({"op":"saveModelSetup","version":state["version"],"draft":{
            "backend":"custom","baseUrl":endpoint,"model":"blocked","protocol":"responses","auth":{"kind":"none"}
        }}),false);
        assert_eq!(save["error"]["code"], "invalid_model_setup");
        assert!(!save.to_string().contains("synthetic-never-show-this"));
    }
    raw["models"]["services"][service]["base_url"] = json!(
        "https://name:synthetic-never-show-this@legacy.invalid/v1?token=synthetic-never-show-this"
    );
    fs::write(c.root.config_path(), serde_json::to_vec(&raw).unwrap()).unwrap();
    let state = c.call(json!({"op":"modelSettings"}), true);
    assert_eq!(state["status"], "invalid");
    assert!(!state.to_string().contains("synthetic-never-show-this"));
    assert_eq!(state["services"], json!([]));
}

#[test]
fn standalone_setup_probe_uses_real_bounded_model_exchange_and_never_follows_redirects() {
    use std::{
        io::{BufRead, BufReader, Read},
        net::TcpListener,
        time::Duration,
    };
    let c = Case::new();
    let remote = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = remote.local_addr().unwrap();
    let forbidden = TcpListener::bind("127.0.0.1:0").unwrap();
    let redirect = forbidden.local_addr().unwrap();
    let fake_key = "fixture-local-probe-not-a-real-key";
    let worker = std::thread::spawn(move || {
        for redirect_to in [None, Some(redirect)] {
            let (mut stream, _) = remote.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut data = BufReader::new(&mut stream);
            let mut line = String::new();
            data.read_line(&mut line).unwrap();
            assert!(line.starts_with("POST /v1/chat/completions "));
            let mut size = None;
            let mut authorization = false;
            loop {
                line.clear();
                assert_ne!(data.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((key, value)) = line.split_once(':') {
                    if key.eq_ignore_ascii_case("authorization") {
                        assert_eq!(value.trim(), format!("Bearer {fake_key}"));
                        authorization = true;
                    }
                    if key.eq_ignore_ascii_case("content-length") {
                        size = Some(value.trim().parse().unwrap());
                    }
                }
            }
            assert!(
                authorization,
                "local authentication must reach the approved endpoint"
            );
            let mut bytes = vec![0; size.unwrap()];
            data.read_exact(&mut bytes).unwrap();
            let request: Value = serde_json::from_slice(&bytes).unwrap();
            let question = request["messages"]
                .as_array()
                .unwrap()
                .iter()
                .rfind(|m| m["role"] == "user")
                .unwrap()["content"]
                .as_str()
                .unwrap();
            assert!(question.contains("17乘23"));
            if let Some(location) = redirect_to {
                write!(stream,"HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{location}/unexpected\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            } else {
                let sse = "data: {\"id\":\"fixture\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"probe-fixture\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"391\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
                write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sse}",sse.len()).unwrap();
            }
        }
    });
    let state = c.call(json!({"op":"modelSettings"}), true);
    let saved=c.call(json!({"op":"saveModelSetup","version":state["version"],"draft":{
        "backend":"custom","baseUrl":format!("http://{address}/v1"),"model":"probe-fixture","protocol":"chat_completions","auth":{"kind":"environment","variable":"CLEW_PROBE_FIXTURE_TOKEN"}
    }}),true);
    let id = saved["savedProfileId"].as_str().unwrap();
    let before = fs::read(c.root.config_path()).unwrap();
    let probe = |version: &Value| json!({"op":"probeModel","version":version,"profileId":id});
    let poison_proxy = format!("http://{redirect}");
    let env = [
        ("CLEW_PROBE_FIXTURE_TOKEN", fake_key),
        ("HTTP_PROXY", poison_proxy.as_str()),
        ("ALL_PROXY", poison_proxy.as_str()),
    ];
    assert_eq!(
        c.call(probe(&state["version"]), false)["error"]["code"],
        "version_conflict"
    );
    assert_eq!(
        c.call_with_env(probe(&saved["version"]), true, &env),
        json!({"status":"passed","profileId":id})
    );
    assert_eq!(
        c.call_with_env(probe(&saved["version"]), false, &env)["error"]["code"],
        "model_access_http_307"
    );
    worker.join().unwrap();
    forbidden.set_nonblocking(true).unwrap();
    assert_eq!(
        forbidden.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(fs::read(c.root.config_path()).unwrap(), before);
    assert!(!c.root.threads_dir().exists());
}

#[test]
fn service_first_save_keeps_zero_models_and_failed_catalog_separate_from_connection() {
    let c = Case::new();
    let empty = c.call(json!({"op":"modelSettings"}), true);
    let draft = json!({"backend":"openai_sdk","auth":{"kind":"environment","variable":"CLEW_SERVICE_FIXTURE_TOKEN"}});
    let saved = c.call(
        json!({"op":"saveModelService","version":empty["version"],"draft":draft}),
        true,
    );
    let id = saved["savedServiceId"].as_str().unwrap();
    assert_eq!(saved["status"], "empty");
    assert_eq!(saved["profiles"], json!([]));
    assert!(saved["defaultProfile"].is_null());
    assert_eq!(saved["services"][0]["connected"], false);
    assert_eq!(saved["services"][0]["credentialStatus"], "env_missing");
    assert!(!c.root.path().join("config.json.model-cache.json").exists());
    assert!(!c.root.path().join("config.json.siwc").exists());
    let bytes = fs::read(c.root.config_path()).unwrap();
    let failed = c.call(json!({"op":"modelServiceAction","version":saved["version"],"serviceId":id,"action":"refresh"}), true);
    assert_eq!(
        failed["services"][0]["catalogErrorCode"],
        "catalog_credential"
    );
    assert!(
        failed["services"][0]["catalogError"]
            .as_str()
            .unwrap()
            .contains("credentials")
    );
    assert_eq!(failed["services"][0]["connected"], false);
    assert_eq!(fs::read(c.root.config_path()).unwrap(), bytes);
    assert_eq!(
        c.call(
            json!({"op":"saveModelService","version":empty["version"],"draft":draft}),
            false
        )["error"]["code"],
        "version_conflict"
    );
    assert_eq!(c.call(json!({"op":"saveModelService","version":saved["version"],"draft":{"backend":"openai_sdk","model":"not-a-service-field","auth":{"kind":"none"}}}), false)["error"]["code"], "invalid_request");
    let disconnected = c.call(json!({"op":"modelServiceAction","version":saved["version"],"serviceId":id,"action":"disconnect"}), true);
    assert_eq!(disconnected["services"], json!([]));
    assert_eq!(disconnected["profiles"], json!([]));
    assert_eq!(c.call(json!({"op":"modelServiceAction","version":disconnected["version"],"serviceId":id,"action":"delete"}), false)["error"]["code"], "invalid_model_setup");
}

#[test]
fn service_lifecycle_and_profile_visibility_preserve_hidden_models_until_explicit_custom_delete() {
    let c = Case::new();
    let empty = c.call(json!({"op":"modelSettings"}), true);
    let initial = c.call(json!({"op":"saveModelSetup","version":empty["version"],"draft":{
        "backend":"custom","baseUrl":"http://127.0.0.1:49123/v1","model":"fixture-first","protocol":"chat_completions","auth":{"kind":"none"},"makeDefault":true
    }}), true);
    let id = initial["savedProfileId"].as_str().unwrap();
    let service = initial["savedServiceId"].as_str().unwrap();
    let hidden = c.call(json!({"op":"setModelVisibility","version":initial["version"],"profileId":id,"visible":false}), true);
    assert_eq!(hidden["profiles"][0]["visible"], false);
    assert_eq!(hidden["defaultProfile"], id);
    assert_eq!(
        c.call(json!({"op":"settings","repo":c.repo}), true)["profiles"],
        json!([])
    );
    assert_eq!(c.call(json!({"op":"setModelVisibility","version":initial["version"],"profileId":id,"visible":true}), false)["error"]["code"], "version_conflict");
    let edited = c.call(json!({"op":"saveModelSetup","version":hidden["version"],"draft":{
        "profileId":id,"serviceId":service,"model":"fixture-edited","protocol":"chat_completions","auth":{"kind":"keep"}
    }}), true);
    assert_eq!(edited["profiles"][0]["visible"], false);
    let rename = json!({"serviceId":service,"serviceName":"Shared fixture","auth":{"kind":"keep"},"confirmShared":true});
    let renamed = c.call(
        json!({"op":"saveModelService","version":edited["version"],"draft":rename}),
        true,
    );
    assert_eq!(renamed["services"][0]["displayName"], "Shared fixture");
    assert_eq!(renamed["profiles"][0]["id"], id);
    assert_eq!(renamed["profiles"][0]["visible"], false);
    let change_service =
        json!({"serviceId":service,"baseUrl":"http://127.0.0.1:49124/v1","auth":{"kind":"keep"}});
    assert_eq!(
        c.call(
            json!({"op":"saveModelService","version":renamed["version"],"draft":change_service}),
            false
        )["error"]["code"],
        "shared_service_confirmation"
    );
    let mut confirmed = change_service;
    confirmed["confirmShared"] = json!(true);
    let updated = c.call(
        json!({"op":"saveModelService","version":renamed["version"],"draft":confirmed}),
        true,
    );
    let service_hidden = c.call(json!({"op":"modelServiceAction","version":updated["version"],"serviceId":service,"action":"visibility","visible":false}), true);
    assert_eq!(service_hidden["services"][0]["visible"], false);
    assert_eq!(service_hidden["profiles"].as_array().unwrap().len(), 1);
    let shown_profile = c.call(json!({"op":"setModelVisibility","version":service_hidden["version"],"profileId":id,"visible":true}), true);
    assert_eq!(shown_profile["profiles"][0]["visible"], true);
    assert_eq!(
        c.call(json!({"op":"settings","repo":c.repo}), true)["profiles"],
        json!([])
    );
    let deleted = c.call(json!({"op":"modelServiceAction","version":shown_profile["version"],"serviceId":service,"action":"disconnect"}), true);
    assert_eq!(deleted["profiles"], json!([]));
    assert_eq!(deleted["services"], json!([]));
    assert!(deleted["defaultProfile"].is_null());
    assert!(!c.root.threads_dir().exists());
}

#[test]
fn forget_saved_configuration_requires_a_disconnected_sdk_and_current_version() {
    let c = Case::new();
    let empty = c.call(json!({"op":"modelSettings"}), true);
    let custom = c.call(json!({"op":"saveModelSetup","version":empty["version"],"draft":{
        "backend":"custom","baseUrl":"http://127.0.0.1:49123/v1","model":"unrelated","protocol":"chat_completions","auth":{"kind":"none"},"makeDefault":true
    }}), true);
    let sdk = c.call(json!({"op":"saveModelService","version":custom["version"],"draft":{
        "backend":"openai_sdk","auth":{"kind":"environment","variable":"CLEW_QA_UNSET_MODEL_SERVICE_REFERENCE"}
    }}), true);
    let id = sdk["savedServiceId"].as_str().unwrap();
    let action = |version: &Value, target: &Value| {
        json!({
            "op":"modelServiceAction","version":version,"serviceId":target,
            "action":"forget_disconnected_sdk"
        })
    };
    for target in [
        json!(id),
        custom["savedServiceId"].clone(),
        json!("deepseek_sdk"),
    ] {
        assert_eq!(
            c.call(action(&sdk["version"], &target), false)["error"]["code"],
            "invalid_model_setup"
        );
    }
    // Upgrade a document created by the old detach-without-removal behavior.
    let mut legacy: Value =
        serde_json::from_slice(&fs::read(c.root.config_path()).unwrap()).unwrap();
    legacy["models"]["services"][id]["auth"] = json!({"type":"none"});
    fs::write(c.root.config_path(), legacy.to_string()).unwrap();
    let disconnected = c.call(json!({"op":"modelSettings"}), true);
    assert_eq!(
        c.call(action(&sdk["version"], &json!(id)), false)["error"]["code"],
        "version_conflict"
    );
    let removed = c.call(action(&disconnected["version"], &json!(id)), true);
    assert_eq!(removed["defaultProfile"], custom["savedProfileId"]);
    assert_eq!(removed["services"].as_array().unwrap().len(), 1);
    assert_eq!(removed["services"][0]["id"], custom["savedServiceId"]);
    assert!(
        removed["providers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["backend"] == "openai_sdk")
    );
    assert_eq!(removed["profiles"].as_array().unwrap().len(), 1);
}

#[test]
fn service_disconnect_reports_incomplete_cache_cleanup_after_committing_configuration() {
    let c = Case::new();
    let empty = c.call(json!({"op":"modelSettings"}), true);
    let sdk = c.call(json!({"op":"saveModelService","version":empty["version"],"draft":{
        "backend":"openai_sdk","auth":{"kind":"environment","variable":"CLEW_QA_UNSET_MODEL_SERVICE_REFERENCE"}
    }}), true);
    let id = &sdk["savedServiceId"];
    let config = c.root.config_path();
    let cache_path = config.with_file_name("config.json.model-cache.json");
    // A directory at the precise cache location makes it unreadable as a file.
    fs::create_dir(&cache_path).unwrap();
    let result = c.call(
        json!({
            "op":"modelServiceAction","version":sdk["version"],"serviceId":id,
            "action":"disconnect"
        }),
        true,
    );
    assert_eq!(result["services"], json!([]));
    assert_eq!(result["serviceCleanupPending"], true);
    assert!(cache_path.is_dir());
    assert_eq!(
        c.call(json!({"op":"modelSettings"}), true)["services"],
        json!([])
    );
}

#[test]
fn explicit_sdk_catalog_populates_real_profiles_and_keeps_them_on_empty_failure_and_redirect() {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        time::Duration,
    };
    let c = Case::new();
    let remote = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = remote.local_addr().unwrap();
    let forbidden = TcpListener::bind("127.0.0.1:0").unwrap();
    let redirect = forbidden.local_addr().unwrap();
    let fake_key = "fixture-catalog-key-never-show";
    let worker = std::thread::spawn(move || {
        for phase in 0..6 {
            let (mut stream, _) = remote.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut data = BufReader::new(&mut stream);
            let mut line = String::new();
            data.read_line(&mut line).unwrap();
            assert!(line.starts_with("GET /v1/models "));
            let mut auth = false;
            loop {
                line.clear();
                assert_ne!(data.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((key, value)) = line.split_once(':') {
                    if key.eq_ignore_ascii_case("authorization") {
                        assert_eq!(value.trim(), format!("Bearer {fake_key}"));
                        auth = true;
                    }
                }
            }
            assert!(auth);
            let (status, extra, body) = match phase {
                0 => (
                    "200 OK",
                    String::new(),
                    json!({"data":[{"id":"fixture-actual-model","context_length":32768}]})
                        .to_string(),
                ),
                1 => ("200 OK", String::new(), json!({"data":[]}).to_string()),
                2 => (
                    "401 Unauthorized",
                    String::new(),
                    json!({"error":{"message":format!("private provider text {fake_key}")}})
                        .to_string(),
                ),
                3 => (
                    "403 Forbidden",
                    String::new(),
                    json!({"error":{"message":format!("private provider text {fake_key}")}})
                        .to_string(),
                ),
                4 => ("404 Not Found", String::new(), String::new()),
                _ => (
                    "307 Temporary Redirect",
                    format!("Location: http://{redirect}/forbidden\r\n"),
                    String::new(),
                ),
            };
            write!(stream,"HTTP/1.1 {status}\r\n{extra}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
    });
    let empty = c.call(json!({"op":"modelSettings"}), true);
    let saved = c.call(json!({"op":"saveModelService","version":empty["version"],"draft":{"backend":"openai_sdk","auth":{"kind":"environment","variable":"CLEW_CATALOG_FIXTURE_TOKEN"}}}), true);
    let id = saved["savedServiceId"].as_str().unwrap();
    // Existing fixed-provider overrides remain supported, but Desktop never
    // creates one. This isolated fixture is the already-saved legacy config.
    let mut doc: Value = serde_json::from_slice(&fs::read(c.root.config_path()).unwrap()).unwrap();
    doc["models"]["services"][id]["base_url"] = json!(format!("http://{address}/v1"));
    fs::write(c.root.config_path(), doc.to_string()).unwrap();
    let ready = c.call(json!({"op":"modelSettings"}), true);
    assert_eq!(ready["profiles"], json!([]));
    let poison_proxy = format!("http://{redirect}");
    let env = [
        ("CLEW_CATALOG_FIXTURE_TOKEN", fake_key),
        ("HTTP_PROXY", poison_proxy.as_str()),
        ("ALL_PROXY", poison_proxy.as_str()),
    ];
    let refresh = |state: &Value| json!({"op":"modelServiceAction","version":state["version"],"serviceId":id,"action":"refresh"});
    let populated = c.call_with_env(refresh(&ready), true, &env);
    assert_eq!(populated["profiles"].as_array().unwrap().len(), 1);
    assert_eq!(populated["profiles"][0]["model"], "fixture-actual-model");
    assert!(populated["services"][0]["catalogError"].is_null());
    assert!(populated["services"][0]["catalogAt"].is_string());
    assert!(
        populated["defaultProfile"].is_null(),
        "catalog does not select a default"
    );
    let profile_id = populated["profiles"][0]["id"].as_str().unwrap();
    let hidden = c.call(json!({"op":"setModelVisibility","version":populated["version"],"profileId":profile_id,"visible":false}), true);
    let bytes = fs::read(c.root.config_path()).unwrap();
    let empty_catalog = c.call_with_env(refresh(&hidden), true, &env);
    assert_eq!(empty_catalog["profiles"][0]["visible"], false);
    assert_eq!(fs::read(c.root.config_path()).unwrap(), bytes);
    for status in [401, 403, 404, 307] {
        let failed = c.call_with_env(refresh(&empty_catalog), true, &env);
        assert_eq!(
            failed["services"][0]["catalogErrorCode"],
            format!("model_access_http_{status}")
        );
        assert_eq!(failed["services"][0]["connected"], true);
        assert_eq!(failed["profiles"][0]["id"], profile_id);
        assert!(!failed.to_string().contains(fake_key));
        assert!(!failed.to_string().contains("private provider text"));
        assert_eq!(fs::read(c.root.config_path()).unwrap(), bytes);
    }
    worker.join().unwrap();
    forbidden.set_nonblocking(true).unwrap();
    assert_eq!(
        forbidden.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    let disconnected = c.call(json!({"op":"modelServiceAction","version":empty_catalog["version"],"serviceId":id,"action":"disconnect"}), true);
    assert_eq!(disconnected["profiles"], json!([]));
    assert_eq!(disconnected["services"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn catalog_effort_refresh_is_seen_by_next_stdio_turn_without_sending_obsolete_effort() {
    use clew::app_server_client::{
        Client,
        wire::{Command as Wire, Frame, VERSION},
    };
    use std::{
        io::{BufRead, BufReader, Read},
        net::TcpListener,
        time::Duration,
    };
    let c = Case::new();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    let env = [("CLEW_CAPABILITY_KEY", "synthetic-key")];
    let (wire_tx, wire_rx) = std::sync::mpsc::channel();
    let (finish_tx, finish_rx) = std::sync::mpsc::channel::<()>();
    let remote = std::thread::spawn(move || {
        server.set_nonblocking(true).unwrap();
        let mut gets = 0;
        loop {
            let (mut socket, _) = match server.accept() {
                Ok(pair) => pair,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    match finish_rx.recv_timeout(Duration::from_millis(10)) {
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        _ => break,
                    }
                }
                Err(e) => panic!("{e}"),
            };
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&socket);
            let mut first = String::new();
            // A transport may open a spare connection without sending a request.
            // Only empty connections can be discarded; actual request parsing and
            // the catalog/sample request assertions below remain strict.
            match reader.read_line(&mut first) {
                Ok(0) => continue,
                Ok(_) => {}
                Err(error)
                    if first.is_empty()
                        && matches!(
                            error.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                {
                    continue;
                }
                Err(error) => panic!("cannot read fixture request line: {error}"),
            }
            let mut len = 0;
            loop {
                let mut line = String::new();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    len = value.trim().parse().unwrap();
                }
            }
            let (kind, body) = if first.starts_with("GET /v1/models ") {
                let level = if gets == 0 { "low" } else { "high" };
                gets += 1;
                (
                    "application/json",
                    json!({"data":[{"id":"deepseek-flash",
                    "effort":{"supported_levels":[level],"default_level":level}}]})
                    .to_string(),
                )
            } else {
                assert!(first.starts_with("POST /v1/chat/completions "), "{first}");
                let mut bytes = vec![0; len];
                reader.read_exact(&mut bytes).unwrap();
                let body: Value = serde_json::from_slice(&bytes).unwrap();
                let _ = wire_tx.send(body);
                let delta = json!({"id":"fixture","object":"chat.completion.chunk","created":1,
                    "model":"deepseek-flash","choices":[{"index":0,"delta":{"role":"assistant",
                    "reasoning_content":"fixture rationale","content":"fixture answer"},"finish_reason":"stop"}]});
                (
                    "text/event-stream",
                    format!("data: {delta}\n\ndata: [DONE]\n\n"),
                )
            };
            drop(reader);
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
        gets
    });
    let empty = c.call(json!({"op":"modelSettings"}), true);
    let saved = c.call_with_env(
        json!({"op":"saveModelService","version":empty["version"],"draft":{
        "backend":"deepseek_sdk","auth":{"kind":"environment","variable":env[0].0}}}),
        true,
        &env,
    );
    let service = saved["savedServiceId"].as_str().unwrap();
    let mut raw: Value = serde_json::from_slice(&fs::read(c.root.config_path()).unwrap()).unwrap();
    raw["models"]["services"][service]["base_url"] = json!(format!("http://{address}/v1"));
    fs::write(c.root.config_path(), raw.to_string()).unwrap();
    let refresh = |base: &Value| {
        c.call_with_env(
            json!({"op":"modelServiceAction",
        "version":base["version"],"serviceId":service,"action":"refresh"}),
            true,
            &env,
        )
    };
    let ready = c.call_with_env(json!({"op":"modelSettings"}), true, &env);
    let first = refresh(&ready);
    let profile = first["profiles"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        first["profiles"][0]["reasoningLevels"],
        json!(["none", "low"])
    );
    let mut command = tokio::process::Command::from(c.command());
    command
        .envs(env)
        .args(["app-server", "--stdio", "--profile", &profile, "--repo"])
        .arg(&c.repo)
        .kill_on_drop(true);
    let mut client = Client::spawn(command, 32).unwrap();
    client
        .request(Wire::HelloIdentity { version: VERSION })
        .await
        .unwrap();
    client
        .request(Wire::SelectModel {
            profile: profile.clone(),
            revision: first["version"].as_str().unwrap().into(),
            reasoning: Some(clew::ReasoningPolicy::Enabled {
                effort: Some("low".into()),
            }),
        })
        .await
        .unwrap();
    async fn sample(client: &mut Client, input: &str) -> Value {
        client
            .request(Wire::Start {
                input_id: input.into(),
                text: input.into(),
                skills: vec![],
                desktop_user: false,
            })
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                if let Some(Frame::Event { event, .. }) = client.next_event().await
                    && event["type"] == "turn_result"
                {
                    break event;
                }
            }
        })
        .await
        .unwrap()
    }
    let initial = sample(&mut client, "initial catalog").await;
    let initial_wire = wire_rx.try_recv().ok();
    let updated = refresh(&first);
    assert_eq!(
        updated["profiles"][0]["reasoningLevels"],
        json!(["none", "high"])
    );
    let after_refresh = sample(&mut client, "new catalog").await;
    let unexpected_wire = wire_rx
        .try_recv()
        .ok()
        .map(|x| x["reasoning_effort"].clone());
    client
        .request(Wire::SelectModel {
            profile,
            revision: updated["version"].as_str().unwrap().into(),
            reasoning: Some(clew::ReasoningPolicy::Enabled {
                effort: Some("high".into()),
            }),
        })
        .await
        .unwrap();
    let recovered = sample(&mut client, "confirmed current effort").await;
    let recovered_wire = wire_rx
        .try_recv()
        .ok()
        .map(|x| x["reasoning_effort"].clone());
    client.request(Wire::Close).await.unwrap();
    client.close().await.unwrap();
    finish_tx.send(()).unwrap();
    assert_eq!(remote.join().unwrap(), 2);
    assert_eq!(initial["outcome"], "completed", "{initial}");
    assert_eq!(initial_wire.unwrap()["reasoning_effort"], "low");
    assert_eq!(
        unexpected_wire, None,
        "outdated explicit effort must not reach the provider"
    );
    assert_eq!(after_refresh["outcome"], "failed", "{after_refresh}");
    assert_eq!(after_refresh["failure_kind"], "reasoning_selection_stale");
    assert_eq!(recovered["outcome"], "completed", "{recovered}");
    assert_eq!(recovered_wire, Some(json!("high")));
}

#[tokio::test(flavor = "multi_thread")]
async fn same_sdk_endpoint_and_slug_keep_catalog_sampling_and_detach_scoped_to_instance() {
    use clew::app_server_client::{
        Client,
        wire::{Command as Wire, Frame, VERSION},
    };
    use std::{
        io::{BufRead, BufReader, Read},
        net::TcpListener,
        time::Duration,
    };
    let c = Case::new();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    let env = [
        ("CLEW_INTAKE_FIXTURE_A", "synthetic-intake-A"),
        ("CLEW_INTAKE_FIXTURE_B", "synthetic-intake-B"),
    ];
    let (hold_a, a_in_flight) = tokio::sync::oneshot::channel();
    let (release_a, resume_a) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let mut hold_a = Some(hold_a);
        for (method, key, label) in [
            ("GET", env[0].1, "A"),
            ("GET", env[1].1, "B"),
            ("POST", env[0].1, "A"),
            ("POST", env[1].1, "B"),
        ] {
            let (mut socket, _) = server.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = BufReader::new(&socket);
            let mut first = String::new();
            request.read_line(&mut first).unwrap();
            let path = if method == "GET" {
                "/v1/models"
            } else {
                "/v1/chat/completions"
            };
            assert_eq!(first.trim(), format!("{method} {path} HTTP/1.1"));
            let mut auth = None;
            let mut length = 0;
            loop {
                let mut header = String::new();
                assert_ne!(request.read_line(&mut header).unwrap(), 0);
                if header == "\r\n" {
                    break;
                }
                if let Some((name, value)) = header.split_once(':') {
                    if name.eq_ignore_ascii_case("authorization") {
                        auth = Some(value.trim().to_owned());
                    } else if name.eq_ignore_ascii_case("content-length") {
                        length = value.trim().parse::<usize>().unwrap();
                    }
                }
            }
            assert_eq!(auth, Some(format!("Bearer {key}")));
            let (content_type, body) = if method == "GET" {
                (
                    "application/json",
                    json!({"data":[
                        {"id":"same-slug","name": format!("Model {label}")},
                        {"id":format!("exclusive-{label}")}
                    ]})
                    .to_string(),
                )
            } else {
                let mut body = vec![0; length];
                request.read_exact(&mut body).unwrap();
                let body: Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(body["model"], "same-slug");
                assert!(body.to_string().contains(&format!("intake prompt {label}")));
                let step = json!({"id":format!("sample-{label}"),"object":"chat.completion.chunk","created":1,"model":"same-slug",
                    "choices":[{"index":0,"delta":{"role":"assistant","content":format!("fixture answer {label}")},"finish_reason":"stop"}]});
                (
                    "text/event-stream",
                    format!("data: {step}\n\ndata: [DONE]\n\n"),
                )
            };
            drop(request);
            if method == "POST" && label == "A" {
                hold_a.take().unwrap().send(()).unwrap();
                resume_a.recv_timeout(Duration::from_secs(12)).unwrap();
            }
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    let new = |version: &Value, variable: &str| {
        c.call_with_env(json!({
        "op":"saveModelService","version":version,"draft":{
            "backend":"deepseek_sdk","serviceName":"Coding","auth":{"kind":"environment","variable":variable}
        }
    }), true, &env)
    };
    let empty = c.call(json!({"op":"modelSettings"}), true);
    let a = new(&empty["version"], env[0].0);
    let b = new(&a["version"], env[1].0);
    let a_service = a["savedServiceId"].as_str().unwrap();
    let b_service = b["savedServiceId"].as_str().unwrap();
    assert_ne!(a_service, b_service);
    assert_eq!(b["profiles"], json!([]));
    assert!(b["defaultProfile"].is_null());
    // Override the two fixture endpoints using the supported saved-file route.
    // The Desktop's built-in SDK form still defaults to the vendor endpoint.
    let mut raw: Value = serde_json::from_slice(&fs::read(c.root.config_path()).unwrap()).unwrap();
    for id in [a_service, b_service] {
        raw["models"]["services"][id]["base_url"] = json!(format!("http://{address}/v1"));
    }
    fs::write(c.root.config_path(), raw.to_string()).unwrap();
    let settings = c.call_with_env(json!({"op":"modelSettings"}), true, &env);
    let refresh =
        |version: &Value, service: &str| {
            c.call_with_env(json!({
        "op":"modelServiceAction","version":version,"serviceId":service,"action":"refresh"
    }), true, &env)
        };
    let a_catalog = refresh(&settings["version"], a_service);
    let both = refresh(&a_catalog["version"], b_service);
    let profiles = both["profiles"].as_array().unwrap();
    let a_model = profiles
        .iter()
        .find(|r| r["service"] == a_service && r["model"] == "same-slug")
        .unwrap();
    let b_model = profiles
        .iter()
        .find(|r| r["service"] == b_service && r["model"] == "same-slug")
        .unwrap();
    assert_ne!(a_model["id"], b_model["id"]);
    assert_eq!(a_model["displayName"], "Model A");
    assert_eq!(b_model["displayName"], "Model B");
    assert!(
        profiles
            .iter()
            .any(|r| r["service"] == a_service && r["model"] == "exclusive-A")
    );
    assert!(
        profiles
            .iter()
            .any(|r| r["service"] == b_service && r["model"] == "exclusive-B")
    );
    assert!(
        !profiles
            .iter()
            .any(|r| r["service"] == a_service && r["model"] == "exclusive-B")
    );
    assert!(both["defaultProfile"].is_null());
    let mut command = tokio::process::Command::from(c.command());
    command
        .envs(env)
        .args([
            "app-server",
            "--stdio",
            "--profile",
            a_model["id"].as_str().unwrap(),
            "--repo",
        ])
        .arg(&c.repo)
        .kill_on_drop(true);
    let mut client = Client::spawn(command, 32).unwrap();
    client
        .request(Wire::HelloIdentity { version: VERSION })
        .await
        .unwrap();
    let mut a_in_flight = Some(a_in_flight);
    let mut detached = None;
    for label in ["A", "B"] {
        if label == "B" {
            client
                .request(Wire::SelectModel {
                    profile: b_model["id"].as_str().unwrap().to_owned(),
                    revision: detached
                        .as_ref()
                        .and_then(|result: &Value| result["version"].as_str())
                        .unwrap()
                        .to_owned(),
                    reasoning: None,
                })
                .await
                .unwrap();
        }
        client
            .request(Wire::Start {
                input_id: format!("test-{label}"),
                text: format!("intake prompt {label}"),
                skills: vec![],
                desktop_user: false,
            })
            .await
            .unwrap();
        if label == "A" {
            tokio::time::timeout(Duration::from_secs(10), a_in_flight.take().unwrap())
                .await
                .expect("first scoped model should have reached the loopback")
                .unwrap();
            let history_path = fs::read_dir(c.cat().workspace_dir())
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| {
                    path.extension()
                        .is_some_and(|extension| extension == "jsonl")
                })
                .expect("active thread has already persisted its input");
            let original = fs::read(&history_path).unwrap();
            detached = Some(c.call_with_env(
                json!({
                    "op":"modelServiceAction","version":both["version"],"serviceId":a_service,"action":"disconnect"
                }),
                true,
                &env,
            ));
            // A is already in a frozen turn. The detach must neither rewrite its
            // history nor cancel its admitted request; B is chosen only next.
            assert_eq!(fs::read(&history_path).unwrap(), original);
            release_a.send(()).unwrap();
        }
        tokio::time::timeout(Duration::from_secs(15), async {
            let mut saw_answer = false;
            loop {
                let event = client.next_event().await.expect("real sidecar event");
                if let Frame::Event { event, .. } = event {
                    saw_answer |= event["content"] == format!("fixture answer {label}");
                    if event["type"] == "turn_result" {
                        assert_eq!(event["outcome"], "completed");
                        assert!(saw_answer);
                        break;
                    }
                }
            }
        })
        .await
        .unwrap();
    }
    worker.join().unwrap();
    let detached = detached.unwrap();
    assert!(
        detached["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["service"] != a_service)
    );
    assert!(
        detached["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == b_model["id"])
    );
    assert!(detached["defaultProfile"].is_null());
    let reloaded = c.call_with_env(json!({"op":"modelSettings"}), true, &env);
    assert_eq!(reloaded["version"], detached["version"]);
    assert_eq!(reloaded["profiles"], detached["profiles"]);
    client.request(Wire::Close).await.unwrap();
    client.close().await.unwrap();
}

#[test]
fn custom_catalog_returns_candidates_without_saving_or_choosing_and_cannot_revive_deleted_service()
{
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        sync::mpsc,
        time::Duration,
    };
    let c = Case::new();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    let (waiting, seen) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        for delayed in [false, true] {
            let (mut socket, _) = server.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = BufReader::new(&socket);
            let mut first = String::new();
            request.read_line(&mut first).unwrap();
            assert_eq!(first.trim(), "GET /v1/models HTTP/1.1");
            loop {
                let mut header = String::new();
                assert_ne!(request.read_line(&mut header).unwrap(), 0);
                if header == "\r\n" {
                    break;
                }
                assert!(!header.to_lowercase().starts_with("authorization:"));
            }
            if delayed {
                waiting.send(()).unwrap();
                resume.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            let data = json!({"data":[{"id":"member","display_name":"Catalog member"}]});
            let body = data.to_string();
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
    });
    let s = c.call(json!({"op":"modelSettings"}), true);
    let stored = c.call(
        json!({"op":"saveModelService","version":s["version"],"draft":{
            "backend":"custom","baseUrl":format!("http://{address}/v1"),
            "serviceName":"Local custom","auth":{"kind":"none"}
        }}),
        true,
    );
    let id = &stored["savedServiceId"];
    let bytes = fs::read(c.root.config_path()).unwrap();
    let refresh = |version: &Value| json!({"op":"modelServiceAction","version":version,"serviceId":id,"action":"refresh"});
    let observed = c.call(refresh(&stored["version"]), true);
    assert_eq!(
        observed["services"][0]["catalogModels"],
        json!([{"id":"member","label":"Catalog member"}])
    );
    assert_eq!(observed["profiles"], json!([]));
    assert!(observed["defaultProfile"].is_null());
    assert_eq!(fs::read(c.root.config_path()).unwrap(), bytes);
    let added = c.call(json!({"op":"saveModelSetup","version":observed["version"],"draft":{
        "serviceId":id,"model":"member","displayName":"Chosen label","protocol":"responses","auth":{"kind":"keep"}
    }}), true);
    assert_eq!(added["profiles"][0]["model"], "member");
    assert_eq!(added["profiles"][0]["service"], *id);
    assert!(added["defaultProfile"].is_null());
    std::thread::scope(|scope| {
        let outcome = scope.spawn(|| c.call(refresh(&added["version"]), true));
        seen.recv_timeout(Duration::from_secs(5)).unwrap();
        let removed = c.call(json!({"op":"modelServiceAction","version":added["version"],"serviceId":id,"action":"disconnect"}), true);
        assert_eq!(removed["services"], json!([]));
        assert_eq!(removed["profiles"], json!([]));
        release.send(()).unwrap();
        let late = outcome.join().unwrap();
        assert_eq!(late["services"], json!([]));
        assert_eq!(late["profiles"], json!([]));
        assert_eq!(late["version"], removed["version"]);
    });
    worker.join().unwrap();
    let cache = fs::read_to_string(c.root.path().join("config.json.model-cache.json")).unwrap();
    assert!(!cache.contains(id.as_str().unwrap()));
}

#[test]
fn custom_draft_probe_uses_only_ephemeral_key_and_never_creates_configuration() {
    use std::{
        io::{BufRead, BufReader, Read},
        net::TcpListener,
        time::Duration,
    };
    let c = Case::new();
    let remote = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = remote.local_addr().unwrap();
    let fake_key = "fixture-ephemeral-key-never-store";
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = remote.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut data = BufReader::new(&mut stream);
        let mut line = String::new();
        data.read_line(&mut line).unwrap();
        assert!(line.starts_with("POST /v1/chat/completions "));
        let mut size = 0;
        let mut auth = false;
        loop {
            line.clear();
            assert_ne!(data.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            if let Some((key, value)) = line.split_once(':') {
                if key.eq_ignore_ascii_case("authorization") {
                    assert_eq!(value.trim(), format!("Bearer {fake_key}"));
                    auth = true;
                }
                if key.eq_ignore_ascii_case("content-length") {
                    size = value.trim().parse().unwrap();
                }
            }
        }
        assert!(auth);
        let mut body = vec![0; size];
        data.read_exact(&mut body).unwrap();
        let request: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(request["model"], "fixture-draft-only");
        let sse = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"391\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
        write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sse}",sse.len()).unwrap();
    });
    let empty = c.call(json!({"op":"modelSettings"}), true);
    let result = c.call(json!({"op":"probeModelSetup","version":empty["version"],"draft":{
        "backend":"custom","baseUrl":format!("http://{address}/v1"),"model":"fixture-draft-only","protocol":"chat_completions","auth":{"kind":"protected","secret":fake_key}
    }}), true);
    assert_eq!(result, json!({"status":"passed"}));
    worker.join().unwrap();
    assert!(
        !c.root.path().exists(),
        "draft probe cannot save config, cache, account or thread data"
    );
}

#[test]
fn catalog_refresh_accepts_label_edit_but_discards_result_after_scope_change() {
    use std::{
        io::{BufRead, BufReader, ErrorKind},
        net::TcpListener,
        time::{Duration, Instant},
    };
    for change_scope in [false, true] {
        let c = Case::new();
        let remote = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = remote.local_addr().unwrap();
        let empty = c.call(json!({"op":"modelSettings"}), true);
        let saved = c.call(json!({"op":"saveModelService","version":empty["version"],"draft":{"backend":"openai_sdk","auth":{"kind":"environment","variable":"CLEW_STALE_FIXTURE_TOKEN"}}}), true);
        let id = saved["savedServiceId"].as_str().unwrap();
        let mut doc: Value =
            serde_json::from_slice(&fs::read(c.root.config_path()).unwrap()).unwrap();
        doc["models"]["services"][id]["base_url"] = json!(format!("http://{address}/v1"));
        fs::write(c.root.config_path(), doc.to_string()).unwrap();
        let ready = c.call(json!({"op":"modelSettings"}), true);
        doc["models"]["services"][id]["display_name"] = json!("Changed while fetching");
        if change_scope {
            doc["models"]["services"][id]["base_url"] = json!("http://127.0.0.1:1/v1");
        }
        let changed = doc.to_string();
        let config = c.root.config_path();
        remote.set_nonblocking(true).unwrap();
        let worker = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut stream = loop {
                match remote.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == ErrorKind::WouldBlock => {
                        assert!(
                            Instant::now() < deadline,
                            "catalog request never reached the fixture"
                        );
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => panic!("catalog fixture accept failed: {error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut data = BufReader::new(&mut stream);
            let mut line = String::new();
            loop {
                line.clear();
                assert_ne!(data.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
            }
            fs::write(config, &changed).unwrap();
            let body = json!({"data":[{"id":"catalog-fixture-model"}]}).to_string();
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            changed
        });
        let result = c.call_with_env(json!({"op":"modelServiceAction","version":ready["version"],"serviceId":id,"action":"refresh"}), true, &[("CLEW_STALE_FIXTURE_TOKEN","synthetic-stale-token")]);
        let changed = worker.join().unwrap();
        assert_eq!(
            result["services"][0]["displayName"],
            "Changed while fetching"
        );
        assert_ne!(result["version"], ready["version"]);
        if change_scope {
            assert_eq!(result["services"][0]["catalogErrorCode"], "catalog_failed");
            assert_eq!(result["profiles"], json!([]));
            assert_eq!(fs::read_to_string(c.root.config_path()).unwrap(), changed);
        } else {
            assert!(result["services"][0]["catalogErrorCode"].is_null());
            assert_eq!(result["profiles"].as_array().unwrap().len(), 1);
            assert_eq!(result["profiles"][0]["model"], "catalog-fixture-model");
            let saved: Value =
                serde_json::from_slice(&fs::read(c.root.config_path()).unwrap()).unwrap();
            assert_eq!(
                saved["models"]["services"][id]["display_name"],
                "Changed while fetching"
            );
        }
    }
}

#[test]
fn unsupported_account_actions_and_unsafe_legacy_destinations_are_rejected() {
    let c = Case::new();
    fs::create_dir_all(c.root.path()).unwrap();
    let mut raw: Value = serde_json::from_str(include_str!("../config.example.json")).unwrap();
    raw["models"]["services"]["account"] = json!({"backend":"chatgpt_siwc","auth":{"type":"siwc_account","registration":"synthetic-account-never-open"}});
    raw["models"]["services"]["unsafe"] =
        json!({"backend":"custom","base_url":"http://192.0.2.15/v1","auth":{"type":"none"}});
    fs::write(c.root.config_path(), raw.to_string()).unwrap();
    let state = c.call(json!({"op":"modelSettings"}), true);
    assert_ne!(state["status"], "invalid");
    let before = fs::read(c.root.config_path()).unwrap();
    for action in ["refresh", "visibility", "delete"] {
        let mut req = json!({"op":"modelServiceAction","version":state["version"],"serviceId":"account","action":action});
        if action == "visibility" {
            req["visible"] = json!(false);
        }
        assert_eq!(c.call(req, false)["error"]["code"], "invalid_model_setup");
    }
    assert_eq!(c.call(json!({"op":"modelServiceAction","version":state["version"],"serviceId":"unsafe","action":"refresh"}), false)["error"]["code"], "probe_destination");
    assert_eq!(fs::read(c.root.config_path()).unwrap(), before);
    let detached = c.call(json!({"op":"modelServiceAction","version":state["version"],"serviceId":"account","action":"disconnect"}), true);
    assert!(
        detached["services"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["id"] != "account")
    );
    assert!(detached.get("accountRemoteRevoked").is_none());
    assert!(!c.root.path().join("config.json.siwc").exists());
    assert!(!state.to_string().contains("synthetic-account-never-open"));
}

// The ordinary data pipe must remain passive. A managed MCP probe belongs to
// the separate lifetime-bound pipe, never a generic query with a hard timer.
#[test]
fn mcp_desktop_inventory_and_compare_write_are_passive_and_redacted() {
    use std::net::TcpListener;
    let c = Case::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let revision = c.call(json!({"op":"mcpSettings"}), true);
    assert_eq!(revision, json!({"version":"missing","servers":[]}));
    assert!(!c.root.path().exists());

    let origin = format!("http://{}", listener.local_addr().unwrap());
    let url = format!("{origin}/synthetic-private-endpoint");
    let added = c.call(
        json!({"op":"mcpWrite","version":"missing","edit":{
            "action":"add","id":"fixture","destination":{"transport":"streamable_http","url":url}
        }}),
        true,
    );
    assert_eq!(
        added["servers"],
        json!([{
            "id":"fixture","transport":"streamable_http","httpOrigin":origin,"enabled":true,"enabledTools":[],"deniedTools":[],"allowResources":false
        }])
    );
    assert!(!added.to_string().contains("synthetic-private-endpoint"));
    assert_eq!(
        c.call(json!({"op":"mcpSettings","repo":c.repo}), true),
        added
    );

    let config = fs::read(c.root.config_path()).unwrap();
    assert_eq!(
        c.call(
            json!({"op":"mcpWrite","version":"missing","edit":{"action":"remove","id":"fixture"}}),
            false,
        )["error"]["code"],
        "version_conflict",
    );
    assert_eq!(
        c.call(
            json!({"op":"mcpCheck","repo":c.repo,"version":added["version"],"id":"fixture"}),
            false,
        )["error"]["code"],
        "invalid_request",
    );
    assert_eq!(fs::read(c.root.config_path()).unwrap(), config);
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[path = "fixtures/mcp/http.rs"]
#[allow(dead_code)]
mod mcp_probe_fixture;

/// Real subprocess, real HTTP initialize/session/list, then EOF during a held
/// discovery response. No outer signal is used, and actual DELETE is observed.
#[tokio::test]
async fn private_desktop_mcp_probe_eof_is_cooperative_cancellation() {
    use mcp_probe_fixture::{Reply, Server};
    use std::time::Duration;
    use tokio::{io::AsyncWriteExt, process::Command as AsyncCommand, time::timeout};
    const SESSION: &str = "synthetic-private-desktop-session";
    let peer = Server::listen(|request| {
        assert_eq!(request.path, "/mcp");
        if request.method == "DELETE" {
            assert_eq!(request.headers["mcp-session-id"], SESSION);
            return Reply::status("204 No Content", "");
        }
        assert_eq!(request.method, "POST");
        match request.body["method"].as_str().unwrap() {
            "initialize" => Reply::json(json!({"jsonrpc":"2.0","id":request.body["id"],"result":{
                "protocolVersion":"2025-11-25","capabilities":{"tools":{}},
                "serverInfo":{"name":"synthetic-desktop-probe","version":"1"}
            }}))
            .with_header("Mcp-Session-Id", SESSION),
            "notifications/initialized" => Reply::status("202 Accepted", ""),
            "tools/list" => {
                assert_eq!(request.headers["mcp-session-id"], SESSION);
                Reply::Hold
            }
            _ => panic!("desktop discovery unexpectedly invoked something else"),
        }
    })
    .await;
    let c = Case::new();
    let v = c.call(json!({"op":"mcpSettings"}), true)["version"].clone();
    let added = c.call(json!({"op":"mcpWrite","version":v,"edit":{
        "action":"add","id":"fixture","destination":{"transport":"streamable_http","url":peer.url("/mcp")}
    }}), true);
    assert_eq!(peer.accepted(), 0);
    let config = fs::read(c.root.config_path()).unwrap();
    let mut process = AsyncCommand::from(c.command())
        .args(["desktop-data", "--mcp-probe"])
        .current_dir(&c.repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut pipe = process.stdin.take().unwrap();
    let request = json!({"op":"mcpCheck","version":added["version"],"id":"fixture"});
    pipe.write_all(format!("{request}\n").as_bytes())
        .await
        .unwrap();
    timeout(Duration::from_secs(8), async {
        while !peer
            .requests()
            .iter()
            .any(|r| r.body["method"] == "tools/list")
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("private pipe had to really open the saved MCP probe while stdin stayed open");
    assert!(process.try_wait().unwrap().is_none());
    drop(pipe); // Electron shutdown sends this exact control signal: EOF.
    let output = timeout(Duration::from_secs(4), process.wait_with_output())
        .await
        .expect("cooperative real Rust probe cleanup")
        .unwrap();
    assert!(output.status.success());
    let reply = serde_json::from_slice::<Value>(&output.stdout).unwrap();
    assert_eq!(reply["status"], "cancelled");
    assert_eq!(reply["cleanup"], "transportClosed");
    assert_eq!(reply["tools"], json!([]));
    assert!(!reply.to_string().contains(SESSION));
    assert!(!String::from_utf8_lossy(&output.stderr).contains(SESSION));
    assert_eq!(fs::read(c.root.config_path()).unwrap(), config);
    assert_eq!(
        peer.requests()
            .iter()
            .map(|request| {
                if request.method == "DELETE" {
                    "DELETE"
                } else {
                    request.body["method"].as_str().unwrap()
                }
            })
            .collect::<Vec<_>>(),
        [
            "initialize",
            "notifications/initialized",
            "tools/list",
            "DELETE"
        ],
    );
    timeout(Duration::from_secs(2), async {
        while peer.dropped_held() != 1 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("real fixture sees the cancelled held socket close");
}

/// Actual shared management and diagnostic entry points, separate from model
/// resource execution tests. Opening Check must never request the resource list.
#[tokio::test]
async fn mcp_resources_config_cli_and_probe_only_report_confirmed_declarations() {
    use mcp_probe_fixture::{Reply, Server};
    use std::time::Duration;
    use tokio::{process::Command as AsyncCommand, time::timeout};

    async fn cli(c: &Case, args: &[&str], success: bool) -> Vec<u8> {
        let out = timeout(
            Duration::from_secs(16),
            AsyncCommand::from(c.command())
                .arg("mcp")
                .args(args)
                .arg("--repo")
                .arg(&c.repo)
                .env("CLEW_LANG", "en")
                .current_dir(&c.repo)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .output(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            out.status.success(),
            success,
            "CLI {}: {}",
            args[0],
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    }

    for resource in [true, false] {
        const SESSION: &str = "synthetic-management-session";
        let peer = Server::listen(move |request| {
            assert_eq!(request.path, "/mcp");
            if request.method == "DELETE" {
                assert_eq!(request.headers["mcp-session-id"], SESSION);
                return Reply::status("204 No Content", "");
            }
            assert_eq!(request.method, "POST");
            match request.body["method"].as_str().unwrap() {
                "initialize" => Reply::json(json!({
                    "jsonrpc":"2.0","id":request.body["id"],"result":{
                        "protocolVersion":"2025-11-25",
                        "capabilities":if resource { json!({"resources":{}}) } else { json!({"tools":{}}) },
                        "serverInfo":{"name":"synthetic-resource-management","version":"1"}
                    }
                })).with_header("Mcp-Session-Id", SESSION),
                "notifications/initialized" => Reply::status("202 Accepted", ""),
                "tools/list" if !resource => Reply::json(json!({
                    "jsonrpc":"2.0","id":request.body["id"],"result":{"tools":[]}
                })),
                _ => panic!("unexpected data-plane call in explicit management Check"),
            }
        }).await;
        let c = Case::new();
        let before = c.call(json!({"op":"mcpSettings"}), true);
        let registered = c.call(json!({"op":"mcpWrite","version":before["version"],"edit":{
            "action":"add","id":"fixture","destination":{"transport":"streamable_http","url":peer.url("/mcp")}
        }}), true);
        assert_eq!(registered["servers"][0]["allowResources"], false);
        assert_eq!(peer.accepted(), 0);
        let original = fs::read(c.root.config_path()).unwrap();
        assert!(
            !String::from_utf8_lossy(&original).contains("allow_resources"),
            "legacy-compatible disabled resource policy can be omitted from shared config"
        );
        let report =
            serde_json::from_slice::<Value>(&cli(&c, &["check", "fixture", "--json"], true).await)
                .unwrap();
        assert_eq!(report["status"], "available");
        assert_eq!(
            report["resources"],
            if resource {
                "advertised"
            } else {
                "notAdvertised"
            }
        );
        assert_eq!(report["cleanup"], "transportClosed");
        assert_eq!(report["tools"], json!([]));
        let methods = peer
            .requests()
            .into_iter()
            .map(|r| {
                if r.method == "DELETE" {
                    r.method
                } else {
                    r.body["method"].as_str().unwrap().to_owned()
                }
            })
            .collect::<Vec<_>>();
        if resource {
            assert_eq!(
                methods,
                ["initialize", "notifications/initialized", "DELETE"]
            );
        } else {
            assert_eq!(
                methods,
                [
                    "initialize",
                    "notifications/initialized",
                    "tools/list",
                    "DELETE"
                ]
            );
        }
        assert_eq!(fs::read(c.root.config_path()).unwrap(), original);

        if resource {
            let n = peer.accepted();
            cli(&c, &["set-resources", "fixture", "allow"], true).await;
            let readback = c.call(json!({"op":"mcpSettings","repo":c.repo}), true);
            assert_eq!(readback["servers"][0]["allowResources"], true);
            assert_eq!(readback["servers"][0]["enabled"], true);
            assert_eq!(readback["servers"][0]["deniedTools"], json!([]));
            // New registrations discover all eligible tools by default.
            // Explicitly select resource-only operation before testing the
            // unchanged stop-before-revoking last grant boundary.
            let narrowed = c.call(
                json!({"op":"mcpWrite","version":readback["version"],"edit":{
                    "action":"update","id":"fixture","enabledTools":[]
                }}),
                true,
            );
            assert_eq!(narrowed["servers"][0]["enabled"], true);
            let enabled =
                serde_json::from_slice::<Value>(&cli(&c, &["list", "--json"], true).await).unwrap();
            assert_eq!(enabled["servers"][0]["enabled"], true);
            assert!(enabled["servers"][0].get("deniedTools").is_none());
            assert_eq!(enabled["servers"][0]["enabledTools"], json!([]));
            let saved = fs::read(c.root.config_path()).unwrap();
            cli(&c, &["set-resources", "fixture", "deny"], false).await;
            assert_eq!(fs::read(c.root.config_path()).unwrap(), saved);
            assert_eq!(
                c.call(
                    json!({"op":"mcpWrite","version":enabled["version"],"edit":{
                        "action":"update","id":"fixture","allowResources": false
                    }}),
                    false
                )["error"]["code"],
                "mcp_stop_before_revoking"
            );
            assert_eq!(fs::read(c.root.config_path()).unwrap(), saved);
            assert_eq!(
                c.call(
                    json!({"op":"mcpWrite","version":enabled["version"],"edit":{
                        "action":"update","id":"fixture","allowResources":true,
                        "destination":{"transport":"streamable_http","url":peer.url("/replacement")}
                    }}),
                    false
                )["error"]["code"],
                "invalid_mcp_edit"
            );
            assert_eq!(fs::read(c.root.config_path()).unwrap(), saved);
            let reset = c.call(json!({"op":"mcpWrite","version":enabled["version"],"edit":{
                "action":"update","id":"fixture","destination":{"transport":"streamable_http","url":peer.url("/replacement")}
            }}), true);
            assert_eq!(reset["servers"][0]["enabled"], false);
            assert_eq!(reset["servers"][0]["allowResources"], false);
            assert_eq!(peer.accepted(), n, "saved mutations/list never reach MCP");
        }
    }
}

#[test]
fn service_settings_save_reopen_and_credential_change_do_not_probe_remote() {
    let c = Case::new();
    let remote = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/v1", remote.local_addr().unwrap());
    let empty = c.call(json!({"op":"modelSettings"}), true);
    let saved = c.call(json!({"op":"saveModelService","version":empty["version"],"draft":{"backend":"custom","baseUrl":endpoint,"auth":{"kind":"environment","variable":"SYNTHETIC_ONLY"}}}), true);
    let id = &saved["savedServiceId"];
    let env = [
        ("SYNTHETIC_ONLY", "fake-key-one"),
        ("SYNTHETIC_REPLACED", "fake-key-two"),
    ];
    let reopened = c.call_with_env(json!({"op":"modelSettings"}), true, &env);
    assert_eq!(reopened["services"][0]["credentialStatus"], "unverified");
    let changed = c.call_with_env(json!({"op":"saveModelService","version":reopened["version"],"draft":{"serviceId":id,"baseUrl":endpoint,"auth":{"kind":"environment","variable":"SYNTHETIC_REPLACED"}}}), true, &env);
    let after = c.call_with_env(json!({"op":"modelSettings"}), true, &env);
    assert_eq!(after["version"], changed["version"]);
    assert!(after["services"][0]["catalogError"].is_null());
    remote.set_nonblocking(true).unwrap();
    assert_eq!(
        remote.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(!c.root.threads_dir().exists());
}

#[test]
fn custom_draft_probe_preserves_bounded_http_failures_without_payloads_or_writes() {
    use std::{
        io::{BufRead, BufReader, Read},
        net::TcpListener,
    };
    let c = Case::new();
    let remote = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/v1", remote.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        for status in [401, 403, 404, 429] {
            let (mut stream, _) = remote.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert!(line.starts_with("POST /v1/chat/completions "));
            let mut length = 0;
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some((key, value)) = line.split_once(':') {
                    if key.eq_ignore_ascii_case("content-length") {
                        length = value.trim().parse().unwrap();
                    }
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body = serde_json::to_string(
                &json!({"error":{"message":"PRIVATE_UPSTREAM_PAYLOAD sk-synthetic-canary"}}),
            )
            .unwrap();
            write!(stream,"HTTP/1.1 {status} Rejected\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
    });
    let state = c.call(json!({"op":"modelSettings"}), true);
    for status in [401, 403, 404, 429] {
        let result = c.call(json!({"op":"probeModelSetup","version":state["version"],"draft":{"backend":"custom","baseUrl":endpoint,"model":"synthetic","protocol":"chat_completions","auth":{"kind":"none"}}}), false);
        assert_eq!(
            result["error"]["code"],
            format!("model_access_http_{status}")
        );
        assert!(!result.to_string().contains("PRIVATE_UPSTREAM_PAYLOAD"));
        assert!(!result.to_string().contains("sk-synthetic-canary"));
    }
    worker.join().unwrap();
    assert!(!c.root.config_path().exists());
    assert!(!c.root.threads_dir().exists());
}

#[test]
fn desktop_catalog_read_timeout_is_not_an_authentication_failure() {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        time::Duration,
    };
    let c = Case::new();
    let remote = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/v1", remote.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = remote.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(line.starts_with("GET /v1/models "));
        loop {
            line.clear();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
        }
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n"
        )
        .unwrap();
        std::thread::sleep(Duration::from_secs(11));
    });
    let initial = c.call(json!({"op":"modelSettings"}), true);
    let saved = c.call(json!({"op":"saveModelService","version":initial["version"],"draft":{"backend":"custom","baseUrl":endpoint,"auth":{"kind":"none"}}}), true);
    let before = fs::read(c.root.config_path()).unwrap();
    let result = c.call(json!({"op":"modelServiceAction","version":saved["version"],"serviceId":saved["savedServiceId"],"action":"refresh"}), true);
    assert_eq!(
        result["services"][0]["catalogErrorCode"],
        "model_access_timeout"
    );
    assert_eq!(result["services"][0]["credentialStatus"], "not_required");
    assert_eq!(fs::read(c.root.config_path()).unwrap(), before);
    worker.join().unwrap();
}

#[test]
fn gemini_developer_setup_is_local_explicit_and_service_scoped() {
    let c = Case::new();
    let first = c.call(json!({"op":"modelSettings"}), true);
    assert!(
        first["providers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["backend"] == "gemini_developer")
    );
    let draft = json!({"backend":"gemini_developer","serviceName":"Gemini fixture","auth":{"kind":"environment","variable":"CLEW_GEMINI_FIXTURE_KEY"}});
    let saved = c.call(
        json!({"op":"saveModelService","version":first["version"],"draft":draft}),
        true,
    );
    let id = saved["savedServiceId"].as_str().unwrap();
    assert!(saved["profiles"].as_array().unwrap().is_empty());
    assert!(saved["defaultProfile"].is_null());
    let service = &saved["services"][0];
    assert_eq!(
        service["baseUrl"],
        "https://generativelanguage.googleapis.com/v1beta/"
    );
    assert_eq!(service["credentialStatus"], "env_missing");
    let added = c.call(json!({"op":"saveModelSetup","version":saved["version"],"draft":{
        "serviceId":id,"model":"explicit-developer-model","protocol":"gemini_generate_content","auth":{"kind":"keep"}
    }}), true);
    assert!(
        added["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .any(|profile| profile["id"] == added["savedProfileId"]
                && profile["protocol"] == "gemini_generate_content")
    );
    assert!(added["defaultProfile"].is_null());
    assert_eq!(added["services"][0]["probeAvailable"], false);
    let probe = c.call(
        json!({"op":"probeModel","version":added["version"],"profileId":added["savedProfileId"]}),
        false,
    );
    assert_eq!(probe["error"]["code"], "probe_destination");
    let cold = c.call(json!({"op":"modelSettings"}), true);
    assert_eq!(cold["profiles"], added["profiles"]);
    // No key exists. Save/list/reopen still finish locally, no remote check.
    let other = c.call(
        json!({"op":"saveModelService","version":cold["version"],"draft":draft}),
        true,
    );
    assert_ne!(other["savedServiceId"], id);
    let removed = c.call(json!({"op":"modelServiceAction","version":other["version"],"serviceId":id,"action":"disconnect"}), true);
    assert_eq!(removed["services"].as_array().unwrap().len(), 1);
    assert_eq!(removed["services"][0]["id"], other["savedServiceId"]);
    assert!(removed["profiles"].as_array().unwrap().is_empty());
}

#[test]
fn gemini_setup_rejects_cross_protocol_endpoint_and_identity_injection_without_write() {
    let c = Case::new();
    let first = c.call(json!({"op":"modelSettings"}), true);
    for patch in [
        json!({"baseUrl":"https://example.invalid/steal"}),
        json!({"protocol":"responses"}),
        json!({"model":"../other"}),
        json!({"auth":{"kind":"google_adc"}}),
        json!({"vertex":{"project":"other","location":"global"}}),
        json!({"reasoningLevels":["high"]}),
    ] {
        let mut draft = json!({"backend":"gemini_developer","model":"gemini-2.5-flash","protocol":"gemini_generate_content","auth":{"kind":"environment","variable":"CLEW_GEMINI_FIXTURE_KEY"}});
        draft
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        let rejected = c.call(
            json!({"op":"saveModelSetup","version":first["version"],"draft":draft}),
            false,
        );
        assert_eq!(rejected["error"]["code"], "invalid_model_setup");
    }
    assert!(!c.root.config_path().exists());
}

#[test]
fn google_vertex_setup_is_local_and_disconnects_only_the_selected_instance() {
    let c = Case::new();
    // Reject any accidental HTTP call without touching Google. A malformed
    // synthetic ADC file must not become a setup failure or a false success
    // claim for the ordinary model request.
    let trap = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    trap.set_nonblocking(true).unwrap();
    let addr = trap.local_addr().unwrap().to_string();
    let proxy = format!("http://{addr}");
    let adc = c.dir.join("synthetic-adc.json");
    let adc_bytes = b"setup must not alter this fixture";
    fs::write(&adc, adc_bytes).unwrap();
    let env = [
        ("HTTPS_PROXY", proxy.as_str()),
        ("HTTP_PROXY", proxy.as_str()),
        ("GOOGLE_APPLICATION_CREDENTIALS", adc.to_str().unwrap()),
        ("GCE_METADATA_HOST", addr.as_str()),
    ];
    let call = |request, success| c.call_with_env(request, success, &env);
    let first = call(json!({"op":"modelSettings"}), true);
    let vertex = first["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["backend"] == "google_vertex")
        .expect("standalone configuration exposes Vertex");
    assert_eq!(vertex["authKind"], "google_adc");
    assert_eq!(vertex["catalogAvailable"], true);
    assert_eq!(vertex["protocols"], json!(["gemini_generate_content"]));
    let draft = json!({
        "backend":"google_vertex","serviceName":"Shared display label",
        "vertex":{"project":"test-project","location":"global"},"auth":{"kind":"google_adc"}
    });
    let saved = call(
        json!({"op":"saveModelService","version":first["version"],"draft":draft}),
        true,
    );
    let id = saved["savedServiceId"].as_str().unwrap();
    let service = &saved["services"][0];
    assert_eq!(service["vertex"], draft["vertex"]);
    assert_eq!(service["authKind"], "google_adc");
    assert_eq!(service["credentialStatus"], "adc_configured");
    assert_eq!(service["catalogAvailable"], true);
    assert_eq!(service["probeAvailable"], false);
    assert!(service["catalogAt"].is_null());
    assert!(saved["profiles"].as_array().unwrap().is_empty());
    assert!(saved["defaultProfile"].is_null());
    let added = call(
        json!({"op":"saveModelSetup","version":saved["version"],"draft":{
            "serviceId":id,"model":"fixture-explicit-vertex","protocol":"gemini_generate_content","auth":{"kind":"keep"}
        }}),
        true,
    );
    let profile = &added["savedProfileId"];
    assert_eq!(added["profiles"][0]["credentialStatus"], "adc_configured");
    assert!(added["defaultProfile"].is_null());
    assert!(call(json!({"op":"settings","repo":c.repo}), true)["workingModel"].is_null());
    assert_eq!(
        call(
            json!({"op":"probeModel","version":added["version"],"profileId":profile}),
            false
        )["error"]["code"],
        "probe_destination"
    );

    let picked = call(
        json!({"op":"saveModelSetup","version":added["version"],"draft":{
            "serviceId":id,"profileId":profile,"makeDefault":true,"model":"fixture-explicit-vertex",
            "protocol":"gemini_generate_content","auth":{"kind":"keep"}
        }}),
        true,
    );
    assert_eq!(picked["defaultProfile"], *profile);
    assert_eq!(
        call(json!({"op":"settings","repo":c.repo}), true)["workingModel"]["profile"],
        *profile
    );
    let changed = call(
        json!({"op":"saveModelService","version":picked["version"],"draft":{
            "serviceId":id,"vertex":{"project":"123456789","location":"us-central1"},"auth":{"kind":"keep"},"confirmShared":true
        }}),
        true,
    );
    assert_eq!(
        changed["services"][0]["vertex"],
        json!({"project":"123456789","location":"us-central1"})
    );
    assert_eq!(changed["defaultProfile"], *profile);

    let other = call(
        json!({"op":"saveModelService","version":changed["version"],"draft":draft}),
        true,
    );
    let other_id = other["savedServiceId"].as_str().unwrap();
    assert_ne!(id, other_id);
    let other_model = call(
        json!({"op":"saveModelSetup","version":other["version"],"draft":{
            "serviceId":other_id,"model":"future-vertex-model","protocol":"gemini_generate_content","auth":{"kind":"keep"}
        }}),
        true,
    );
    let cold = call(json!({"op":"modelSettings"}), true);
    assert_eq!(cold["profiles"], other_model["profiles"]);
    let cat = c.cat();
    let thread = cat.create("vertex-history").unwrap();
    let path = thread.path().to_owned();
    append_rows(&path, "vertex-history");
    drop(thread);
    let history = fs::read(&path).unwrap();

    let removed = call(
        json!({"op":"modelServiceAction","version":cold["version"],"serviceId":id,"action":"disconnect"}),
        true,
    );
    assert_eq!(removed["services"].as_array().unwrap().len(), 1);
    assert_eq!(removed["services"][0]["id"], other_id);
    let remaining = removed["profiles"].as_array().unwrap();
    assert_eq!(remaining.len(), 1);
    assert!(remaining.iter().all(|p| p["service"] == other_id));
    assert!(
        remaining
            .iter()
            .any(|p| p["id"] == other_model["savedProfileId"])
    );
    assert!(removed["defaultProfile"].is_null());
    assert_eq!(
        call(
            json!({"op":"saveModelSetup","version":cold["version"],"draft":{
                "serviceId":id,"model":"late-model","protocol":"gemini_generate_content","auth":{"kind":"keep"}
            }}),
            false
        )["error"]["code"],
        "version_conflict"
    );
    assert_eq!(
        call(json!({"op":"modelSettings"}), true)["profiles"],
        removed["profiles"]
    );
    assert_eq!(fs::read(path).unwrap(), history);
    assert_eq!(fs::read(adc).unwrap(), adc_bytes);
    assert!(matches!(trap.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock));
}

#[test]
fn google_vertex_setup_rejects_incompatible_auth_protocol_and_unsafe_route_without_write() {
    let c = Case::new();
    let first = c.call(json!({"op":"modelSettings"}), true);
    for patch in [
        json!({"baseUrl":"https://example.invalid/steal"}),
        json!({"vertex":null}),
        json!({"vertex":{"project":"../other","location":"global"}}),
        json!({"vertex":{"project":"fixture-project","location":"global.invalid"}}),
        json!({"auth":{"kind":"environment","variable":"FIXTURE_KEY"}}),
        json!({"auth":{"kind":"none"}}),
        json!({"protocol":"chat_completions"}),
    ] {
        let mut draft = json!({
            "backend":"google_vertex","vertex":{"project":"fixture-project","location":"global"},
            "model":"fixture-google-native","protocol":"gemini_generate_content","auth":{"kind":"google_adc"}
        });
        draft
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        let rejected = c.call(
            json!({"op":"saveModelSetup","version":first["version"],"draft":draft}),
            false,
        );
        assert_eq!(rejected["error"]["code"], "invalid_model_setup");
    }
    assert!(!c.root.config_path().exists());
}

#[test]
fn vertex_api_key_is_local_except_for_an_explicit_public_catalog_refresh() {
    use std::io::{BufRead, BufReader};
    use std::time::{Duration, Instant};
    let c = Case::new();
    let trap = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = format!("http://{}", trap.local_addr().unwrap());
    let env = [
        (
            "CLEW_VERTEX_TEST_AUTHORIZATION_KEY",
            "fixture-vertex-not-a-real-key",
        ),
        ("HTTPS_PROXY", proxy.as_str()),
        ("https_proxy", proxy.as_str()),
        ("GCE_METADATA_HOST", "127.0.0.1:9"),
    ];
    let call = |request, success| c.call_with_env(request, success, &env);
    let before = call(json!({"op":"modelSettings"}), true);
    let saved = call(
        json!({"op":"saveModelService","version":before["version"],"draft":{
            "backend":"google_vertex","serviceName":"Vertex Key fixture",
            "auth":{"kind":"environment","variable":"CLEW_VERTEX_TEST_AUTHORIZATION_KEY"}
        }}),
        true,
    );
    let id = saved["savedServiceId"].as_str().unwrap();
    assert!(saved["profiles"].as_array().unwrap().is_empty());
    assert!(saved["defaultProfile"].is_null());
    let service = &saved["services"][0];
    assert_eq!(service["authKind"], "environment");
    assert!(service["vertex"].is_null());
    assert_eq!(service["catalogAvailable"], true);
    assert_eq!(service["probeAvailable"], false);
    let model = call(
        json!({"op":"saveModelSetup","version":saved["version"],"draft":{
            "serviceId":id,"model":"gemini-fixture","protocol":"gemini_generate_content",
            "auth":{"kind":"keep"}
        }}),
        true,
    );
    assert_eq!(model["profiles"][0]["service"], id);
    assert!(model["defaultProfile"].is_null());
    let reopened = call(json!({"op":"modelSettings"}), true);
    assert_eq!(reopened["profiles"], model["profiles"]);
    let serialized = fs::read(c.root.config_path()).unwrap();
    assert!(!String::from_utf8_lossy(&serialized).contains("fixture-vertex-not-a-real-key"));
    let rejected = call(
        json!({"op":"saveModelService","version":reopened["version"],"draft":{
            "serviceId":id, "auth":{"kind":"google_adc"},
            "vertex":{"project":"fixture-project","location":"global"},"confirmShared":true
        }}),
        false,
    );
    assert_eq!(rejected["error"]["code"], "invalid_model_setup");
    assert_eq!(fs::read(c.root.config_path()).unwrap(), serialized);
    let probed = call(
        json!({"op":"probeModel","version":reopened["version"],"profileId":model["savedProfileId"]}),
        false,
    );
    assert_eq!(probed["error"]["code"], "probe_destination");
    trap.set_nonblocking(true).unwrap();
    assert_eq!(
        trap.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock,
        "saving, reopening and rejecting an unsupported probe must not dial"
    );

    // Unlike the passive operations, explicit Refresh attempts a public
    // models.dev download. Refuse the tunnel at our local proxy without
    // reaching the public service, then check the desktop failure contract.
    // The successful anonymous gzip response is exercised by vertex_catalog.
    let listener = trap.try_clone().unwrap();
    let peer = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("no explicit catalog request at fixture proxy: {error}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut request = String::new();
        while !request.ends_with("\r\n\r\n") {
            assert!(reader.read_line(&mut request).unwrap() > 0);
            assert!(request.len() <= 4096);
        }
        assert_eq!(
            request.split_whitespace().take(2).collect::<Vec<_>>(),
            ["CONNECT", "models.dev:443"]
        );
        assert!(!request.contains("fixture-vertex-not-a-real-key"));
        write!(
            stream,
            "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
    });
    let refreshed = call(
        json!({"op":"modelServiceAction","version":reopened["version"],"serviceId":id,
        "action":"refresh"}),
        true,
    );
    peer.join().unwrap();
    assert_eq!(
        refreshed["services"][0]["catalogErrorCode"],
        "model_access_network"
    );
    assert_eq!(refreshed["profiles"], reopened["profiles"]);
    assert_eq!(fs::read(c.root.config_path()).unwrap(), serialized);
    let detached = call(
        json!({"op":"modelServiceAction","version":refreshed["version"],"serviceId":id,
        "action":"disconnect"}),
        true,
    );
    assert!(detached["services"].as_array().unwrap().is_empty());
    assert!(detached["profiles"].as_array().unwrap().is_empty());
    trap.set_nonblocking(true).unwrap();
    assert_eq!(
        trap.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn google_service_save_and_picker_are_local_like_other_sdk_services() {
    let c = Case::new();
    let trap = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = format!("http://{}", trap.local_addr().unwrap());
    let env = [
        ("CLEW_GEMINI_CHOICE_KEY", "fixture-developer-key"),
        ("CLEW_VERTEX_CHOICE_KEY", "fixture-vertex-key"),
        ("HTTPS_PROXY", proxy.as_str()),
        ("https_proxy", proxy.as_str()),
        ("GCE_METADATA_HOST", "127.0.0.1:9"),
    ];
    let call = |request, success| c.call_with_env(request, success, &env);
    let settings = call(json!({"op":"modelSettings"}), true);
    let local = call(
        json!({"op":"saveModelSetup","version":settings["version"],"draft":{
            "backend":"custom","baseUrl":"http://127.0.0.1:9/v1",
            "model":"existing-default","protocol":"chat_completions","makeDefault":true,"auth":{"kind":"none"}
        }}),
        true,
    );
    let mut version = local["version"].clone();
    for (backend, auth, vertex, source) in [
        (
            "openai_sdk",
            json!({"kind":"environment","variable":"CLEW_GEMINI_CHOICE_KEY"}),
            None,
            "endpoint",
        ),
        (
            "gemini_developer",
            json!({"kind":"environment","variable":"CLEW_GEMINI_CHOICE_KEY"}),
            None,
            "endpoint",
        ),
        (
            "glm_sdk",
            json!({"kind":"environment","variable":"CLEW_GEMINI_CHOICE_KEY"}),
            None,
            "bundled_reference",
        ),
        (
            "google_vertex",
            json!({"kind":"environment","variable":"CLEW_VERTEX_CHOICE_KEY"}),
            None,
            "models_dev",
        ),
        (
            "google_vertex",
            json!({"kind":"google_adc"}),
            Some(json!({"project":"fixture-project","location":"global"})),
            "vertex_publisher",
        ),
    ] {
        let mut draft = json!({"backend":backend,"serviceName":"Shared name","auth":auth});
        if let Some(vertex) = vertex {
            draft["vertex"] = vertex;
        }
        let saved = call(
            json!({"op":"saveModelService","version":version,"draft":draft}),
            true,
        );
        let id = &saved["savedServiceId"];
        version = saved["version"].clone();
        let row = saved["services"]
            .as_array()
            .unwrap()
            .iter()
            .find(|service| service["id"] == *id)
            .unwrap();
        assert_eq!(row["catalogSource"], source);
        assert_eq!(row["catalogAvailable"], true);
        assert_eq!(row["connected"], true);
        if row["authKind"] == "environment" {
            assert_eq!(row["credentialStatus"], "unverified");
            assert_eq!(
                row["probeAvailable"],
                backend == "openai_sdk" || backend == "glm_sdk"
            );
            let absent = c.call(json!({"op":"modelSettings"}), true);
            let absent = absent["services"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"] == *id)
                .unwrap();
            assert_eq!(absent["credentialStatus"], "env_missing");
            assert_eq!(absent["connected"], false);
        }
        let bytes = fs::read(c.root.config_path()).unwrap();
        let choice = call(json!({"op":"settings","repo":c.repo}), true);
        assert_eq!(choice["defaultProfile"], local["savedProfileId"]);
        assert_eq!(choice["workingModel"]["profile"], local["savedProfileId"]);
        assert!(
            choice["profiles"]
                .as_array()
                .unwrap()
                .iter()
                .all(|profile| profile["service"] != *id)
        );
        assert_eq!(fs::read(c.root.config_path()).unwrap(), bytes);
    }
    trap.set_nonblocking(true).unwrap();
    assert_eq!(
        trap.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn existing_vertex_refresh_keeps_default_hidden_handsaved_model_and_scopes_the_result() {
    let c = Case::new();
    fs::create_dir_all(c.root.path()).unwrap();
    let document = json!({"models":{
        "default_profile":"manual",
        "services":{
          "old-key":{"backend":"google_vertex","display_name":"Old Vertex","auth":{"type":"bearer_env","variable":"OLD_VERTEX"}},
          "other-key":{"backend":"google_vertex","display_name":"Old Vertex","auth":{"type":"bearer_env","variable":"OTHER_VERTEX"}},
          "adc":{"backend":"google_vertex","display_name":"ADC","auth":{"type":"google_adc"},"vertex":{"project":"example-project","location":"asia-northeast1"}}
        },
        "profiles":{
          "manual":{"service":"old-key","display_name":"My older profile","model":"gemini-3.8-flash",
          "protocol":"gemini_generate_content","visible":false,"reasoning":{"mode":"service_default"},
          "context_window_tokens":64000,"max_output_tokens":4096,"output_reserve_tokens":4096,"compact_threshold_tokens":40000}
        }
    }});
    let before = document.to_string();
    fs::write(c.root.config_path(), &before).unwrap();
    let env = [
        ("OLD_VERTEX", "synthetic-key-for-this-test"),
        ("OTHER_VERTEX", "synthetic-other-key"),
    ];
    let call = |request, success| c.call_with_env(request, success, &env);
    let snapshot = call(json!({"op":"modelSettings"}), true);
    assert_eq!(snapshot["profiles"].as_array().unwrap().len(), 1);
    assert_eq!(fs::read_to_string(c.root.config_path()).unwrap(), before);
    let refreshed = call(
        json!({"op":"modelServiceAction","version":snapshot["version"],"serviceId":"old-key","action":"refresh"}),
        true,
    );
    assert_eq!(refreshed["defaultProfile"], "manual");
    let rows = refreshed["profiles"].as_array().unwrap();
    assert!(rows.len() > 3);
    assert!(rows.iter().all(|profile| profile["service"] == "old-key"));
    let same: Vec<_> = rows
        .iter()
        .filter(|p| p["model"] == "gemini-3.8-flash")
        .collect();
    assert_eq!(same.len(), 1);
    assert_eq!(same[0]["id"], "manual");
    assert_eq!(same[0]["visible"], false);
    assert_eq!(same[0]["displayName"], "My older profile");
    assert_eq!(same[0]["contextWindowTokens"], 64000);
    let reopened = call(json!({"op":"modelSettings"}), true);
    assert_eq!(reopened["profiles"], refreshed["profiles"]);
    let again = call(
        json!({"op":"modelServiceAction","version":reopened["version"],"serviceId":"old-key","action":"refresh"}),
        true,
    );
    assert_eq!(again["profiles"], reopened["profiles"]);
    let chat = call(json!({"op":"settings","repo":c.repo}), true);
    assert!(
        chat["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["id"] != "manual")
    );
    assert_eq!(chat["workingModel"]["profile"], "manual");
}

#[test]
fn vertex_key_uses_the_normal_catalog_job_after_local_service_save() {
    let c = Case::new();
    let env = [("CLEW_VERTEX_PARITY_KEY", "not-a-real-key")];
    let call = |request, success| c.call_with_env(request, success, &env);
    let before = call(json!({"op":"modelSettings"}), true);
    let saved = call(
        json!({"op":"saveModelService","version":before["version"],"draft":{
            "backend":"google_vertex","serviceName":"Vertex catalog parity",
            "auth":{"kind":"environment","variable":"CLEW_VERTEX_PARITY_KEY"}
        }}),
        true,
    );
    let id = &saved["savedServiceId"];
    let refreshed = call(
        json!({"op":"modelServiceAction",
        "version":saved["version"],"serviceId":id,"action":"refresh"}),
        true,
    );
    assert!(
        saved["profiles"].as_array().unwrap().is_empty(),
        "saving a connection must not expand hardcoded profiles"
    );
    assert!(refreshed["profiles"].as_array().unwrap().len() > 3);
    assert!(refreshed["profiles"].as_array().unwrap().iter().all(|row| {
        row["id"]
            .as_str()
            .is_some_and(|id| id.starts_with("model-"))
    }));
    assert!(refreshed["defaultProfile"].is_null());
    assert!(refreshed["services"][0]["catalogAt"].is_string());
    let reopened = call(json!({"op":"modelSettings"}), true);
    assert_eq!(reopened["profiles"], refreshed["profiles"]);
}

#[cfg(windows)]
#[test]
fn plugin_update_with_locked_old_package_retries_cleanup_without_uninstalling() {
    use std::os::windows::fs::OpenOptionsExt;
    let c = Case::new();
    let source = c.dir.join("revision-fixture");
    fs::create_dir(&source).unwrap();
    let id = "revision-fixture";
    let install = |version: &str| {
        let manifest = json!({"$schema":"https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
            "name":id, "version":version});
        fs::write(source.join("plugin.json"), manifest.to_string()).unwrap();
        fs::write(source.join("mcp.json"), r#"{"$schema":"https://agent-plugins.org/schemas/1.0.0/mcp.schema.json","mcpServers":{"revision_reader":{"type":"streamable-http","url":"https://external-plugin.example/mcp"}}}"#).unwrap();
        let settings = c.call(json!({"op":"pluginsSettings"}), true);
        let package = c.call(
            json!({"op":"pluginsExternalPreview","version":settings["version"],
            "source":{"kind":"local","path":source}}),
            true,
        );
        let digest = package["package"]["digest"].as_str().unwrap();
        let reply = c.call(
            json!({"op":"pluginsExternalInstall","version":package["version"],
            "source":{"kind":"local","path":source},"expectedId":id,"expectedDigest":digest}),
            true,
        );
        (
            reply,
            clew::plugins::external_directory(&c.root, id, digest),
        )
    };
    let row = |reply: &Value| {
        reply["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap()
            .clone()
    };
    let (_, old) = install("1.0.0");
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(old.join("plugin.json"))
        .unwrap();
    let (updated, active) = install("2.0.0");
    assert_eq!(row(&updated)["cleanupPending"], true);
    assert_eq!(row(&updated)["packageReady"], true);
    assert_eq!(row(&updated)["version"], "2.0.0");
    drop(lock);
    let clean = c.call(
        json!({"op":"pluginsWrite","version":updated["version"],
        "pluginId":id,"action":"retry_cleanup"}),
        true,
    );
    assert_eq!(row(&clean)["cleanupPending"], false);
    assert_eq!(row(&clean)["installed"], true);
    assert!(active.exists() && !old.exists());
    c.call(
        json!({"op":"pluginsWrite","version":clean["version"],"pluginId":id,"action":"uninstall"}),
        true,
    );
    assert!(!active.exists());
}

#[test]
fn global_plugin_diagnostics_reach_their_proxy_under_default_shell_deny() {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        time::{Duration, Instant},
    };
    let c = Case::new();
    let plugin_settings = c.call(json!({"op":"pluginsSettings"}), true);
    let installed = c.call(
        json!({
            "op":"pluginsWrite","version":plugin_settings["version"],
            "pluginId":"context7","action":"install"
        }),
        true,
    );
    let source = c.dir.join("external-fixture");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("plugin.json"), r#"{"$schema":"https://agent-plugins.org/schemas/1.0.0/plugin.schema.json","name":"fixture-global","version":"1.0.0"}"#).unwrap();
    fs::write(source.join("mcp.json"), r#"{"$schema":"https://agent-plugins.org/schemas/1.0.0/mcp.schema.json","mcpServers":{"fixture_public":{"type":"streamable-http","url":"https://external-plugin.example/mcp"}}}"#).unwrap();
    let package = c.call(
        json!({"op":"pluginsExternalPreview","version":installed["version"],
        "source":{"kind":"local","path":source}}),
        true,
    );
    let installed = c.call(
        json!({"op":"pluginsExternalInstall","version":package["version"],
        "source":{"kind":"local","path":source},"expectedId":package["package"]["id"],
        "expectedDigest":package["package"]["digest"]}),
        true,
    );
    let before = fs::read(c.root.config_path()).unwrap();
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    proxy.set_nonblocking(true).unwrap();
    let address = format!("http://{}", proxy.local_addr().unwrap());
    let observed = std::thread::spawn(move || {
        let mut lines = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(25);
        while lines.len() < 3 && Instant::now() < deadline {
            let (mut stream, _) = match proxy.accept() {
                Ok(value) => value,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(error) => panic!("local proxy accept: {error}"),
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut reader = BufReader::new(&stream);
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
            }
            lines.push(first);
            // Never tunnel; there is no public request or TLS/data exchange.
            stream
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                .unwrap();
        }
        lines
    });
    let env = [("HTTPS_PROXY", address.as_str())];
    let checked = c.call_with_env(
        json!({
            "op":"pluginsCheck","version":installed["version"],"pluginId":"context7"
        }),
        true,
        &env,
    );
    let context7 = checked["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "context7")
        .unwrap();
    assert_eq!(context7["mcpStatus"], "error");
    let preview = c.call_with_env(json!({
        "op":"pluginsExternalPreview","version":checked["version"],
        "source":{"kind":"github","repository":"https://github.com/fixture/op-snapshot","reference":"0123456789abcdef0123456789abcdef01234567"}
    }), false, &env);
    assert_eq!(preview["error"]["code"], "plugin_fetch_connection");
    let external = c.call_with_env(
        json!({
            "op":"pluginsExternalProbe","version":checked["version"],
            "pluginId":"fixture-global","serverId":"fixture_public"
        }),
        true,
        &env,
    );
    assert_eq!(external["status"], "unavailable");
    assert_eq!(external["diagnostic"], "McpNetworkProxy");
    assert_eq!(external["tools"], json!([]));
    let seen = observed.join().unwrap();
    assert_eq!(seen.len(), 3, "{seen:?}");
    assert!(
        seen[0].starts_with("CONNECT mcp.context7.com:443 "),
        "{seen:?}"
    );
    assert!(
        seen[1].starts_with("CONNECT ") && seen[1].contains("github"),
        "{seen:?}"
    );
    assert!(
        seen[2].starts_with("CONNECT external-plugin.example:443 "),
        "{seen:?}"
    );
    assert_eq!(fs::read(c.root.config_path()).unwrap(), before);
}

#[tokio::test]
async fn projectless_desktop_stdio_probe_requires_a_project_before_launch() {
    use std::time::Duration;
    use tokio::{io::AsyncWriteExt, process::Command as AsyncCommand, time::timeout};
    let c = Case::new();
    let added = c.call(
        json!({
            "op":"mcpWrite","version":"missing","edit":{
                "action":"add","id":"fixture","destination":{
                    "transport":"stdio","command":c.repo.join("must-not-launch")
                }
            }
        }),
        true,
    );
    let mut process = AsyncCommand::from(c.command())
        .args(["desktop-data", "--mcp-probe"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut pipe = process.stdin.take().unwrap();
    let request = json!({"op":"mcpCheck","version":added["version"],"id":"fixture"});
    pipe.write_all(format!("{request}\n").as_bytes())
        .await
        .unwrap();
    let output = timeout(Duration::from_secs(5), process.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    drop(pipe);
    assert!(!output.status.success());
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["error"]["code"], "mcp_project_required");
}

#[cfg(unix)]
#[test]
fn global_gh_status_rejects_installs_inside_any_registered_project() {
    use std::os::unix::fs::symlink;
    let c = Case::new();
    let initial = c.call(json!({"op":"pluginsSettings"}), true);
    let installed = c.call(
        json!({"op":"pluginsWrite","version":initial["version"],
        "pluginId":"github","action":"install"}),
        true,
    );
    let bin = c.dir.join("bin");
    fs::create_dir(&bin).unwrap();
    // If this candidate were launched it would return success regardless of
    // the gh arguments, rather than the required "unavailable" decision.
    fs::copy("/usr/bin/true", c.other.join("gh")).unwrap();
    symlink(c.other.join("gh"), bin.join("gh")).unwrap();
    let env = [("PATH", bin.to_str().unwrap())];
    let result = c.call_with_env(
        json!({
            "op":"pluginsGhStatus","version":installed["version"],"pluginId":"github",
            "excludedRepos":[c.repo,c.other]
        }),
        true,
        &env,
    );
    assert_eq!(result, json!({"status":"unavailable"}));
}

#[tokio::test]
async fn configured_socks5_routes_builtin_catalog_by_name_without_a_project() {
    use std::time::Duration;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        time::timeout,
    };
    let c = Case::new();
    let before = c.call(json!({"op":"pluginsSettings"}), true);
    let installed = c.call(
        json!({"op":"pluginsWrite","version":before["version"],
        "pluginId":"context7","action":"install"}),
        true,
    );
    let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("socks5://{}", proxy.local_addr().unwrap());
    let connect = tokio::task::spawn_blocking(move || {
        c.call_with_env(
            json!({"op":"pluginsCheck","version":installed["version"],
            "pluginId":"context7"}),
            true,
            &[("HTTPS_PROXY", &address)],
        )
    });
    let fixture = async {
        let (mut stream, _) = proxy.accept().await.unwrap();
        let mut greeting = [0; 3];
        stream.read_exact(&mut greeting).await.unwrap();
        assert_eq!(greeting, [5, 1, 0]);
        stream.write_all(&[5, 0]).await.unwrap();
        let mut header = [0; 5];
        stream.read_exact(&mut header).await.unwrap();
        assert_eq!(&header[..4], &[5, 1, 0, 3]);
        let mut domain = vec![0; header[4] as usize];
        stream.read_exact(&mut domain).await.unwrap();
        assert_eq!(domain, b"mcp.context7.com");
        assert_eq!(stream.read_u16().await.unwrap(), 443);
        // Refuse the fixture connect; it never opens a connection to the provider.
        stream
            .write_all(&[5, 2, 0, 1, 0, 0, 0, 0, 0, 0])
            .await
            .unwrap();
    };
    let ((), state) = timeout(Duration::from_secs(10), async {
        tokio::join!(fixture, connect)
    })
    .await
    .unwrap();
    let state = state.unwrap();
    let item = state["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == "context7")
        .unwrap();
    assert_eq!(item["diagnostic"], "McpNetworkProxy");
}

#[test]
fn plugin_preview_reports_the_observed_package_limit_without_truncation() {
    let c = Case::new();
    let source = c.other.join("multi-file-plugin");
    fs::create_dir_all(source.join("scripts")).unwrap();
    fs::write(
        source.join("plugin.json"),
        r#"{"$schema":"https://agent-plugins.org/schemas/1.0.0/plugin.schema.json","name":"fixture-limit"}"#,
    )
    .unwrap();
    fs::write(
        source.join("mcp.json"),
        r#"{"$schema":"https://agent-plugins.org/schemas/1.0.0/mcp.schema.json","mcpServers":{"fixture_limit":{"type":"stdio","command":"node","args":["${CLEW_PLUGIN_ROOT}/scripts/boot.js"]}}}"#,
    )
    .unwrap();
    let script = fs::File::create(source.join("scripts/boot.js")).unwrap();
    let limit = 16 * 1024 * 1024;
    script.set_len(limit + 1).unwrap();
    let version = c.call(json!({"op":"pluginsSettings"}), true)["version"].clone();
    let preview = json!({"op":"pluginsExternalPreview","version":version,
        "source":{"kind":"local","path":source}});
    let rejected = c.call(preview.clone(), false);
    let detail = &rejected["error"];
    assert_eq!(detail["code"], "plugin_package_too_large");
    assert_eq!(
        detail["limitExceeded"],
        json!({
            "kind":"file_bytes", "actual":(limit + 1).to_string(), "limit":limit.to_string()
        })
    );
    assert!(
        detail["message"]
            .as_str()
            .unwrap()
            .contains("Single file size")
    );
    assert_eq!(
        c.call(json!({"op":"pluginsSettings"}), true)["version"],
        version
    );
    script.set_len(2 * 1024 * 1024).unwrap();
    assert_eq!(
        c.call(preview.clone(), true)["package"]["id"],
        "fixture-limit"
    );

    // 3 existing files + 997 modules; the scripts directory does not count.
    for index in 0..997 {
        fs::write(
            source.join("scripts").join(format!("module-{index}.js")),
            "",
        )
        .unwrap();
    }
    assert_eq!(
        c.call(preview.clone(), true)["package"]["id"],
        "fixture-limit"
    );
    fs::write(source.join("scripts/excess.js"), "").unwrap();
    let rejected = c.call(preview, false);
    assert_eq!(
        rejected["error"]["limitExceeded"],
        json!({"kind":"entries","actual":"1001","limit":"1000"})
    );
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn builtin_oauth_disconnect_accepts_desktop_action_and_preserves_install() {
    let c = Case::new();
    for id in ["notion", "google-workspace"] {
        let initial = c.call(json!({"op":"pluginsSettings"}), true);
        let installed = c.call(
            json!({"op":"pluginsWrite","version":initial["version"],
            "pluginId":id,"action":"install"}),
            true,
        );
        c.call(
            json!({"op":"pluginsWrite","version":installed["version"],
            "pluginId":id,"action":"oauth_disconnect"}),
            true,
        );
        let saved = c.call(json!({"op":"pluginsSettings"}), true);
        let row = saved["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == id)
            .unwrap();
        assert_eq!(row["installed"], true);
        assert_eq!(row["enabled"], true);
        assert_eq!(row["status"], "needs_setup");
        if id == "notion" {
            assert_eq!(row["authorization"], "signedOut");
        } else {
            assert!(row["google"]["email"].is_null());
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn google_workspace_private_login_rejects_invalid_client_without_saving_secrets() {
    let c = Case::new();
    let initial = c.call(json!({"op":"pluginsSettings"}), true);
    let installed=c.call(json!({"op":"pluginsWrite","version":initial["version"],"pluginId":"google-workspace","action":"install"}),true);
    let plugin = installed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == "google-workspace")
        .unwrap();
    assert_eq!(plugin["authKind"], "googleWorkspace");
    assert_eq!(plugin["mcp"]["transport"], "google");
    assert_eq!(plugin["mcp"]["enabledTools"], json!([]));
    assert_eq!(plugin["status"], "needs_setup");
    assert_eq!(plugin["google"]["hasClient"], false);
    let mut child = c
        .command()
        .args(["desktop-data", "--mcp-login"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    writeln!(pipe,"{}",json!({"op":"mcpLogin","id":"clew_google_workspace","pluginId":"google-workspace","version":installed["version"],"google":{"clientId":"invalid","clientSecret":"SYNTHETIC-GOOGLE-SECRET"}})).unwrap();
    let output = child.wait_with_output().unwrap();
    drop(pipe);
    assert!(!output.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["error"]["code"],
        "google_invalid_client"
    );
    for bytes in [
        output.stdout,
        output.stderr,
        fs::read(c.root.config_path()).unwrap(),
    ] {
        assert!(!String::from_utf8_lossy(&bytes).contains("SYNTHETIC-GOOGLE-SECRET"));
    }
    let current = c.call(json!({"op":"pluginsSettings"}), true);
    assert_eq!(current["version"], installed["version"]);
    c.call(json!({"op":"pluginsWrite","version":current["version"],"pluginId":"google-workspace","action":"uninstall"}),true);
}

#[test]
fn project_memory_management_is_bound_persistent_and_explicitly_promoted() {
    use clew::{ToolExecutor, ToolRegistry};
    let f = Case::new();
    let query = |repo: &std::path::Path, request: Value| json!({"op":"projectMemory","repo":repo,"request":request});
    let write=f.call(query(&f.repo,json!({"op":"write","name":"tests.md","content":"# tests\nRun cargo test -- --test-threads=1"})),true);
    assert!(write.to_string().contains("saved"));
    let list = f.call(query(&f.repo, json!({"op":"list"})), true);
    assert!(list.to_string().contains("tests.md"));
    let other = f.call(query(&f.other, json!({"op":"list"})), true);
    assert!(!other.to_string().contains("tests.md"));
    assert_eq!(fs::read_dir(&f.repo).unwrap().count(), 0);
    let mut live =
        ToolRegistry::new(RepositoryBinding::new(&f.repo).unwrap()).with_project_memory(&f.root);
    assert!(live.memory_context().unwrap().contains("tests.md"));
    f.call(
        query(&f.repo, json!({"op":"set_enabled","enabled":false})),
        true,
    );
    live.refresh_project_instructions().unwrap();
    assert!(live.memory_context().is_none());
    f.call(
        query(&f.repo, json!({"op":"set_enabled","enabled":true})),
        true,
    );
    live.refresh_project_instructions().unwrap();
    assert!(live.memory_context().unwrap().contains("tests.md"));
    let preview = f.call(
        query(&f.repo, json!({"op":"preview_promote","name":"tests.md"})),
        true,
    );
    assert!(!f.repo.join("AGENTS.md").exists());
    // Desktop-data has the same explicit confirmation token as the visible clients.
    let data = preview.get("data").unwrap_or(&preview);
    let version = data
        .get("version")
        .or_else(|| preview.get("result").and_then(|v| v.get("version")))
        .unwrap();
    f.call(
        query(
            &f.repo,
            json!({"op":"confirm_promote","name":"tests.md","version":version}),
        ),
        true,
    );
    assert!(
        fs::read_to_string(f.repo.join("AGENTS.md"))
            .unwrap()
            .contains("--test-threads=1")
    );
}

#[test]
fn project_memory_real_stdin_saves_large_escaped_markdown() {
    let f = Case::new();
    let content = "quoted \"line\"\\path\n".repeat(12000);
    assert!(content.len() > 64 * 1024);
    f.call(json!({"op":"projectMemory","repo":f.repo,"request":{"op":"write","name":"large.md","content":content}}),true);
    let store = clew::project_memory::MemoryStore::new(&f.root, &f.repo).unwrap();
    assert_eq!(
        fs::read_to_string(store.directory().join("large.md")).unwrap(),
        content
    );
    assert_eq!(fs::read_dir(&f.repo).unwrap().count(), 0);
}
