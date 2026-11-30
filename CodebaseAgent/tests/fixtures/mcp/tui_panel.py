"""Mac/unix real CBA TUI visual smoke: /mcp only reads saved state."""
import errno
import fcntl
import json
import os
import pathlib
import pty
import re
import select
import signal
import socket
import struct
import sys
import tempfile
import termios
import time


def main():
    cli = pathlib.Path(sys.argv[1]).resolve(strict=True)
    parent = pathlib.Path(sys.argv[2]).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="tui-mcp-", dir=parent) as folder:
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as wire:
            wire.bind(("127.0.0.1", 0))
            wire.listen(1)
            run(cli, pathlib.Path(folder), wire)


def run(cli, root, wire):
    home, temp, repo = (root / name for name in ("home", "temp", "repo"))
    for dest in (home / ".cba", temp, repo):
        dest.mkdir(parents=True)
    origin = f"http://127.0.0.1:{wire.getsockname()[1]}"
    config = home / ".cba/config.json"
    config.write_text(json.dumps({
        "permissions": {"mode": "ask", "network": "allow", "include_temp": False},
        "models": {
            "default_profile": "example",
            "services": {
                "example": {"base_url": origin + "/v1", "auth": {"type": "none"}},
            },
            "profiles": {"example": {
                "service": "example", "model": "not-connected",
                "protocol": "chat_completions", "context_window_tokens": 65536,
                "max_output_tokens": 1024, "output_reserve_tokens": 1024,
                "compact_threshold_tokens": 40960,
            }},
        },
        "mcp": {"servers": {"panel_fixture": {
            "transport": "streamable_http", "url": origin + "/private-fixture-path",
            "enabled": True, "enabled_tools": ["lookup"],
        }}},
    }))
    config_before = config.read_bytes()
    env = {
        "HOME": str(home), "USERPROFILE": str(home), "XDG_DATA_HOME": str(home),
        "XDG_CONFIG_HOME": str(home), "TMPDIR": str(temp), "CODEBASE_AGENT_LANG": "en",
        "TERM": "xterm-256color", "PATH": "/usr/bin:/bin:/usr/sbin:/sbin",
        "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": str(home / "no-git"),
        "GIT_TERMINAL_PROMPT": "0",
    }
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(repo)
        os.execve(cli, [str(cli)], env)
    raw = bytearray()
    exited = False

    def read_one():
        nonlocal exited
        if not select.select([fd], [], [], 0.05)[0]:
            return
        try:
            part = os.read(fd, 65536)
        except OSError as exc:
            if exc.errno in (errno.EIO, errno.EAGAIN):
                return
            raise
        if b"\x1b[6n" in part:
            os.write(fd, b"\x1b[1;1R")
        raw.extend(part)
        if len(raw) > 256_000:
            del raw[:-128_000]
        exited = not part

    def wait_for(test, explanation, seconds=12):
        until = time.monotonic() + seconds
        while time.monotonic() < until:
            read_one()
            if test():
                return
            if exited:
                break
        raise AssertionError(explanation + "\n" + repr(re.findall(r"(?:.{0,15}(?:MCP|Saved configuration|[Nn]o active|[Rr]ead only|/mcp).{0,155})", text())[-18:]))

    def pump(seconds):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            read_one()

    def text():
        return re.sub(rb"\x1b\[[0-?]*[ -/]*[@-~]", b"", raw).decode(errors="replace")

    try:
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 140, 0, 0))
        os.set_blocking(fd, False)
        wait_for(lambda: b"\x1b[?1049h" in raw, "interactive native TUI never drew")
        pump(0.65)
        # Individual human-like key events, not the TUI's terminal paste burst.
        for char in b"/mcp":
            os.write(fd, bytes([char]))
            pump(0.18)
        os.write(fd, b"\r")
        for label in (
            "MCP · Read only",
            "Current session: tools eligible for model use",
            "No active session.",
            "Saved configuration",
            "panel_fixture · streamable_http · Enabled in settings",
            "Allowed tool names: lookup",
            "This view does not start servers or test connections.",
        ):
            wait_for(lambda: label in text(), f"real TUI panel missing {label!r}")
        assert "private-fixture-path" not in text()
        assert not select.select([wire], [], [], 0.2)[0], "TUI opened an actual socket"
        assert config.read_bytes() == config_before, "read-only panel wrote configuration"
        os.write(fd, b"\x1b")
        pump(0.2)
        os.write(fd, b"\x11")
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            read_one()
            child, status = os.waitpid(pid, os.WNOHANG)
            if child:
                exited = True
                assert os.waitstatus_to_exitcode(status) == 0
                break
        assert exited, "TUI did not release on Esc then Ctrl+Q"
        assert not select.select([wire], [], [], 0.1)[0], "TUI closed with an unexpected socket"
        print("PASS native TUI /mcp saved vs active, no socket, stable config, normal exit")
    finally:
        if not exited:
            os.kill(pid, signal.SIGKILL)
            os.waitpid(pid, 0)
        os.close(fd)


if __name__ == "__main__":
    main()
