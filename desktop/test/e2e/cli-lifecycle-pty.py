"""Drive a normal macOS CLI in a disposable fixture, not another app server."""

import errno
import fcntl
import json
import os
from pathlib import Path
import pty
import re
import select
import signal
import struct
import sys
import termios
import time


def main():
    binary, repo, text, *resume = sys.argv[1:]
    assert len(resume) <= 1
    home, workspace = Path(os.environ["HOME"]).resolve(), Path(repo).resolve()
    assert home.name == "home" and home.parent.name.startswith("cba-qa-")
    assert home.parent == workspace.parent and Path(binary).name == "codebase-agent"
    pick = os.environ.get("QA_TUI_SELECT_PROFILE")
    if pick:
        assert re.fullmatch(r"[A-Za-z0-9_-]+", pick) and not resume and not text
    hold_path = os.environ.get("QA_TUI_RELEASE_FILE")
    hold = Path(hold_path).resolve() if hold_path else None
    submit_path = os.environ.get("QA_TUI_SUBMIT_FILE")
    submit = Path(submit_path).resolve() if submit_path else None
    if hold is not None:
        assert hold.parent == home.parent and resume and submit is None
    if submit is not None:
        assert submit.parent == home.parent and not resume and text
    thread_logs = home / ".cba" / "threads"
    original = set(thread_logs.glob("*/*.jsonl"))
    original_bytes = b""
    if resume:
        assert re.fullmatch(r"[A-Za-z0-9_-]+", resume[0])
        matches = list(thread_logs.glob("*/" + resume[0] + ".jsonl"))
        assert len(matches) == 1
        original_bytes = matches[0].read_bytes()
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(workspace)
        target = ["--resume", resume[0]] if resume else ["--repo", str(workspace)]
        os.execve(binary, [binary, *target], os.environ)

    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 42, 152, 0, 0))
    os.set_blocking(fd, False)
    buf, status = b"", None

    def drain():
        nonlocal buf
        if not select.select([fd], [], [], 0.04)[0]:
            return
        try:
            piece = os.read(fd, 65536)
        except OSError as error:
            if error.errno in (errno.EIO, errno.EAGAIN):
                return
            raise
        if b"\x1b[6n" in piece:
            os.write(fd, b"\x1b[1;1R")
        buf = (buf + piece)[-100000:]

    def wait(predicate, seconds):
        nonlocal status
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            drain()
            exited, code = os.waitpid(pid, os.WNOHANG)
            if exited:
                status = code
                return predicate()
            if predicate():
                return True
        return False

    try:
        assert wait(lambda: b"\x1b[?1049h" in buf, 6), "ordinary TUI did not paint"
        end = time.monotonic() + 0.8
        while time.monotonic() < end:
            drain()
        durable_id = resume[0] if resume else None
        if submit is not None:
            # Prove this process has opened the real TUI/partition but has not
            # submitted a turn. Advance only when the GUI observed an idle period.
            assert set(thread_logs.glob("*/*.jsonl")) == original
            assert status is None
            print(json.dumps({"realTui": True, "ready": True, "pid": pid}), flush=True)
            assert wait(submit.exists, 35), "GUI did not release the empty-partition probe"
        if pick:
            def key(value):
                os.write(fd, value)
                end = time.monotonic() + 0.45
                while time.monotonic() < end:
                    drain()

            key(b"/models")
            key(b"\r")
            key(pick.encode())
            key(b"\r")
            key(b"\r")  # select the profile's current effort in its second page

            def remembered():
                files = list((home / ".cba").glob("*.model-state.json"))
                if len(files) != 1:
                    return False
                state = json.loads(files[0].read_text())
                return (state.get("last_selection") or {}).get("profile") == pick

            assert wait(remembered, 8), "ordinary TUI selection did not update shared memory: " + repr(buf[-1000:])
        if text:
            # The input and Enter are deliberately separate terminal actions.
            os.write(fd, text.encode())
            # Slow CI hosts may deliver the burst through the TUI paste
            # classifier after the initial write; keep Enter a separate action.
            settle = float(os.environ.get("QA_TUI_INPUT_SETTLE_SECONDS", "0.4"))
            assert 0.4 <= settle <= 3
            end = time.monotonic() + settle
            while time.monotonic() < end:
                drain()
            os.write(fd, b"\r")

            def persisted():
                nonlocal durable_id
                logs = matches if resume else set(thread_logs.glob("*/*.jsonl")) - original
                for log in logs:
                    raw = log.read_bytes()
                    assert raw.startswith(original_bytes)
                    tail = raw[len(original_bytes) :]
                    if (
                        text.encode() in tail
                        and b"QA: request complete." in tail
                        and b'"event":"turn_completed"' in tail
                    ):
                        durable_id = json.loads(raw.splitlines()[0])["thread_id"]
                        return True
                return False

            assert wait(persisted, 15), "no complete durable CLI turn: " + repr(buf[-450:])
        if hold is not None:
            assert status is None
            print(json.dumps({"realTui": True, "ready": True, "threadId": durable_id, "pid": pid}), flush=True)
            assert wait(hold.exists, 35), "GUI did not finish the lock observation"
        os.write(fd, b"\x03")
        assert wait(lambda: status is not None, 6), "normal Ctrl+C did not reap the process"
        assert os.waitstatus_to_exitcode(status) == 0, status
        assert b"\x1b[?1049l" in buf, "terminal screen was not restored"
        recent = set(thread_logs.glob("*/*.jsonl")) - original
        assert len(recent) == int(bool(text) and not resume), repr(recent)
        print(
            json.dumps({
                "realTui": True,
                "exitCode": 0,
                "threadId": durable_id,
                "recordsCreated": len(recent),
            }),
            flush=True,
        )
    finally:
        if status is None:
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            os.waitpid(pid, 0)
        os.close(fd)


if __name__ == "__main__":
    main()
