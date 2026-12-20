#!/usr/bin/env python3
"""Exercise native Rune inspector actions against an isolated Clew fixture (macOS)."""
import argparse
import json
import os
from pathlib import Path
import socket
import shutil
import subprocess
import time
import uuid


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("fixture", type=Path, help="isolated {repo, env} with a live loopback provider")
    parser.add_argument("output", type=Path)
    parser.add_argument("--bench-only", metavar="NAME", help="record startup/RSS without running the scripted turn")
    parser.add_argument("--approval-smoke", action="store_true", help="test only on a fresh fixture; changes its review.txt")
    parser.add_argument("--children-smoke", action="store_true", help="exercise a real child agent against the loopback model")
    parser.add_argument("--search-comparison", action="store_true", help="capture the baseline with exactly one seeded search result")
    parser.add_argument("--long-comparison", action="store_true", help="same long Markdown fixture as Electron")
    args = parser.parse_args()
    config = json.loads(args.fixture.read_text())
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    sock_path = f"/tmp/clew-rune-{uuid.uuid4().hex}.sock"
    start_ns = time.monotonic_ns()
    app = subprocess.Popen([str(args.binary.resolve()), "--inspect-socket", sock_path],
                           cwd=config["repo"], env={**os.environ, **config["env"]})

    def call(method, **params):
        with socket.socket(socket.AF_UNIX) as sock:
            sock.settimeout(10)
            sock.connect(sock_path)
            with sock.makefile("rwb", buffering=0) as stream:
                stream.write(json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode() + b"\n")
                msg = json.loads(stream.readline())
        if "error" in msg:
            raise RuntimeError(f"{method}: {msg['error']}")
        return msg["result"]

    def tree():
        return call("tree")

    def nodes(tree_part):
        if isinstance(tree_part, (dict, list)):
            if isinstance(tree_part, dict):
                yield tree_part
            for child in tree_part.values() if isinstance(tree_part, dict) else tree_part:
                yield from nodes(child)

    def match_key(result, prefix):
        return next((item["key"] for item in nodes(result)
                     if isinstance(item.get("key"), str) and item["key"].startswith(prefix)), None)

    def find_change(result, path):
        return next((item.get("key") for item in nodes(result)
                     if str(item.get("key", "")).startswith("change:") and item.get("label") == path), None)

    def wait(check):
        until = time.monotonic() + 22
        next_native_frame = time.monotonic() + 0.6
        while time.monotonic() < until:
            try:
                result = tree()
                if (value := check(result)):
                    return value
                # Native inspector trees can be a frame behind asynchronous sidecar updates.
                if time.monotonic() >= next_native_frame:
                    call("input", events=[{"type": "move", "x": 1, "y": 400}], paced=True)
                    next_native_frame = time.monotonic() + 0.6
            except (OSError, RuntimeError):
                if app.poll() is not None:
                    raise RuntimeError(f"Rune exited: {app.returncode}") from None
            time.sleep(.02)
        raise TimeoutError(f"{check} did not resolve in native Rune window")

    def act(key):
        return call("input", events=[{"type": "tap", "key": key, "hold": 0.03}], paced=True)

    def snap(name):
        call("input", events=[{"type": "move", "x": 1, "y": 400}], paced=True)
        safe = Path(config["env"]["TMPDIR"]) / (name + "-" + uuid.uuid4().hex + ".png")
        call("snap", path=str(safe))
        shutil.move(safe, out / (name + ".png"))
        (out / (name + ".tree.json")).write_text(json.dumps(tree(), ensure_ascii=False, indent=2))

    def rss_kib():
        pairs = [tuple(map(int, line.split())) for line in subprocess.check_output(
            ["ps", "-axo", "pid=,ppid=,rss="], text=True).splitlines() if len(line.split()) == 3]
        family = {app.pid}
        while not {pid for pid, ppid, _ in pairs if ppid in family} <= family:
            family.update(pid for pid, ppid, _ in pairs if ppid in family)
        return sum(rss for pid, _, rss in pairs if pid in family)

    try:
        call("hello") if Path(sock_path).exists() else None
        wait(lambda t: t["frame"] >= 2 and match_key(t, "open-project"))
        ready_ms = (time.monotonic_ns() - start_ns) / 1e6
        time.sleep(3)
        idle_kib = rss_kib()
        (out / ((args.bench_only or ("rune-native-approval-launch" if args.approval_smoke else "rune-native-child-launch" if args.children_smoke else "rune-native-search-launch" if args.search_comparison else "rune-native-metrics")) + ".json")).write_text(json.dumps({
            "fresh_process_to_frame_2_open_project_ms": ready_ms,
            "idle_after_3_s_process_tree_rss_kib": idle_kib,
            "build": "dev", "fixture": "real Clew sidecar, loopback model; not a paid provider",
            "input": "native app inspection synthetic text; not OS Chinese IME",
        }, indent=2))
        if args.bench_only:
            return
        if args.long_comparison:
            act("toggle-workspace")
            wait(lambda t: not match_key(t, "workspace-tabs"))
            act("new-conversation")
            act("composer-input")
            call("input", events=[{"type": "type", "text": "QA: show the long review fixture."}], paced=True)
            act("send")
            wait(lambda t: "Review item 24" in json.dumps(t) and not match_key(t, "stop"))
            snap("rune-native-long")
            return
        if args.approval_smoke:
            act("toggle-workspace")
            wait(lambda t: not match_key(t, "workspace-tabs"))
            for decision, path, question in [
                ("once", "review.txt", "QA: patch the review fixture."),
                ("deny", "denied.txt", "QA: prepare the denied change."),
                ("abort", "denied.txt", "QA: prepare the denied change."),
            ]:
                fixture_file = Path(config["repo"]) / path
                assert fixture_file.read_text() == "Before independent review.\n"
                act("new-conversation")
                act("composer-input")
                call("input", events=[{"type": "type", "text": question}], paced=True)
                act("send")
                def approve_key(t):
                    return next((e["key"] for e in nodes(t) if str(e.get("key", "")).startswith("approval:")
                                 and e["key"].endswith(":" + decision)), None)
                key = wait(approve_key)
                snap("rune-native-m1-approval-" + decision)
                act(key)
                wait(lambda t: not approve_key(t) and not match_key(t, "stop"))
                assert fixture_file.read_text() == ("After independent review.\n" if decision == "once" else "Before independent review.\n")
            return

        if args.children_smoke:
            act("new-conversation")
            act("composer-input")
            call("input", events=[{"type": "type", "text": "QA: ask a child to review one fixture."}], paced=True)
            act("send")
            wait(lambda t: "The fixture review returned." in json.dumps(t) and not match_key(t, "stop"))
            act("subagent-records")
            act(wait(lambda t: match_key(t, "child:")))
            wait(lambda t: "The child examined the fixture." in json.dumps(t))
            snap("rune-native-m2-child-record")
            return
        thread_key = wait(lambda t: match_key(t, "thread:"))
        act(thread_key)
        wait(lambda t: match_key(t, "assistant-content") and "ready to review" in json.dumps(t))
        if args.search_comparison:
            act("search")
            act(wait(lambda t: match_key(t, "session-search-input")))
            call("input", events=[{"type": "type", "text": "Review this workspace."}], paced=True)
            def one_match(t):
                found = {d["key"] for d in nodes(t) if str(d.get("key", "")).startswith("search:")}
                return len(found) == 1 and "All registered projects checked." in json.dumps(t)
            wait(one_match)
            snap("rune-native-m2-search")
            return
        snap("rune-native-m1-history")
        def src_folder(t):
            return next((e["key"] for e in nodes(t) if str(e.get("key", "")).startswith("file:")
                         and e.get("label") == "src"), None)
        folder_key = wait(src_folder)
        act(folder_key)
        wait(lambda t: match_key(t, "file:src/main.rs"))
        snap("rune-native-files-expanded")
        act(folder_key)
        wait(lambda t: not match_key(t, "file:src/main.rs"))
        act(wait(lambda t: match_key(t, "edit-message")))
        wait(lambda t: match_key(t, "edit-sent-input"))
        snap("rune-native-parity-inline-edit")
        act("cancel-edit")
        wait(lambda t: not match_key(t, "edit-sent-input"))
        act("thread-find-toggle")
        act(wait(lambda t: match_key(t, "thread-find-input")))
        call("input", events=[{"type": "type", "text": "println!"}], paced=True)
        wait(lambda t: "1 / 1" in json.dumps(t))
        snap("rune-native-conversation-find")
        act("thread-find-close")
        wait(lambda t: not match_key(t, "thread-find-input"))
        act("find-files")
        call("input", events=[{"type": "type", "text": "src/main.rs"}], paced=True)
        wait(lambda t: match_key(t, "file-result:") and "main.rs" in json.dumps(t))
        snap("rune-native-m2-file-search")
        call("input", events=[{"type": "key", "name": "Backspace", "t": i * 0.04}
                             for i in range(len("src/main.rs"))], paced=True)
        wait(lambda t: match_key(t, "file:"))
        act("review-toggle")
        act(wait(lambda t: find_change(t, "src/main.rs")))
        wait(lambda t: match_key(t, "unified-diff"))
        snap("rune-native-parity-changes")
        act("review-files-toggle")
        wait(lambda t: not match_key(t, "change:") and match_key(t, "unified-diff"))
        act("review-files-toggle")
        wait(lambda t: match_key(t, "change:") and match_key(t, "unified-diff"))
        act("review-wrap")
        wait(lambda t: match_key(t, "unified-diff"))
        act("review-wrap")
        act(wait(lambda t: match_key(t, "pane:Files")))
        act("new-conversation")
        act("composer-input")
        call("input", events=[{"type": "type", "text": "Review this workspace."},
                              {"type": "key", "name": "Enter", "shift": True, "t": 0.8},
                              {"type": "type", "text": "请检查这个项目。", "t": 0.9}], paced=True)
        act("send")
        wait(lambda t: "ready to review" in json.dumps(t) and not match_key(t, "stop"))
        snap("rune-native-m1-send")
        if not match_key(tree(), "pane:Review"):
            act(wait(lambda t: match_key(t, "workspace-add-tab")))
            act(wait(lambda t: match_key(t, "workspace-open-changes")))
        review_key = wait(lambda t: match_key(t, "pane:Review"))
        for _ in range(4):
            if match_key(tree(), "change:"):
                break
            act(review_key)
            time.sleep(0.3)
        act(wait(lambda t: find_change(t, "src/main.rs")))
        wait(lambda t: match_key(t, "unified-diff"))
        assert match_key(tree(), "workspace-new-tab"), "opening Changes must preserve New tab"
        act("toggle-workspace")
        wait(lambda t: not match_key(t, "workspace-tabs"))
        for _ in range(3):
            if match_key(tree(), "workspace-tabs"):
                break
            time.sleep(0.35)
            act("toggle-workspace")
            time.sleep(0.35)
        wait(lambda t: match_key(t, "unified-diff"))
        snap("rune-native-m2-review")
        act("search")
        wait(lambda t: match_key(t, "session-search-input"))
        act("session-search-input")
        call("input", events=[{"type": "type", "text": "Review this workspace"}], paced=True)
        wait(lambda t: match_key(t, "search:"))
        snap("rune-native-m2-search")
        call("input", events=[{"type": "key", "name": "Escape"}], paced=True)
        wait(lambda t: not match_key(t, "session-search-input"))
        act(wait(lambda t: match_key(t, "edit-message")))
        wait(lambda t: match_key(t, "edit-sent-input"))
        snap("rune-native-m2-edit")
        act("edit-sent-input")
        call("input", events=[{"type": "key", "name": "a", "cmd": True},
                              {"type": "type", "text": "Review this revised workspace.", "t": 0.15}], paced=True)
        act("submit-edit")
        wait(lambda t: "Review this revised workspace." in json.dumps(t) and not match_key(t, "edit-sent-input") and not match_key(t, "stop"))
        act(wait(lambda t: match_key(t, "fork")))
        wait(lambda t: match_key(t, "thread:fork-"))

    except Exception:
        try:
            snap("rune-native-unverified")
        except Exception:
            pass
        raise
    finally:
        if app.poll() is None:
            app.terminate()
            try:
                app.wait(timeout=4)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait()
        Path(sock_path).unlink(missing_ok=True)


if __name__ == "__main__":
    main()
