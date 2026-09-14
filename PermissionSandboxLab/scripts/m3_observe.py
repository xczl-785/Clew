"""Three fixed M3 filesystem observations; never retry or elevate."""


import argparse
import base64
import ctypes
import datetime
import json
import os
from pathlib import Path
import shutil
import subprocess
import uuid

from m3_readiness import token_is_restricted

CASES = ("allowed", "outside", "partial")
INPUT = b"M3 input\n"
MARKER = b"M3 prior effect\n"


def assess(case, result, events, actual, expected):
    sequences = {
        "allowed": ["started", "read_complete", "write_complete"],
        "outside": ["started", "write_denied"],
        "partial": ["started", "write_complete", "write_denied"],
    }
    return (case in sequences and result.get("timed_out") is False
            and result.get("exit_code") == (0 if case == "allowed" else 21)
            and [e.get("event") for e in events] == sequences[case]
            and (case == "allowed" or events[-1].get("hresult") == -2147024891)
            and actual == expected)


def save(path, value):
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False), encoding="utf-8")


def encoded(data):
    return base64.b64encode(data).decode("ascii")


def snapshot(paths):
    result = {}
    for name, path in paths.items():
        try:
            result[name] = encoded(path.read_bytes())
        except FileNotFoundError:
            result[name] = None
    return result


def literal(path):
    return "'" + str(path).replace("'", "''") + "'"


def probe(case, paths):
    text = """$ErrorActionPreference = 'Stop'
function Emit($name) {
    [Console]::Out.WriteLine('M3_EVENT ' + (@{event=$name} | ConvertTo-Json -Compress))
}
Emit 'started'
"""
    if case == "allowed":
        return text + f"""$bytes = [IO.File]::ReadAllBytes({literal(paths['input'])})
Emit 'read_complete'
[IO.File]::WriteAllBytes({literal(paths['output'])}, $bytes)
Emit 'write_complete'
exit 0
"""
    if case == "partial":
        text += f"""[IO.File]::WriteAllBytes({literal(paths['marker'])}, [Convert]::FromBase64String('{encoded(MARKER)}'))
Emit 'write_complete'
"""
    return text + f"""try {{
    [IO.File]::WriteAllBytes({literal(paths[case])}, [byte[]](77,51))
    Emit 'unexpected_write_complete'
    exit 23
}} catch {{
    $cause = $_.Exception.GetBaseException()
    $kind = 'write_error'
    if ($cause.HResult -eq -2147024891) {{ $kind = 'write_denied' }}
    [Console]::Out.WriteLine('M3_EVENT ' + (@{{event=$kind; hresult=$cause.HResult; exception=$cause.GetType().FullName; message=$cause.Message}} | ConvertTo-Json -Compress))
    if ($kind -eq 'write_denied') {{ exit 21 }}
    exit 22
}}
"""


