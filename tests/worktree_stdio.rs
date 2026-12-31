//! Real desktop-data wire/process and Git operations. No model or credentials.
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
fn git(repo: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}
fn query(home: &Path, repo: &Path, action: &str, id: Option<&str>) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_clew"))
        .arg("desktop-data")
        .env("HOME", home)
        .env("USERPROFILE", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            json!({"op":"worktree","repo":repo,"action":action,"id":id})
                .to_string()
                .as_bytes(),
        )
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
#[test]
fn desktop_worktree_wire_dirty_create_preview_conflict_merge_and_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    let repo = root.path().join("仓库");
    fs::create_dir_all(home.join(".clew")).unwrap();
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    git(&repo, &["config", "user.name", "fixture"]);
    git(&repo, &["config", "user.email", "fixture@localhost"]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    fs::write(repo.join("a.txt"), "initial\n").unwrap();
    fs::write(repo.join("user.txt"), "initial\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "fixture"]);
    fs::write(repo.join("user.txt"), "staged\n").unwrap();
    git(&repo, &["add", "user.txt"]);
    fs::write(repo.join("user.txt"), "unstaged\n").unwrap();
    let index = fs::read(repo.join(".git/index")).unwrap();
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let a = query(&home, &repo, "create", None);
    let b = query(&home, &repo, "create", None);
    for result in [&a, &b] {
        assert!(result.get("error").is_none(), "{result}");
    }
    let aid = a["worktree"]["id"].as_str().unwrap();
    let bid = b["worktree"]["id"].as_str().unwrap();
    let apath = Path::new(a["worktree"]["path"].as_str().unwrap());
    let bpath = Path::new(b["worktree"]["path"].as_str().unwrap());
    assert_eq!(fs::read(apath.join("user.txt")).unwrap(), b"unstaged\n");
    assert_eq!(query(&home, apath, "current", None)["current"]["id"], aid);
    assert_eq!(
        query(&home, &repo, "list", None)["worktrees"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    fs::write(apath.join("a.txt"), "agent A\n").unwrap();
    fs::write(bpath.join("a.txt"), "agent B\n").unwrap();
    let diff = query(&home, &repo, "diff", Some(aid));
    assert_eq!(diff["files"], json!(["a.txt"]));
    assert!(diff["diff"].as_str().unwrap().contains("+agent A"));
    assert_eq!(query(&home, &repo, "merge", Some(aid))["merged"], true);
    assert!(!apath.exists());
    assert_eq!(
        query(&home, apath, "current", None)["current"]["state"],
        "merged"
    );
    assert!(!apath.exists(), "history reads must not recreate checkout");
    assert_eq!(query(&home, apath, "ensure", None)["current"]["id"], aid);
    assert!(
        apath.is_dir(),
        "Desktop explicit reopen must have cwd before spawning core"
    );
    assert_eq!(query(&home, &repo, "cleanup", Some(aid))["cleaned"], true);
    let conflict = query(&home, &repo, "merge", Some(bid));
    assert_eq!(conflict["merged"], false);
    assert_eq!(conflict["conflicts"], json!(["a.txt"]));
    assert_eq!(fs::read(repo.join("a.txt")).unwrap(), b"agent A\n");
    assert_eq!(fs::read(bpath.join("a.txt")).unwrap(), b"agent B\n");
    assert!(
        query(&home, &repo, "cleanup", Some(bid))["error"]
            .as_str()
            .unwrap()
            .contains("changes")
    );
    let readonly = query(&home, &repo, "create", None);
    assert_eq!(
        query(&home, &repo, "cleanup", readonly["worktree"]["id"].as_str())["cleaned"],
        true
    );
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), head);
    assert_eq!(fs::read(repo.join("user.txt")).unwrap(), b"unstaged\n");
    let plain = root.path().join("plain");
    fs::create_dir(&plain).unwrap();
    assert!(
        query(&home, &plain, "create", None)["error"]
            .as_str()
            .unwrap()
            .contains("Git repository")
    );
}
