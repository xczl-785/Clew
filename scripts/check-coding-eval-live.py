#!/usr/bin/env python3
"""Explicit offline smoke of `clew eval --live`; synthetic loopback provider only.

No personal config, real credentials or provider is used. Requires an already
built Clew binary (on Windows, use a package containing the normal MXC helper).
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    observed = []

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            messages = body.get("messages", [])
            observed.append({
                "path": self.path,
                "model": body.get("model"),
                "tools": [tool.get("function", {}).get("name") for tool in body.get("tools", [])],
                "tool_outputs": sum(message.get("role") == "tool" for message in messages),
            })
            step = len(observed)
            if step <= 2:
                name, arguments = (
                    ("search_text", {"query": "fn main"}) if step == 1 else
                    ("read_file", {"path": "src/main.rs", "start_line": 1, "end_line": 8})
                )
                delta = {"role": "assistant", "tool_calls": [{"index": 0, "id": f"call-{step}", "type": "function", "function": {"name": name, "arguments": json.dumps(arguments)}}]}
                finish = "tool_calls"
            else:
                delta = {"role": "assistant", "content": "Entry: main at src/main.rs:5. Direct callee: app::run() at src/main.rs:7."}
                finish = "stop"
            frame = {"id": f"eval-{step}", "object": "chat.completion.chunk", "created": 1, "model": "eval-fixture", "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}
            usage = {"id": f"eval-{step}", "object": "chat.completion.chunk", "created": 1, "model": "eval-fixture", "choices": [], "usage": {"prompt_tokens": 100, "completion_tokens": 10, "total_tokens": 110, "prompt_tokens_details": {"cached_tokens": 50}}}
            data = ("data: " + json.dumps(frame) + "\n\ndata: " + json.dumps(usage) + "\n\ndata: [DONE]\n\n").encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        with tempfile.TemporaryDirectory(prefix="live-fixture-", dir=output) as temporary:
            home = Path(temporary)
            config = home / ".clew" / "config.json"
            config.parent.mkdir()
            config.write_text(json.dumps({"models": {
                "services": {"synthetic": {"base_url": f"http://127.0.0.1:{server.server_port}/v1", "auth": {"type": "none"}}},
                "profiles": {"eval-fixture": {"service": "synthetic", "model": "eval-fixture", "protocol": "chat_completions", "context_window_tokens": 64000, "max_output_tokens": 4096, "output_reserve_tokens": 4096, "compact_threshold_tokens": 50000}},
            }}), encoding="utf-8")
            original = config.read_bytes()
            environment = {key: value for key, value in os.environ.items() if not key.upper().endswith("_API_KEY") and key.upper() not in {"HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"}}
            environment.update(HOME=str(home), USERPROFILE=str(home), NO_PROXY="127.0.0.1,localhost", no_proxy="127.0.0.1,localhost")
            completed = subprocess.run([str(binary), "eval", "--live", "--profile", "eval-fixture", "--case", "locate-entry", "--timeout-secs", "120", "--output", str(output)], env=environment, capture_output=True, text=True, timeout=150)
            unchanged = config.read_bytes() == original
            if completed.returncode != 0:
                raise RuntimeError(f"synthetic live entry failed ({completed.returncode}): {completed.stderr}")
            report = json.loads((output / "report.json").read_text())
            metrics = report["cases"][0]["metrics"]
            assert report["mode"] == "live" and report["cases"][0]["passed"]
            assert len(observed) == 3 and [request["tool_outputs"] for request in observed] == [0, 1, 2], observed
            assert all(request["model"] == "eval-fixture" and request["path"] == "/v1/chat/completions" for request in observed)
            assert "read_file" in observed[0]["tools"] and "search_text" in observed[0]["tools"]
            assert metrics["tool_calls"] == metrics["tool_successes"] == 2
            assert metrics["input_tokens"] == 300 and metrics["output_tokens"] == 30
            assert metrics["cache_read_tokens"] == 150 and metrics["cache_hit_rate"] == 0.5
            assert unchanged
            proof = {"test": "synthetic_loopback_via_live_entry", "real_provider_tested": False, "paid_model_requests": 0, "configuration_unchanged": unchanged, "requests": observed, "passed": True}
            (output / "live-entry-proof.json").write_text(json.dumps(proof, indent=2), encoding="utf-8")
            print("PASS: synthetic loopback via --live/profile/ProductionModel; 3 requests, 2 real repository tools. Not a real-provider/model-quality test.")
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)


if __name__ == "__main__":
    main()
