use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

const FRAME_LIMIT: usize = 4 * 1024 * 1024;
fn string(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}
fn array(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

#[derive(Clone, Default)]
pub struct Session {
    pub rows: Arc<Vec<Value>>,
    pub preview: String,
    pub turn: Option<u64>,
    pub approval: BTreeMap<u64, Value>,
    pub context: Value,
    pub mode: Value,
    pub attached: bool,
    pub thread: String,
    pub model: Value,
    pub edit_sequence: u64,
    pub steers_accepted: u64,
    pub history_revision: u64,
    seq: u64,
}
impl Session {
    pub fn apply(&mut self, f: Value) {
        match f["kind"].as_str() {
            Some("event") => {
                let Some(seq) = f["seq"].as_u64() else { return };
                let e = &f["event"];
                let turn = e["turn"].as_u64();
                // Production previews are replaceable seq=0 frames; reliable
                // delivery and duplicate rejection use the positive cursor.
                if seq == 0 {
                    if turn == self.turn && turn.is_some() && e["type"] == "preview" {
                        self.preview = string(&e["text"]);
                    }
                    return;
                }
                if seq <= self.seq {
                    return;
                }
                self.seq = seq;
                match e["type"].as_str() {
                    Some("turn_started") if turn.is_some() => {
                        self.turn = turn;
                        self.preview.clear();
                        self.context = Value::Null;
                    }
                    Some("edit_committed") => {
                        self.edit_sequence = e["sequence"].as_u64().unwrap_or_default();
                        self.preview.clear();
                        self.approval.clear();
                        self.context = Value::Null;
                    }
                    Some("preview_started" | "preview_withdrawn") => self.preview.clear(),
                    Some("assistant_committed") if self.turn == turn && turn.is_some() => {
                        Arc::make_mut(&mut self.rows)
                            .push(json!({"kind":"assistant", "text":e["content"]}));
                        self.preview.clear();
                    }
                    Some("input_recorded") if self.turn == turn && turn.is_some() => {
                        Arc::make_mut(&mut self.rows)
                            .push(json!({"kind":"user","text":e["content"]}));
                    }
                    Some("tool_invocation") if self.turn == turn && turn.is_some() => {
                        Arc::make_mut(&mut self.rows).push(json!({"kind":"tool_call","text":e["tool"],"call":e["call"],"turn":e["turn"],"step":e["step"]}));
                    }
                    Some("tool_finished" | "tool_rejected" | "tool_aborted" | "tool_started")
                        if self.turn == turn && turn.is_some() =>
                    {
                        if let Some(row) =
                            Arc::make_mut(&mut self.rows).iter_mut().rev().find(|v| {
                                v["kind"] == "tool_call"
                                    && v["call"] == e["call"]
                                    && v["turn"] == e["turn"]
                                    && v["step"] == e["step"]
                            })
                        {
                            row["activity"] = e["type"].clone();
                        }
                    }
                    Some("context_tokens_measured") if self.turn == turn && turn.is_some() => {
                        self.context = e["context"].clone()
                    }
                    Some("turn_result" | "turn_cancelled" | "turn_completed" | "turn_failed")
                        if turn.is_none() || turn == self.turn =>
                    {
                        self.turn = None;
                        self.preview.clear();
                        self.approval.clear();
                    }
                    _ => {}
                }
            }
            Some("approval") => {
                let v = &f["request"];
                if let Some(id) = v["request_id"].as_u64()
                    && v["thread_id"].as_str() == Some(self.thread.as_str())
                {
                    self.approval.insert(id, v.clone());
                }
            }
            Some("approval_failed" | "approval_invalidated") => {
                if let Some(id) = f["request_id"].as_u64() {
                    self.approval.remove(&id);
                }
            }
            _ => {}
        }
    }
}

#[derive(Default)]
pub struct ViewModel {
    pub projects: Vec<String>,
    pub repo: Option<String>,
    pub threads: Vec<Value>,
    pub thread: Option<String>,
    pub locale: String,
    pub conversation: Session,
    pub files: Vec<clew_workspace::FileEntry>,
    pub folder: String,
    pub file_matches: (String, Vec<clew_workspace::FileEntry>),
    pub changes: Vec<clew_workspace::ChangedFile>,
    pub patch: Option<clew_workspace::Patch>,
    pub search_results: Vec<Value>,
    pub search_busy: bool,
    pub search_incomplete: bool,
    pub child_records: Vec<Value>,
    pub settings: Value,
    pub fork_candidates: Vec<Value>,
    pub error: String,
}

pub enum Action {
    Boot,
    RefreshProjects,
    Project(String),
    AddProject(String),
    Open(String),
    New,
    Send(String),
    Interrupt,
    Approve(u64, &'static str),
    Files(String),
    FindFiles(String),
    Changes,
    Patch(String),
    Search(String),
    OpenSearch(String, String),
    Children,
    Child(String),
    ForkPoints,
    MakeFork(Option<u64>),
    Fork(String, Option<u64>),
    SelectModel(String),
    SetPermission(&'static str),
    Edit(Value, String),
}

enum Inbound {
    Action(Action),
    Frame(u64, Value),
    Closed(u64),
    SearchResult(u64, Vec<Value>, bool),
    FileMatches(String, String, Vec<clew_workspace::FileEntry>),
    CloseClient,
}

pub struct Client {
    tx: Sender<Inbound>,
    rx: Receiver<ViewModel>,
    waker: Arc<Mutex<Option<rune::Waker>>>,
}

struct Peer {
    generation: u64,
    child: Child,
    input: ChildStdin,
    next: u64,
    pending: BTreeMap<u64, String>,
    ready: bool,
    starting: bool,
    queued: Vec<(String, Value)>,
    edit_waiting: Option<(Value, String, String, String)>,
}

impl Peer {
    fn send(&mut self, tag: &str, command: Value) -> Result<(), String> {
        self.next += 1;
        let id = self.next;
        serde_json::to_writer(&mut self.input, &json!({"id":id,"command":command}))
            .map_err(|e| e.to_string())?;
        writeln!(self.input).map_err(|e| e.to_string())?;
        self.input.flush().map_err(|e| e.to_string())?;
        self.pending.insert(id, tag.into());
        Ok(())
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        // Close is best effort; EOF remains the server's lifecycle signal.
        let _ = self.send("close", json!({"method":"close"}));
        let until = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while std::time::Instant::now() < until {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(std::time::Duration::from_millis(5));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn locate_binary() -> PathBuf {
    if let Some(path) = std::env::var_os("CLEW_RUNE_BACKEND") {
        return path.into();
    }
    let name = if cfg!(windows) { "clew.exe" } else { "clew" };
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for path in [dir.join(name), dir.join("../Resources/bin").join(name)] {
            if path.is_file() {
                return path;
            }
        }
    }
    #[cfg(target_os = "macos")]
    for root in [
        "/Applications/Clew Desktop.app/Contents/Resources/bin",
        "/Applications/Clew Desktop.app/Contents/Resources/bin/aarch64-apple-darwin",
    ] {
        let path = Path::new(root).join(name);
        if path.is_file() {
            return path;
        }
    }
    let home = std::env::var_os("HOME");
    #[cfg(windows)]
    let homes = [home, std::env::var_os("USERPROFILE")];
    #[cfg(not(windows))]
    let homes = [home];
    for home in homes.into_iter().flatten().filter(|path| !path.is_empty()) {
        let path = PathBuf::from(home).join(".local/bin").join(name);
        if path.is_file() {
            return path;
        }
    }
    PathBuf::from(name)
}

struct Parked {
    peer: Peer,
    repo: String,
    thread: Option<String>,
    session: Session,
}
struct Engine {
    bin: PathBuf,
    model: ViewModel,
    peer: Option<Peer>,
    tx: Sender<Inbound>,
    peer_number: u64,
    parked: BTreeMap<u64, Parked>,
    counter: u64,
    search_number: u64,
    next_permission: Option<&'static str>,
}

fn presentation_root() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|v| v.join("Library/Application Support"))
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|v| v.join(".config"))
            })
    }
}

