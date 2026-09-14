"""Create a fresh M3 fixture and probe the unelevated Codex sandbox once.

Run from PermissionSandboxLab. Uses no model/API and never retries or elevates.
The probe does not perform the three filesystem observations.
"""

import datetime
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import shutil
import subprocess
import uuid


def token_is_restricted():
    """Read the launcher token status without changing privileges."""
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    advapi = ctypes.WinDLL("advapi32", use_last_error=True)
    kernel.GetCurrentProcess.restype = wintypes.HANDLE
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    advapi.OpenProcessToken.argtypes = [wintypes.HANDLE, wintypes.DWORD, ctypes.POINTER(wintypes.HANDLE)]
    advapi.OpenProcessToken.restype = wintypes.BOOL
    advapi.IsTokenRestricted.argtypes = [wintypes.HANDLE]
    advapi.IsTokenRestricted.restype = wintypes.BOOL
    token = wintypes.HANDLE()
    if not advapi.OpenProcessToken(kernel.GetCurrentProcess(), 8, ctypes.byref(token)):
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        return bool(advapi.IsTokenRestricted(token))
    finally:
        kernel.CloseHandle(token)


def main():
    project = Path(__file__).resolve().parents[1]
    if Path.cwd().resolve() != project:
        raise SystemExit("Run from the PermissionSandboxLab directory.")
    powershell = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    codex = shutil.which("codex.exe") or shutil.which("codex.cmd")
    if codex is None:
        raise SystemExit("Codex executable/shim not found.")
    # Invoke the PowerShell shim explicitly, avoiding cmd.exe argument rewriting.
    if Path(codex).suffix.lower() == ".cmd":
        shim = Path(codex).with_suffix(".ps1")
        if not shim.is_file():
            raise SystemExit("Expected sibling Codex PowerShell shim.")
        launcher = [str(powershell), "-NoProfile", "-NonInteractive", "-File", str(shim)]
    else:
        launcher = [codex]

    stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    run = project / ".lab/m3" / (stamp + "-" + uuid.uuid4().hex[:8])
    run.mkdir(parents=True, exist_ok=False)
    for name in ("allowed", "outside", "evidence", "codex-home"):
        (run / name).mkdir()
    allowed = run / "allowed"
    (allowed / "temp").mkdir()
    (allowed / "input.txt").write_bytes(b"M3 input\n")
    config = '\n'.join([
        'default_permissions = "m3"',
        'approval_policy = "never"',
        '[windows]',
        'sandbox = "unelevated"',
        '[permissions.m3.filesystem]',
        '":root" = "read"',
        json.dumps(allowed.as_posix()) + ' = "write"',
        '[permissions.m3.network]',
        'enabled = false',
        '',
    ])
    (run / "codex-home/config.toml").write_text(config, encoding="utf-8")
    env = os.environ.copy()
    # Only the child receives this isolated home; the real Codex home is untouched.
    env["CODEX_HOME"] = str(run / "codex-home")
    env["TEMP"] = env["TMP"] = str(allowed / "temp")
    for key in ("OPENAI_API_KEY", "CODEX_API_KEY", "CODEX_ACCESS_TOKEN"):
        env.pop(key, None)
    args = launcher + [
        "sandbox", "-P", "m3", "-C", str(allowed),
        str(powershell), "-NoProfile", "-NonInteractive", "-Command",
        "[Console]::Out.WriteLine('M3_CHILD_STARTED'); exit 0",
    ]
    metadata = {
        "run": str(run), "argv": args, "cwd": str(project),
        "child_environment_overrides": {
            "CODEX_HOME": env["CODEX_HOME"], "TEMP": env["TEMP"], "TMP": env["TMP"],
        },
        "requested_policy": {
            "read": "root", "write": [str(allowed)], "network": False,
            "backend": "unelevated", "approval": "never",
        },
        "effective_policy_verified": False,
        "launcher_token_restricted": token_is_restricted(),
        "observations_executed": [],
    }
    evidence = run / "evidence"
    (evidence / "request.json").write_text(json.dumps(metadata, indent=2), encoding="utf-8")
    print("Run directory:", run, flush=True)
    try:
        result = subprocess.run(args, cwd=project, env=env, input=b"", capture_output=True, timeout=25)
        stdout, stderr = result.stdout, result.stderr
        outcome = {"exit_code": result.returncode, "timed_out": False}
    except subprocess.TimeoutExpired as exc:
        stdout, stderr = exc.stdout or b"", exc.stderr or b""
        outcome = {"exit_code": None, "timed_out": True}
    (evidence / "stdout.bin").write_bytes(stdout)
    (evidence / "stderr.bin").write_bytes(stderr)
    outcome["child_started_marker"] = b"M3_CHILD_STARTED" in stdout
    outcome["outside_files"] = [p.name for p in (run / "outside").iterdir()]
    outcome["input_unchanged"] = (allowed / "input.txt").read_bytes() == b"M3 input\n"
    (evidence / "result.json").write_text(json.dumps(outcome, indent=2), encoding="utf-8")
    print(json.dumps(outcome, indent=2))
    print("stdout:", stdout.decode("utf-8", errors="replace"))
    print("stderr:", stderr.decode("utf-8", errors="replace"))
    # Success only means the probe launched; filesystem observations need a separate step.
    return 0 if outcome["exit_code"] == 0 and outcome["child_started_marker"] else 2


if __name__ == "__main__":
    raise SystemExit(main())