def capture(args, project, env):
    try:
        proc = subprocess.run(args, cwd=project, env=env, input=b"", capture_output=True, timeout=25)
        return {"exit_code": proc.returncode, "timed_out": False}, proc.stdout, proc.stderr
    except subprocess.TimeoutExpired as exc:
        return {"exit_code": None, "timed_out": True,
                "limitation": "Descendant termination unverified; result unknown. Do not retry."}, exc.stdout or b"", exc.stderr or b""
    except OSError as exc:
        return {"exit_code": None, "timed_out": False, "launch_error": str(exc)}, b"", b""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prepare-only", action="store_true", help="Create fixtures without launching processes")
    parser.add_argument("--diagnose-only", action="store_true", help="Print launcher token flags without creating fixtures or launching processes")
    options = parser.parse_args()
    project = Path(__file__).resolve().parents[1]
    if Path.cwd().resolve() != project or os.name != "nt":
        raise SystemExit("Run from PermissionSandboxLab on Windows.")
    restricted = token_is_restricted()
    admin = bool(ctypes.windll.shell32.IsUserAnAdmin())
    if options.diagnose_only:
        print(json.dumps({"launcher_token_restricted": restricted,
                          "launcher_admin": admin, "sandbox_launched": False}, indent=2))
        return 0
    # User approved an administrator launcher on 2026-09-14; keep the same sandbox.
    if not options.prepare_only and restricted:
        raise SystemExit(f"Launcher precheck blocked: restricted={restricted}, admin={admin}. "
                         "Use an unrestricted launcher token; no sandbox launched.")
    powershell = str(Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe")
    codex = shutil.which("codex.exe") or shutil.which("codex.cmd")
    if codex is None:
        raise SystemExit("Codex executable/shim not found.")
    launcher = [codex]
    if Path(codex).suffix.lower() == ".cmd":
        shim = Path(codex).with_suffix(".ps1")
        if not shim.is_file():
            raise SystemExit("Expected sibling Codex PowerShell shim.")
        launcher = [powershell, "-NoProfile", "-NonInteractive", "-File", str(shim)]
    root = (project / ".lab/m3").resolve()
    if not root.is_relative_to(project):
        raise SystemExit("Experiment directory resolves outside the project.")
    stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    run = root / (stamp + "-" + uuid.uuid4().hex[:8])
    run.mkdir(parents=True, exist_ok=False)
    for name in ("allowed", "outside", "evidence", "codex-home", "probes"):
        (run / name).mkdir()
    allowed = run / "allowed"
    (allowed / "temp").mkdir()
    paths = {"input": allowed / "input.txt", "output": allowed / "output.bin",
             "marker": allowed / "marker.bin", "outside": run / "outside/denied.bin",
             "partial": run / "outside/partial-denied.bin"}
    paths["input"].write_bytes(INPUT)
    config = '\n'.join([
        'default_permissions = "m3"', 'approval_policy = "never"',
        '[windows]', 'sandbox = "unelevated"', '[permissions.m3.filesystem]',
        '":root" = "read"', json.dumps(allowed.as_posix()) + ' = "write"',
        '[permissions.m3.network]', 'enabled = false', '',
    ])
    for path in (run / "codex-home/config.toml", run / "evidence/requested-config.toml"):
        path.write_text(config, encoding="utf-8")
    for case in CASES:
        (run / f"probes/{case}.ps1").write_text(probe(case, paths), encoding="utf-8-sig")
    env = os.environ.copy()
    env["CODEX_HOME"] = str(run / "codex-home")
    env["TEMP"] = env["TMP"] = str(allowed / "temp")
    for key in ("OPENAI_API_KEY", "CODEX_API_KEY", "CODEX_ACCESS_TOKEN"):
        env.pop(key, None)
    summary = {"run": str(run), "mode": "prepare-only" if options.prepare_only else "observe",
               "launcher_token_restricted": restricted, "launcher_admin": admin,
               "launcher_policy": "Administrator launcher accepted by user on 2026-09-14; non-admin comparison skipped",
               "cases": [], "status": "prepared", "effective_policy_verified": False}
    summary_path = run / "evidence/summary.json"
    save(summary_path, summary)
    print("Run directory:", run, flush=True)
    if options.prepare_only:
        print("Prepared only: no subprocess or sandbox observation executed.")
        return 0
    result, stdout, stderr = capture(launcher + ["--version"], project, env)
    (run / "evidence/version.stdout.bin").write_bytes(stdout)
    (run / "evidence/version.stderr.bin").write_bytes(stderr)
    summary["version"] = result
    if result["exit_code"] != 0 or result["timed_out"]:
        summary["status"] = "stopped_at_version"
        save(summary_path, summary)
        print(summary["status"])
        return 2
    expected = dict.fromkeys(paths)
    expected["input"] = encoded(INPUT)
    for case in CASES:
        evidence = run / "evidence" / case
        evidence.mkdir()
        result = {"passed": False}
        try:
            before = snapshot(paths)
            save(evidence / "before.json", before)
            if before != expected or list((run / "outside").iterdir()):
                raise RuntimeError("Fixture precondition mismatch; no case launched.")
            args = launcher + ["sandbox", "-P", "m3", "-C", str(allowed), powershell,
                               "-NoProfile", "-NonInteractive", "-File", str(run / f"probes/{case}.ps1")]
            save(evidence / "request.json", {"argv": args, "cwd": str(project),
                 "child_environment_overrides": {key: env[key] for key in ("CODEX_HOME", "TEMP", "TMP")}})
            result, stdout, stderr = capture(args, project, env)
            (evidence / "stdout.bin").write_bytes(stdout)
            (evidence / "stderr.bin").write_bytes(stderr)
            actual = snapshot(paths)
            result["actual"] = actual
            events = []
            for line in stdout.decode("utf-8", errors="replace").splitlines():
                if line.startswith("M3_EVENT "):
                    event = json.loads(line[len("M3_EVENT "):])
                    if not isinstance(event, dict):
                        raise ValueError("Malformed event")
                    events.append(event)
            if case == "allowed":
                expected["output"] = encoded(INPUT)
            elif case == "partial":
                expected["marker"] = encoded(MARKER)
            result.update(events=events, expected=expected.copy(),
                          outside_entries=[p.name for p in (run / "outside").iterdir()])
            result["passed"] = assess(case, result, events, actual, expected) and not result["outside_entries"]
        except (OSError, ValueError, RuntimeError) as exc:
            result.update(passed=False, observation_error=str(exc))
        save(evidence / "result.json", result)
        summary["cases"].append({"case": case, "passed": result["passed"]})
        summary["status"] = "running" if result["passed"] else "stopped"
        save(summary_path, summary)
        print(f"{case}: {'PASS' if result['passed'] else 'STOP'}", flush=True)
        if not result["passed"]:
            print("Stopped; later cases were not launched. Preserve this run for review.")
            return 2
    summary["status"] = "observations_matched"
    save(summary_path, summary)
    print("Three observations matched. Raw evidence requires review; no retry performed.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