// Read Electron’s presentation store without ever changing it. Extra Rune
// folders are persisted separately, including folders with no saved threads.
fn registered_projects(path: &Path) -> Vec<String> {
    let Ok(file) = std::fs::File::open(path) else {
        return vec![];
    };
    let mut bytes = Vec::new();
    if file
        .take(3 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .ok()
        .is_none_or(|n| n > 3 * 1024 * 1024)
    {
        return vec![];
    }
    let Ok(doc) = serde_json::from_slice::<Value>(&bytes) else {
        return vec![];
    };
    array(&doc["projects"])
        .iter()
        .filter_map(|p| {
            let path = Path::new(p["path"].as_str()?);
            if path.is_absolute() && path.is_dir() {
                Some(path.to_string_lossy().into_owned())
            } else {
                None
            }
        })
        .collect()
}

fn store_project(path: &Path, project: &str) -> std::io::Result<()> {
    let mut projects = registered_projects(path);
    if projects.iter().any(|entry| entry == project) {
        return Ok(());
    }
    projects.push(project.to_owned());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension(format!("{}.json.tmp", std::process::id()));
    let document =
        json!({"projects": projects.iter().map(|path| json!({"path": path})).collect::<Vec<_>>()});
    let result = std::fs::write(&temporary, serde_json::to_vec(&document)?)
        .and_then(|_| std::fs::rename(&temporary, path));
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

fn command_for(bin: &Path) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

fn data(bin: &Path, value: Value) -> Result<Value, String> {
    let mut p = command_for(bin)
        .arg("desktop-data")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdin = p.stdin.take().ok_or("missing sidecar input")?;
    serde_json::to_writer(&mut stdin, &value).map_err(|e| e.to_string())?;
    drop(stdin);
    let stdout = p.stdout.take().ok_or("missing sidecar stdout")?;
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout
            .take((FRAME_LIMIT + 1) as u64)
            .read_to_end(&mut bytes)
            .map(|_| bytes);
        let _ = tx.send(read);
    });
    let bytes = match rx.recv_timeout(std::time::Duration::from_secs(8)) {
        Ok(Ok(bytes)) if bytes.len() <= FRAME_LIMIT => bytes,
        _ => {
            let _ = p.kill();
            let _ = p.wait();
            return Err("data_query_timeout_or_size".into());
        }
    };
    let status = p.wait().map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(v["error"]["code"]
            .as_str()
            .unwrap_or("sidecar_request_failed")
            .into());
    }
    Ok(v)
}

