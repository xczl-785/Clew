"""Probe unmodified production ingress and model admission without calling an API."""
import argparse
import json
import os
from pathlib import Path
import select
import socket
import struct
import subprocess
import tempfile
import time
import zlib

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("sidecar", type=Path)
parser.add_argument("scratch", type=Path)
args = parser.parse_args()
binary = args.sidecar.resolve(strict=True)
with tempfile.TemporaryDirectory(prefix="cba-production-image-", dir=args.scratch) as temporary:
    root = Path(temporary)
    home, repo = root / "home", root / "project"
    repo.mkdir()
    tmp = root / "tmp"
    tmp.mkdir()
    config = home / ".clew"
    config.mkdir(parents=True)
    environment = {
        "PATH": os.environ["PATH"],
        "HOME": str(home),
        "TMPDIR": str(tmp),
        "LANG": "en_US.UTF-8",
        "CLEW_QA_OPENAI_KEY": "fixture-value-never-sent-to-an-api",
    }

    def prepare(raw: bytes):
        run = subprocess.run(
            [binary, "desktop-data", "--prepare-image"], input=raw,
            env=environment, capture_output=True, check=True, timeout=10,
        )
        return json.loads(run.stdout)

    def chunk(name: bytes, data: bytes):
        return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))

    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">II5B", 32, 30, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress((b"\0" + b"\xc0\x20\x30" * 32) * 30))
        + chunk(b"IEND", b"")
    )
    image = prepare(png)
    assert image["ref"]["width"] == 32 and image["ref"]["height"] == 30
    assert image["preview"].startswith("data:image/png;base64,")
    gif = b"GIF89a\1\0\1\0\x80\0\0\0\0\0\xff\xff\xff,\0\0\0\0\1\0\1\0\0\2\2D\1\0;"
    assert prepare(gif)["ref"]["mime"] == "image/png"
    assert prepare(b"<svg/>")["error"]["code"] == "image_unsupported_format"
    assert prepare(bytes(16 * 1024 * 1024 + 1))["error"]["code"] == "image_source_too_large"

    def exchange(backend, url=None, model="gpt-4.1"):
        service = {
            "backend": backend,
            "auth": {"type": "bearer_env", "variable": "CLEW_QA_OPENAI_KEY"},
        }
        if url:
            service["base_url"] = url
        (config / "config.json").write_text(json.dumps({
            "permissions": {"mode": "ask", "include_temp": False},
            "models": {
                "default_profile": "fixture",
                "services": {"fixture": service},
                "profiles": {"fixture": {
                    "service": "fixture",
                    "model": model,
                    "protocol": "responses",
                    "context_window_tokens": 65536,
                    "max_output_tokens": 1024,
                    "output_reserve_tokens": 1024,
                    "compact_threshold_tokens": 20000,
                }},
            },
        }))
        commands = [{"method": "hello_identity", "version": 1}]
        if url:
            commands.append({
                "method": "start_images", "input_id": "fixture", "text": "fixture",
                "images": [image["preview"]],
            })
        with subprocess.Popen(
            [binary, "app-server", "--stdio", "--repo", repo],
            env=environment, cwd=repo, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            bufsize=0,
        ) as child:
            def send(identifier, command):
                child.stdin.write((json.dumps({"id": identifier, "command": command}) + "\n").encode())

            def receive():
                assert select.select([child.stdout], [], [], 6)[0], "no sidecar response"
                return json.loads(child.stdout.readline())

            try:
                replies = []
                for i, command in enumerate(commands, start=1):
                    send(i, command)
                    response = receive()
                    assert response["id"] == i, response
                    replies.append(response["result"])
                if url:
                    assert replies[-1] == {"Ok": {"accepted": True}}, replies[-1]
                    deadline = time.monotonic() + 6
                    while time.monotonic() < deadline:
                        event = receive().get("event", {})
                        assert event.get("type") not in ("input_recorded", "turn_started"), event
                        if event.get("type") == "turn_result":
                            assert event["outcome"] == "failed", event
                            assert event["failure_kind"] == "model_images_unsupported", event
                            break
                    else:
                        raise AssertionError("no terminal model-images rejection")
                close_id = len(commands) + 1
                send(close_id, {"method": "close"})
                assert receive()["id"] == close_id
                assert child.wait(timeout=5) == 0
                return replies
            finally:
                if child.poll() is None:
                    child.kill()

    # Official service is exercised by the read-only hello, never an accepted Start.
    official = exchange("openai_sdk")
    assert official[0]["Ok"]["workingModel"]["userImagesPending"] is True
    assert "userImages" not in official[0]["Ok"]["workingModel"]
    for model in ("gpt-5.4", "gpt-6.2-sol", "gpt-6.2-astra"):
        assert exchange("openai_sdk", model=model)[0]["Ok"]["workingModel"]["userImagesPending"] is True
    for model in ("future-unknown-model", "gpt-3.5-turbo", "gpt-image-1"):
        item=exchange("openai_sdk", model=model)[0]["Ok"]["workingModel"]
        assert "userImages" not in item and "userImagesPending" not in item
    # A failing assertion still never sends to an unrelated local service.
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sink:
        sink.bind(("127.0.0.1", 0))
        sink.listen(1)
        custom = exchange(
            "custom",
            f"http://127.0.0.1:{sink.getsockname()[1]}/v1/",
            model="unverified-custom-image-model",
        )
        assert "userImages" not in custom[0]["Ok"]["workingModel"]
        assert custom[1] == {"Ok": {"accepted": True}}
        assert not select.select([sink], [], [], 0)[0], "unsupported model received request"
    # Preparing the session may create a thread header. Rejected input must
    # not allocate a turn, commit the message, or leave any image blobs.
    for log in (config / "threads").rglob("*.jsonl"):
        records = [json.loads(line) for line in log.read_text().splitlines()]
        assert not any(row.get("turn_id") is not None for row in records), records
        assert not any(row.get("event") == "image_user_message_submitted" for row in records)
        assert not any(row.get("image_attachments") for row in records)
    assert not list((config / "threads").rglob("*.png"))
    probe = subprocess.run(
        [binary, "--qa-image-fixture-identity"], env=environment,
        capture_output=True, timeout=5,
    )
    assert probe.stdout.strip() != b"cba-image-loopback-test-only"
print("PASS production: native prepare, input limits, fixed SDK discovery, unsupported custom blocked")