impl Client {
    pub fn new() -> Self {
        let (tx, input) = mpsc::channel();
        let (output, rx) = mpsc::channel();
        let outbound = tx.clone();
        let waker = Arc::new(Mutex::new(None::<rune::Waker>));
        let wake = waker.clone();
        thread::spawn(move || {
            let mut engine = Engine {
                bin: locate_binary(),
                model: ViewModel::default(),
                peer: None,
                tx: outbound,
                peer_number: 0,
                parked: BTreeMap::new(),
                counter: 0,
                search_number: 0,
                next_permission: None,
            };
            for msg in input {
                if matches!(&msg, Inbound::CloseClient) {
                    break;
                }
                if let Inbound::Action(Action::Boot) = &msg {
                    if let Err(e) = engine.action(Action::Boot) {
                        engine.model.error = e;
                    }
                } else {
                    let result = match msg {
                        Inbound::Action(a) => engine.action(a),
                        Inbound::Frame(n, f)
                            if engine.peer.as_ref().is_some_and(|p| p.generation == n) =>
                        {
                            engine.frame(f)
                        }
                        Inbound::Frame(n, f) if engine.parked.contains_key(&n) => {
                            engine.background_frame(n, f)
                        }
                        Inbound::Closed(n)
                            if engine.peer.as_ref().is_some_and(|p| p.generation == n) =>
                        {
                            engine.peer.take();
                            engine.model.conversation.turn = None;
                            engine.model.conversation.attached = false;
                            engine.model.conversation.approval.clear();
                            engine.model.conversation.preview.clear();
                            Ok(())
                        }
                        Inbound::SearchResult(n, rows, incomplete) if n == engine.search_number => {
                            engine.model.search_results = rows;
                            engine.model.search_busy = false;
                            engine.model.search_incomplete = incomplete;
                            Ok(())
                        }
                        Inbound::FileMatches(repo, query, rows)
                            if engine.model.repo.as_deref() == Some(&repo)
                                && engine.model.file_matches.0 == query =>
                        {
                            engine.model.file_matches.1 = rows;
                            Ok(())
                        }
                        Inbound::Closed(n) => {
                            engine.parked.remove(&n);
                            Ok(())
                        }
                        _ => continue,
                    };
                    if let Err(e) = result {
                        engine.model.error = e;
                    }
                }
                if output.send(engine.snapshot()).is_err() {
                    break;
                }
                if let Ok(w) = wake.lock()
                    && let Some(w) = w.as_ref()
                {
                    w();
                }
            }
        });
        let result = Self { tx, rx, waker };
        result.submit(Action::Boot);
        result
    }
    pub fn submit(&self, action: Action) {
        let _ = self.tx.send(Inbound::Action(action));
    }
    pub fn bind_waker(&self, waker: rune::Waker) {
        if let Ok(mut w) = self.waker.lock() {
            *w = Some(waker.clone());
        }
        waker();
    }
    pub fn latest(&self) -> Option<ViewModel> {
        self.rx.try_iter().last()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.tx.send(Inbound::CloseClient);
    }
}

impl Engine {
    fn snapshot(&self) -> ViewModel {
        let m = &self.model;
        ViewModel {
            projects: m.projects.clone(),
            repo: m.repo.clone(),
            threads: m.threads.clone(),
            thread: m.thread.clone(),
            locale: m.locale.clone(),
            conversation: m.conversation.clone(),
            files: m.files.clone(),
            folder: m.folder.clone(),
            file_matches: m.file_matches.clone(),
            changes: m.changes.clone(),
            patch: m.patch.clone(),
            search_results: m.search_results.clone(),
            search_busy: m.search_busy,
            search_incomplete: m.search_incomplete,
            child_records: m.child_records.clone(),
            settings: m.settings.clone(),
            fork_candidates: m.fork_candidates.clone(),
            error: m.error.clone(),
        }
    }
    fn repo(&self) -> Result<&str, String> {
        self.model
            .repo
            .as_deref()
            .ok_or_else(|| "workspace_unavailable".into())
    }
    fn existing(&self) -> Result<&str, String> {
        self.model
            .thread
            .as_deref()
            .ok_or_else(|| "thread_not_found".into())
    }
    fn reset(&mut self) -> Result<(), String> {
        if let Some(peer) = self.peer.take() {
            let in_flight = peer.starting
                || self.model.conversation.turn.is_some()
                || peer
                    .pending
                    .values()
                    .any(|tag| matches!(tag.as_str(), "input" | "edit_anchor" | "edit"))
                || peer.queued.iter().any(|(tag, _)| tag == "input");
            if in_flight {
                let repo = self.repo()?.to_owned();
                self.parked.insert(
                    peer.generation,
                    Parked {
                        peer,
                        repo,
                        thread: self.model.thread.clone(),
                        session: std::mem::take(&mut self.model.conversation),
                    },
                );
            }
        }
        self.model.conversation = Session::default();
        self.model.thread = None;
        self.next_permission = None;
        Ok(())
    }
    fn background_frame(&mut self, generation: u64, f: Value) -> Result<(), String> {
        let parked = self.parked.remove(&generation).expect("checked generation");
        // Use the same reducer and reply handlers regardless of which conversation is visible.
        let active_peer = self.peer.replace(parked.peer);
        let active_model = std::mem::replace(
            &mut self.model,
            ViewModel {
                repo: Some(parked.repo),
                thread: parked.thread,
                conversation: parked.session,
                ..ViewModel::default()
            },
        );
        let refresh_catalog = f["event"]["type"] == "input_recorded";
        let result = self.frame(f);
        let processed = std::mem::replace(&mut self.model, active_model);
        if let Some(peer) = std::mem::replace(&mut self.peer, active_peer) {
            let keep = peer.starting
                || processed.conversation.turn.is_some()
                || peer
                    .pending
                    .values()
                    .any(|tag| matches!(tag.as_str(), "hello" | "input" | "edit_anchor" | "edit"))
                || peer.queued.iter().any(|(tag, _)| tag == "input")
                || processed.thread.is_some()
                    && processed.conversation.rows.is_empty()
                    && result.is_ok();
            let refresh_active = (!keep || refresh_catalog)
                && self.model.repo == processed.repo
                && self.model.repo.is_some();
            if keep {
                self.parked.insert(
                    generation,
                    Parked {
                        peer,
                        repo: processed.repo.unwrap_or_default(),
                        thread: processed.thread,
                        session: processed.conversation,
                    },
                );
            }
            if refresh_active {
                self.read_threads()?;
            }
        }
        // Errors in a background conversation must not show in the active composer.
        Ok(())
    }
    fn read_threads(&mut self) -> Result<(), String> {
        let repo = self.repo()?.to_owned();
        let mut offset = Some(0);
        let mut rows = Vec::new();
        while let Some(at) = offset {
            let out = data(
                &self.bin,
                json!({"op":"list","repo":repo,"offset":at,"limit":60}),
            )?;
            rows.extend(array(&out["threads"]));
            offset = out["nextOffset"].as_u64().filter(|n| *n > at);
        }
        self.model.threads = rows;
        Ok(())
    }
    fn open(&mut self, id: String) -> Result<(), String> {
        let repo = self.repo()?.to_owned();
        self.reset()?;
        let existing = self
            .parked
            .iter()
            .find_map(|(n, p)| (p.repo == repo && p.thread.as_deref() == Some(&id)).then_some(*n));
        if let Some(p) = existing.and_then(|n| self.parked.remove(&n)) {
            self.peer = Some(p.peer);
            self.model.conversation = p.session;
            self.model.thread = Some(id);
            return Ok(());
        }
        self.read_history(&repo, &id, None)?;
        self.model.conversation.thread = id.clone();
        self.model.conversation.mode = data(
            &self.bin,
            json!({"op":"threadPermission","repo":repo,"id":id}),
        )
        .unwrap_or_default();
        self.model.thread = Some(id);
        Ok(())
    }
    fn read_history(&mut self, repo: &str, id: &str, cutoff: Option<u64>) -> Result<(), String> {
        let mut before = None;
        let mut pages = Vec::new();
        loop {
            let out = data(
                &self.bin,
                json!({"op":"read","repo":repo,"id":id,"before":before,"beforeEditSequence":cutoff,"limit":60}),
            )?;
            if pages.is_empty() {
                self.model.conversation.model = out["workingModel"].clone();
            }
            pages.push(array(&out["entries"]));
            match out["before"].as_u64() {
                Some(at) if before.is_none_or(|b| at < b) => before = Some(at),
                _ => break,
            }
        }
        self.model.conversation.rows = Arc::new(
            pages
                .into_iter()
                .rev()
                .flatten()
                .filter(|row| {
                    row["kind"] != "status"
                        || !matches!(
                            row["text"].as_str(),
                            Some("Session opened" | "Turn started" | "Turn completed")
                        )
                })
                .collect(),
        );
        self.model.conversation.history_revision += 1;
        Ok(())
    }
    fn attach(&mut self) -> Result<(), String> {
        if self.peer.is_some() {
            return Ok(());
        }
        let repo = self.repo()?.to_owned();
        let mut cmd = command_for(&self.bin);
        cmd.args(["app-server", "--stdio"])
            .current_dir(&repo)
            .env("CLEW_DESKTOP_STARTUP_STATUS", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(id) = &self.model.thread {
            cmd.args(["--resume", id]);
        } else {
            cmd.args(["--repo", &repo]);
            if let Some(mode) = self.next_permission {
                cmd.args(["--permission-mode", mode]);
            }
        }
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let input = child.stdin.take().ok_or("missing sidecar stdin")?;
        let output = child.stdout.take().ok_or("missing sidecar stdout")?;
        self.peer_number += 1;
        let generation = self.peer_number;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let mut reader = BufReader::new(output);
            loop {
                let mut bytes = Vec::new();
                let Ok(n) = (&mut reader)
                    .take((FRAME_LIMIT + 1) as u64)
                    .read_until(b'\n', &mut bytes)
                else {
                    break;
                };
                if n == 0 || n > FRAME_LIMIT || bytes.last() != Some(&b'\n') {
                    break;
                }
                let Ok(frame) = serde_json::from_slice(&bytes) else {
                    break;
                };
                if tx.send(Inbound::Frame(generation, frame)).is_err() {
                    return;
                }
            }
            let _ = tx.send(Inbound::Closed(generation));
        });
        let mut peer = Peer {
            generation,
            child,
            input,
            next: 0,
            pending: BTreeMap::new(),
            ready: false,
            starting: false,
            queued: Vec::new(),
            edit_waiting: None,
        };
        peer.send("hello", json!({"method":"hello_identity","version":1}))?;
        self.peer = Some(peer);
        Ok(())
    }
    fn send(&mut self, name: &str, command: Value) -> Result<(), String> {
        self.attach()?;
        let p = self.peer.as_mut().ok_or("sidecar_unavailable")?;
        if p.ready {
            p.send(name, command)
        } else {
            p.queued.push((name.into(), command));
            Ok(())
        }
    }
    fn id(&mut self, tag: &str) -> String {
        self.counter += 1;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        format!("rune-{tag}-{}-{now}-{}", std::process::id(), self.counter)
    }
    fn action(&mut self, action: Action) -> Result<(), String> {
        self.model.error.clear();
        match action {
            Action::Boot => {
                self.model.locale = string(
                    &data(&self.bin, json!({"op":"language"})).unwrap_or_default()["locale"],
                );
                self.model.projects =
                    array(&data(&self.bin, json!({"op":"projects"}))?["projects"])
                        .iter()
                        .map(|v| string(&v["repo"]))
                        .filter(|p| !p.is_empty())
                        .collect();
                if let Some(root) = presentation_root() {
                    for store in [
                        "Clew Rune/projects-v1.json",
                        "Clew Desktop/desktop-state-v1.json",
                    ] {
                        for registered in registered_projects(&root.join(store)).into_iter().rev() {
                            self.model.projects.retain(|p| *p != registered);
                            self.model.projects.insert(0, registered);
                        }
                    }
                }
                if let Some(repo) = self.model.projects.first().cloned() {
                    self.action(Action::Project(repo))?;
                }
            }
            Action::RefreshProjects => {
                for candidate in array(&data(&self.bin, json!({"op":"projects"}))?["projects"]) {
                    let path = string(&candidate["repo"]);
                    if !path.is_empty() && !self.model.projects.contains(&path) {
                        self.model.projects.push(path);
                    }
                }
                if self.model.repo.is_some() {
                    self.read_threads()?;
                }
            }
            Action::AddProject(repo) => {
                let root = Path::new(&repo)
                    .canonicalize()
                    .map_err(|_| "invalid_project")?;
                if !root.is_dir() {
                    return Err("invalid_project".into());
                }
                let path = root.to_string_lossy().into_owned();
                if let Some(root) = presentation_root() {
                    store_project(&root.join("Clew Rune/projects-v1.json"), &path)
                        .map_err(|error| error.to_string())?;
                }
                if !self.model.projects.contains(&path) {
                    self.model.projects.push(path.clone());
                }
                self.action(Action::Project(path))?;
            }
            Action::Project(repo) => {
                self.reset()?;
                self.model.repo = Some(repo.clone());
                self.model.file_matches = Default::default();
                self.model.threads.clear();
                self.model.files.clear();
                self.model.folder.clear();
                self.model.changes.clear();
                self.model.patch = None;
                self.read_threads()?;
                self.model.settings =
                    data(&self.bin, json!({"op":"modelSettings","repo":repo})).unwrap_or_default();
                self.model.conversation.mode =
                    data(&self.bin, json!({"op":"settings","repo":repo})).unwrap_or_default();
                self.action(Action::Files(String::new()))?;
            }
            Action::Open(id) => self.open(id)?,
            Action::New => self.reset()?,
            Action::Send(text) if !text.trim().is_empty() => {
                let input = self.id("input");
                let command = match self.model.conversation.turn {
                    Some(turn) => {
                        json!({"method":"steer","turn":turn,"input_id":input,"text":text})
                    }
                    None => {
                        json!({"method":"start","input_id":input,"text":text,"desktop_user":true})
                    }
                };
                let starting = self.model.conversation.turn.is_none();
                self.send(if starting { "input" } else { "steer" }, command)?;
                if starting && let Some(p) = self.peer.as_mut() {
                    p.starting = true;
                }
            }
            Action::Send(_) => {}
            Action::Interrupt => {
                if let Some(turn) = self.model.conversation.turn {
                    self.send("interrupt", json!({"method":"interrupt","turn":turn}))?;
                }
            }
            Action::Approve(id, decision) => {
                if self.model.conversation.approval.contains_key(&id) {
                    self.send(
                        &format!("approval:{id}"),
                        json!({"method":"approval","request_id":id,"decision":decision}),
                    )?;
                }
            }
            Action::Files(path) => {
                self.model.files = clew_workspace::list_files(Path::new(self.repo()?), &path)
                    .map_err(|e| e.to_string())?
                    .items;
                self.model.folder = path;
            }
            Action::FindFiles(query) => {
                let repo = self.repo()?.to_string();
                self.model.file_matches = (query.clone(), Vec::new());
                let tx = self.tx.clone();
                if !query.trim().is_empty() {
                    thread::spawn(move || {
                        let rows = clew_workspace::find_files(Path::new(&repo), &query)
                            .map(|result| result.items)
                            .unwrap_or_default();
                        let _ = tx.send(Inbound::FileMatches(repo, query, rows));
                    });
                }
            }
            Action::Changes => {
                self.model.changes = clew_workspace::review_files(Path::new(self.repo()?))
                    .map_err(|e| e.to_string())?
                    .files
            }
            Action::Patch(path) => {
                self.model.patch = Some(
                    clew_workspace::review_patch(Path::new(self.repo()?), &path)
                        .map_err(|e| e.to_string())?,
                )
            }
            Action::Search(query) => {
                self.search_number += 1;
                let req = self.search_number;
                let repos = self.model.projects.clone();
                let tx = self.tx.clone();
                let bin = self.bin.clone();
                self.model.search_results.clear();
                self.model.search_busy = true;
                self.model.search_incomplete = false;
                thread::spawn(move || {
                    let mut rows = Vec::new();
                    let mut incomplete = false;
                    for repo in repos {
                        let mut offset = Some(0);
                        while let Some(at) = offset {
                            match data(
                                &bin,
                                json!({"op":"search","repo":repo,"query":query,"offset":at,"limit":60}),
                            ) {
                                Ok(page) => {
                                    incomplete |= page["complete"] != true;
                                    for mut thread in array(&page["threads"]) {
                                        thread["project"] = json!(repo);
                                        rows.push(thread);
                                    }
                                    offset = page["nextOffset"].as_u64().filter(|n| *n > at);
                                }
                                Err(_) => {
                                    incomplete = true;
                                    break;
                                }
                            }
                        }
                    }
                    let _ = tx.send(Inbound::SearchResult(req, rows, incomplete));
                });
            }
            Action::OpenSearch(repo, id) => {
                if self.model.repo.as_ref() != Some(&repo) {
                    self.action(Action::Project(repo))?;
                }
                self.open(id)?;
            }
            Action::Children => {
                self.model.child_records = array(
                    &data(
                        &self.bin,
                        json!({"op":"childAgents","repo":self.repo()?,"id":self.existing()?}),
                    )?["items"],
                )
            }
            Action::Child(child) => {
                self.model.child_records = array(
                    &data(
                        &self.bin,
                        json!({"op":"childHistory","repo":self.repo()?,"id":self.existing()?,"child":child,"limit":60}),
                    )?["entries"],
                )
            }
            Action::ForkPoints => {
                self.model.fork_candidates = array(
                    &data(
                        &self.bin,
                        json!({"op":"forkPoints","repo":self.repo()?,"id":self.existing()?}),
                    )?["points"],
                )
            }
            Action::MakeFork(cutoff) => {
                let target = format!("fork-{}", self.id("conversation"));
                self.action(Action::Fork(target, cutoff))?;
            }
            Action::Fork(target, cutoff) => {
                if self.peer.is_some() {
                    self.send(
                        "fork",
                        json!({"method":"fork_conversation","target_id":target,"cutoff":cutoff}),
                    )?;
                } else {
                    let r = data(
                        &self.bin,
                        json!({"op":"fork","repo":self.repo()?,"id":self.existing()?,"targetId":target,"cutoff":cutoff}),
                    )?;
                    self.read_threads()?;
                    if let Some(id) = r["threadId"].as_str() {
                        self.open(id.into())?;
                    }
                }
            }
            Action::SelectModel(profile) => {
                let revision = string(&self.model.settings["version"]);
                self.send(
                    "model",
                    json!({"method":"select_model","profile":profile,"revision":revision}),
                )?;
            }
            Action::SetPermission(mode) => {
                if self.model.thread.is_none() && self.peer.is_none() {
                    self.next_permission = Some(mode);
                    self.model.conversation.mode = json!({"mode":mode});
                } else {
                    self.send(
                        &format!("mode:{mode}"),
                        json!({"method":"permission_state"}),
                    )?;
                }
            }
            Action::Edit(anchor, text) => {
                // Retain canonical attachments even though this native slice has no image picker.
                let operation = self.id("edit");
                let input = self.id("input");
                self.send(
                    "edit_anchor",
                    json!({"method":"edit_input","anchor":anchor}),
                )?;
                self.peer
                    .as_mut()
                    .ok_or("sidecar_unavailable")?
                    .edit_waiting = Some((anchor, text, operation, input));
            }
        }
        Ok(())
    }
    fn frame(&mut self, f: Value) -> Result<(), String> {
        if f["kind"] != "response" {
            let e = &f["event"];
            if matches!(e["type"].as_str(), Some("turn_started" | "turn_result"))
                && let Some(p) = self.peer.as_mut()
            {
                p.starting = false;
            }
            if self.model.thread.is_none()
                && let Some(id) = e["thread"].as_str().filter(|id| !id.is_empty())
            {
                self.model.thread = Some(id.to_owned());
                self.model.conversation.thread = id.to_owned();
            }
            if e["type"] == "turn_result" && e["outcome"] == "failed" {
                self.model.error = e["failure_kind"].as_str().unwrap_or("turn_failed").into();
            }
            let cutoff = if e["type"] == "edit_committed" {
                e["sequence"].as_u64().filter(|n| *n > 0)
            } else {
                None
            };
            if e["type"] == "edit_failed" {
                self.model.error = e["code"].as_str().unwrap_or("edit_failed").into();
            }
            let terminal = matches!(
                e["type"].as_str(),
                Some("turn_result" | "turn_cancelled" | "turn_completed" | "turn_failed")
            );
            self.model.conversation.apply(f);
            if let Some(cutoff) = cutoff {
                let (repo, id) = (self.repo()?.to_owned(), self.existing()?.to_owned());
                self.read_history(&repo, &id, Some(cutoff))?;
            }
            if terminal && self.model.conversation.turn.is_none() && self.model.repo.is_some() {
                self.read_threads()?;
                if let Some(id) = self.model.thread.clone() {
                    let repo = self.repo()?.to_owned();
                    // Message actions and the completed duration come from Clew's
                    // durable pagination projection, not a renderer guess.
                    self.read_history(&repo, &id, None)?;
                }
            }

            return Ok(());
        }
        let p = self.peer.as_mut().ok_or("sidecar_disconnected")?;
        let id = f["id"].as_u64().ok_or("invalid_sidecar_frame")?;
        let tag = p.pending.remove(&id).ok_or("invalid_sidecar_frame")?;
        if let Some(err) = f["result"]["Err"].as_str() {
            if tag == "input" {
                p.starting = false;
            }
            return Err(err.into());
        }
        let r = &f["result"]["Ok"];
        if tag == "hello" {
            if r["version"] != 1 {
                return Err("protocol_version_mismatch".into());
            }
            let id = string(&r["thread"]);
            // A new workbench has no durable thread until the first admitted turn.
            // Attachment readiness is a transport property, not a thread identifier.
            if !id.is_empty() {
                self.model.thread = Some(id.clone());
                self.model.conversation.thread = id;
            }
            self.model.conversation.model = r["workingModel"].clone();
            self.model.conversation.attached = true;
            p.ready = true;
            // On an empty thread permissions become available only after preparation.

            for (tag, command) in std::mem::take(&mut p.queued) {
                p.send(&tag, command)?;
            }
        } else if tag == "steer" && r["accepted"] == true {
            self.model.conversation.steers_accepted += 1;
        } else if tag == "permission" {
            self.model.conversation.mode = r.clone();
        } else if let Some(mode) = tag.strip_prefix("mode:") {
            let version = r["version"].as_u64().ok_or("permission_unavailable")?;
            p.send(
                "permission",
                json!({"method":"set_permission_mode","mode":mode,"version":version}),
            )?;
        } else if tag == "fork" {
            if let Some(id) = r["threadId"].as_str() {
                let thread = id.to_owned();
                self.read_threads()?;
                self.open(thread)?;
            }
        } else if tag == "edit_anchor" {
            let Some((anchor, text, operation, input)) = p.edit_waiting.take() else {
                return Err("edit_not_pending".into());
            };
            if r["anchor"] != anchor {
                return Err("edit_anchor_changed".into());
            }
            // Preserve every original attachment. The real host validates
            // whether they are still available; never silently resend text only.
            let retained: Vec<usize> =
                (0..r["attachments"].as_array().map_or(0, Vec::len)).collect();
            p.send("edit",json!({"method":"edit_start","anchor":anchor,"operation_id":operation,"input_id":input,"text":text,"retained_indexes":retained,"desktop_user":true}))?;
        } else if tag == "model" {
            self.model.conversation.model = r["workingModel"].clone();
        } else if let Some(id) = tag
            .strip_prefix("approval:")
            .and_then(|id| id.parse::<u64>().ok())
        {
            self.model.conversation.approval.remove(&id);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_registration_survives_without_history_and_is_idempotent() {
        let home =
            std::env::temp_dir().join(format!("clew-rune-project-store-{}", std::process::id()));
        let work = home.join("project");
        std::fs::create_dir_all(&work).unwrap();
        let project = work.canonicalize().unwrap().to_string_lossy().into_owned();
        let ledger = home.join("rune/projects-v1.json");
        store_project(&ledger, &project).unwrap();
        store_project(&ledger, &project).unwrap();
        assert_eq!(registered_projects(&ledger), vec![project]);
        std::fs::remove_dir_all(home).unwrap();
    }
    #[track_caller]
    fn until(client: &Client, accept: impl Fn(&ViewModel) -> bool) -> ViewModel {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(35);
        let mut last = String::new();
        loop {
            if let Some(vm) = client.latest() {
                last = vm.error.clone();
                if accept(&vm) {
                    return vm;
                }
            }
            assert!(
                std::time::Instant::now() < until,
                "bridge timed out: {last}"
            );
            thread::sleep(std::time::Duration::from_millis(15));
        }
    }
    #[test]
    #[ignore = "requires CLEW_RUNE_BACKEND and an isolated Clew desktop-data/loopback provider fixture"]
    fn exact_clew_ndjson_persists_bilingual_input_and_review() {
        let client = Client::new();
        let boot = until(&client, |v| {
            v.repo.is_some() && !v.threads.is_empty() && !v.files.is_empty()
        });
        let seeded = boot
            .threads
            .iter()
            .find(|row| {
                row["title"].as_str().is_some_and(|x| {
                    x.starts_with("Review this workspace") || x == "Workspace file review"
                })
            })
            .unwrap_or(&boot.threads[0])["id"]
            .as_str()
            .unwrap()
            .to_owned();
        client.submit(Action::Open(seeded));
        let previous = until(&client, |v| {
            v.thread.is_some() && !v.conversation.rows.is_empty()
        });
        assert!(
            previous
                .conversation
                .rows
                .iter()
                .any(|v| v["kind"] == "assistant")
        );
        client.submit(Action::New);
        until(&client, |v| v.thread.is_none());
        let message = "Review this workspace.\n请检查这个项目。";
        client.submit(Action::Send(message.into()));
        let ended = until(&client, |v| {
            v.thread.is_some()
                && v.conversation.turn.is_none()
                && v.conversation.rows.iter().any(|r| r["kind"] == "assistant")
        });
        assert!(
            ended
                .conversation
                .rows
                .iter()
                .any(|r| r["kind"] == "user" && r["text"] == message)
        );
        assert!(
            ended
                .conversation
                .rows
                .iter()
                .any(|r| r["kind"] == "user" && r.get("editInput").is_some())
        );
        assert_ne!(ended.thread, previous.thread);
        client.submit(Action::Search("Review this workspace".into()));
        until(&client, |v| !v.search_results.is_empty());
        client.submit(Action::ForkPoints);
        let points = until(&client, |v| !v.fork_candidates.is_empty());
        let cutoff = points.fork_candidates[0]["sequence"].as_u64().unwrap();
        client.submit(Action::MakeFork(Some(cutoff)));
        let forked = until(&client, |v| {
            v.thread.is_some() && v.thread != ended.thread && !v.conversation.rows.is_empty()
        });
        let anchor = forked
            .conversation
            .rows
            .iter()
            .rev()
            .find_map(|v| v.get("editInput").cloned())
            .expect("edit metadata");
        let edit = "Review this revised workspace.\n请重新检查这个项目。";
        client.submit(Action::Edit(anchor, edit.into()));
        let edited = until(&client, |v| {
            v.conversation.edit_sequence > 0
                && v.conversation.turn.is_none()
                && v.conversation
                    .rows
                    .iter()
                    .any(|r| r["kind"] == "user" && r["text"] == edit)
        });
        assert!(
            !edited
                .conversation
                .rows
                .iter()
                .any(|r| r["kind"] == "user" && r["text"] == message)
        );
        assert!(edited.conversation.context["tokens"].is_number());
        let profile = edited.settings["profiles"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        client.submit(Action::SelectModel(profile));
        let model = until(&client, |v| v.conversation.model["model"].is_string());
        assert!(model.error.is_empty());
        client.submit(Action::SetPermission("full_access"));
        until(&client, |v| v.conversation.mode["mode"] == "full_access");
        client.submit(Action::SetPermission("ask"));
        until(&client, |v| v.conversation.mode["mode"] == "ask");
        client.submit(Action::Changes);
        until(&client, |v| !v.changes.is_empty());
        client.submit(Action::Patch("src/main.rs".into()));
        assert!(
            until(&client, |v| v.patch.is_some())
                .patch
                .unwrap()
                .patch
                .contains("diff --git")
        );
    }
    #[test]
    #[ignore = "requires a fresh isolated Clew workspace and loopback provider fixture"]
    fn exact_clew_approval_once_deny_abort() {
        let client = Client::new();
        let initial = until(&client, |v| v.repo.is_some() && !v.files.is_empty());
        let path = PathBuf::from(initial.repo.unwrap());
        for (decision, target, message) in [
            ("once", "review.txt", "QA: patch the review fixture."),
            ("deny", "denied.txt", "QA: prepare the denied change."),
            ("abort", "denied.txt", "QA: prepare the denied change."),
        ] {
            let expected = std::fs::read(path.join(target)).unwrap();
            assert_eq!(expected, b"Before independent review.\n");
            client.submit(Action::New);
            until(&client, |v| v.thread.is_none());
            client.submit(Action::Send(message.into()));
            let waiting = until(&client, |v| !v.conversation.approval.is_empty());
            let (&id, request) = waiting.conversation.approval.first_key_value().unwrap();
            assert_eq!(request["tool"], "apply_patch");
            assert_eq!(std::fs::read(path.join(target)).unwrap(), expected);
            client.submit(Action::Approve(id, decision));
            until(&client, |v| {
                v.thread.is_some()
                    && v.conversation.turn.is_none()
                    && v.conversation.approval.is_empty()
            });
            if decision == "once" {
                assert_eq!(
                    std::fs::read(path.join(target)).unwrap(),
                    b"After independent review.\n"
                );
            } else {
                assert_eq!(std::fs::read(path.join(target)).unwrap(), expected);
            }
        }
    }
    #[test]
    #[ignore = "requires an isolated Clew workspace and loopback provider fixture"]
    fn exact_clew_live_stream_parks_and_reattaches_without_cancelling() {
        let client = Client::new();
        until(&client, |v| v.repo.is_some() && !v.files.is_empty());
        client.submit(Action::Send(
            "QA: stream until the independent observer releases the gate.".into(),
        ));
        let streaming = until(&client, |v| {
            v.thread.is_some()
                && v.conversation.turn.is_some()
                && v.conversation.preview.contains("QA stream is active")
        });
        let id = streaming.thread.expect("durable thread");
        let turn = streaming.conversation.turn;
        client.submit(Action::New);
        until(&client, |v| {
            v.thread.is_none() && v.conversation.turn.is_none()
        });
        client.submit(Action::Open(id.clone()));
        let restored = until(&client, |v| {
            v.thread.as_ref() == Some(&id) && !v.conversation.preview.is_empty()
        });
        assert_eq!(restored.conversation.turn, turn);
        client.submit(Action::Send("Please focus on the original file.".into()));
        until(&client, |v| {
            v.conversation.steers_accepted > restored.conversation.steers_accepted
        });
        client.submit(Action::Interrupt);
        let stopped = until(&client, |v| {
            v.thread.as_ref() == Some(&id) && v.conversation.turn.is_none()
        });
        assert!(stopped.error.is_empty(), "{}", stopped.error);
    }
    #[test]
    #[ignore = "requires the exact Clew app-server and isolated child-model loopback fixture"]
    fn exact_clew_child_catalog_and_history_are_readable() {
        let client = Client::new();
        until(&client, |v| v.repo.is_some() && !v.files.is_empty());
        client.submit(Action::Send(
            "QA: ask a child to review one fixture.".into(),
        ));
        let finished = until(&client, |v| {
            v.thread.is_some()
                && v.conversation.turn.is_none()
                && v.conversation.rows.iter().any(|r| r["kind"] == "assistant")
        });
        assert!(finished.error.is_empty(), "{}", finished.error);
        client.submit(Action::Children);
        let children = until(&client, |v| !v.child_records.is_empty());
        let child = children.child_records[0]["id"].as_str().unwrap().to_owned();
        client.submit(Action::Child(child));
        until(&client, |v| {
            v.child_records
                .iter()
                .any(|r| r["kind"] == "assistant" && r["text"] == "The child examined the fixture.")
        });
    }
    #[test]
    fn durable_messages_replace_preview_and_old_turn_cannot_append() {
        let mut s = Session::default();
        s.apply(json!({"kind":"event","seq":1,"event":{"type":"turn_started","turn":4}}));
        s.apply(json!({"kind":"event","seq":0,"event":{"type":"preview","turn":4,"text":"你好"}}));
        assert_eq!(s.preview, "你好");
        s.apply(json!({"kind":"event","seq":3,"event":{"type":"assistant_committed","turn":3,"content":"stale"}}));
        assert!(s.rows.is_empty());
        s.apply(json!({"kind":"event","seq":4,"event":{"type":"assistant_committed","turn":4,"content":"Hello"}}));
        assert_eq!(s.rows[0]["text"], "Hello");
        assert!(s.preview.is_empty());
    }
    #[test]
    fn only_the_bound_approval_is_displayed_and_terminal_clears_it() {
        let mut s = Session {
            thread: "a".into(),
            ..Default::default()
        };
        s.apply(json!({"kind":"approval","request":{"thread_id":"b","request_id":1}}));
        assert!(s.approval.is_empty());
        s.apply(json!({"kind":"approval","request":{"thread_id":"a","request_id":2}}));
        assert!(s.approval.contains_key(&2));
        s.apply(json!({"kind":"event","seq":1,"event":{"type":"turn_result"}}));
        assert!(s.approval.is_empty());
    }
}
