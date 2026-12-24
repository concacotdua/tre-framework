#!/usr/bin/env python3
"""Local stdio MCP server for the fixed Tre Linux verification suites."""

import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import threading
import uuid

ROOT = Path(__file__).resolve().parents[2]
COMPOSE = ROOT / "bench" / "connector" / "compose.yml"
TRE_LINUX_IMAGE = "tre-framework-tre-linux:latest"
COMPOSE_PROJECT = "tre-framework"
VERIFIER_CONTAINER = "tre-linux"
CHROMIUM_DOCUMENT = "<h1>tre-chromium-ok</h1>"
SUITES = ("all", "test", "workers", "streaming", "giong-first", "compare", "dogfood", "pilot-release", "pilot-capacity")
DRIVERS = ("epoll", "io_uring", "both")
PROTOCOLS = ("2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25")
TOOLS = [
    {"name": "docker_status", "description": "Check Docker daemon access from this MCP process.",
     "inputSchema": {"type": "object", "additionalProperties": False}},
    {"name": "chromium_status", "description": "Render a test document with headless Chromium and report the runtime used.",
     "inputSchema": {"type": "object", "additionalProperties": False}},
    {"name": "run_verification", "description": "Start one fixed Tre Linux verification suite in Docker.",
     "inputSchema": {
         "type": "object", "additionalProperties": False, "required": ["suite", "driver"],
         "properties": {"suite": {"enum": SUITES}, "driver": {"enum": DRIVERS}},
     }},
    {"name": "verification_status", "description": "Read the current or latest run status and log tail.",
     "inputSchema": {"type": "object", "additionalProperties": False}},
]

job = None


def docker_path():
    return shutil.which("docker") or "/usr/local/bin/docker"


def docker_status():
    result = subprocess.run(
        [docker_path(), "info", "--format", "{{.ServerVersion}}"],
        capture_output=True, text=True, timeout=10,
    )
    return {"reachable": result.returncode == 0, "detail": (result.stdout.strip() or result.stderr.strip() or f"Docker exited with code {result.returncode}")}


def chromium_status():
    if os.environ.get("TRE_BROWSER_RUNTIME") == "tre-linux-container":
        return chromium_in_tre_linux()
    executable = os.environ.get("TRE_BROWSER_EXECUTABLE")
    if not executable:
        cache = Path.home() / "Library" / "Caches" / "ms-playwright"
        arch = "arm64" if platform.machine() == "arm64" else "x64"
        candidates = cache.glob(f"chromium_headless_shell-*/chrome-headless-shell-mac-{arch}/chrome-headless-shell")
        revisions = ((path.parent.parent.name.rsplit("-", 1)[-1], path) for path in candidates)
        installed = sorted((int(rev), path) for rev, path in revisions if rev.isdecimal())
        executable = next((str(path) for _, path in reversed(installed) if os.access(path, os.X_OK)), None)
        executable = executable or shutil.which("chromium")
    if not executable:
        return {"reachable": False, "detail": "Chromium was not found. Set TRE_BROWSER_EXECUTABLE."}

    with tempfile.TemporaryDirectory(prefix="tre-chromium-") as profile:
        result = subprocess.run(
            [executable, "--headless", "--no-first-run", f"--user-data-dir={profile}",
             "--dump-dom", f"data:text/html,{CHROMIUM_DOCUMENT}"],
            capture_output=True, text=True, timeout=15,
        )
    mach_denied = (platform.system() == "Darwin" and result.returncode != 0
                   and "MachPortRendezvousServer" in result.stderr and "Permission denied (1100)" in result.stderr)
    if mach_denied:
        fallback = chromium_in_tre_linux()
        fallback["host_chromium"] = "macOS denied Chromium's Mach port (1100)"
        return fallback
    return chromium_result(result, "host")


def chromium_result(result, runtime):
    rendered = result.returncode == 0 and CHROMIUM_DOCUMENT in result.stdout
    detail = "Rendered a test document" if rendered else (result.stderr.strip() or "Test document was not rendered")
    return {"reachable": rendered, "exit_code": result.returncode, "runtime": runtime, "detail": detail}


def chromium_in_tre_linux():
    script = """
set -eu
for browser in /ms-playwright/chromium_headless_shell-*/chrome-linux/headless_shell \
               /ms-playwright/chromium_headless_shell-*/chrome-headless-shell-linux*/chrome-headless-shell; do
    if test -x "$browser"; then
        exec "$browser" --no-sandbox --disable-dev-shm-usage --user-data-dir=/tmp/tre-chromium --dump-dom "$1"
    fi
done
echo "Headless Chromium missing in the Tre Linux image" >&2
exit 127
"""
    name = f"tre-chromium-check-{uuid.uuid4().hex[:12]}"
    command = [
        docker_path(), "run", "--name", name, "--rm", "--pull=never", "--network=none",
        "--read-only", "--tmpfs", "/tmp:rw,nosuid,size=96m", "--cap-drop=ALL",
        "--security-opt=no-new-privileges", "--user", "pwuser", "--env", "HOME=/tmp",
        "--entrypoint", "/bin/sh", TRE_LINUX_IMAGE, "-c", script, "tre-smoke",
        f"data:text/html,{CHROMIUM_DOCUMENT}",
    ]
    try:
        result = subprocess.run(command, capture_output=True, text=True, timeout=15)
    except subprocess.TimeoutExpired:
        subprocess.run([docker_path(), "rm", "-f", name], capture_output=True, timeout=5, check=False)
        raise
    return chromium_result(result, "tre-linux-container")


def finish(process):
    process.wait()


def call_tool(name, inputs):
    global job
    if name == "docker_status" and not inputs:
        return docker_status()
    if name == "chromium_status" and not inputs:
        return chromium_status()
    if name == "verification_status" and not inputs:
        if job is None:
            return {"state": "idle"}
        process, log, suite, driver = job
        with log.open("rb") as stream:
            stream.seek(max(0, log.stat().st_size - 12000))
            tail = stream.read(12000).decode(errors="replace")
        exit_code = process.poll()
        state = "running" if exit_code is None else "passed" if exit_code == 0 else "failed"
        return {"state": state, "suite": suite, "driver": driver, "exit_code": exit_code, "log_tail": tail}
    if name != "run_verification" or set(inputs) != {"suite", "driver"}:
        raise ValueError("unknown tool or invalid arguments")
    suite, driver = inputs["suite"], inputs["driver"]
    if suite not in SUITES or driver not in DRIVERS:
        raise ValueError("invalid suite or driver")
    if job is not None and job[0].poll() is None:
        raise ValueError("a verification run is already active")
    status = docker_status()
    if not status["reachable"]:
        raise RuntimeError(status["detail"])
    with tempfile.NamedTemporaryFile(prefix="tre-verification-", suffix=".log", delete=False) as log:
        image = subprocess.run(
            [docker_path(), "image", "inspect", TRE_LINUX_IMAGE],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=10,
        )
        # The image holds the toolchain; current project sources are bind-mounted.
        # Reuse it offline instead of contacting registries on every verification.
        build_flags = [] if image.returncode == 0 else ["--build"]
        command = [
            docker_path(), "compose", "-p", COMPOSE_PROJECT, "-f", str(COMPOSE), "run",
            *build_flags, "--rm", "-T", "--name", VERIFIER_CONTAINER, "tre-linux",
            "bash", "bench/connector/run-linux.sh", suite, driver,
        ]
        # Buildx records activity even for cached builds; keep it in the workspace.
        build_env = os.environ.copy()
        build_env.setdefault("BUILDX_CONFIG", str(ROOT / "target-linux" / "buildx"))
        Path(build_env["BUILDX_CONFIG"]).mkdir(parents=True, exist_ok=True)
        process = subprocess.Popen(command, cwd=ROOT, env=build_env, stdin=subprocess.DEVNULL,
                                   stdout=log, stderr=log, start_new_session=True)
        if job is not None:
            job[1].unlink(missing_ok=True)
        job = (process, Path(log.name), suite, driver)
        threading.Thread(target=finish, args=(process,), daemon=True).start()
    return {"state": "running", "suite": suite, "driver": driver}


def respond(message):
    method = message.get("method")
    if "id" not in message:
        return None
    response = {"jsonrpc": "2.0", "id": message["id"]}
    params = message.get("params") or {}
    if method == "initialize":
        requested = params.get("protocolVersion")
        result = {
            "protocolVersion": requested if requested in PROTOCOLS else PROTOCOLS[-1],
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "tre-linux", "version": "0.1.0"},
        }
    elif method == "ping":
        result = {}
    elif method == "tools/list":
        result = {"tools": TOOLS}
    elif method == "tools/call":
        try:
            payload = call_tool(params.get("name"), params.get("arguments") or {})
            result = {"content": [{"type": "text", "text": json.dumps(payload)}]}
        except (OSError, ValueError, RuntimeError, subprocess.TimeoutExpired) as error:
            result = {"content": [{"type": "text", "text": str(error)}], "isError": True}
    else:
        return {**response, "error": {"code": -32601, "message": "Method not found"}}
    return {**response, "result": result}


if __name__ == "__main__":
    for line in sys.stdin:
        try:
            request = json.loads(line)
            reply = respond(request)
        except (TypeError, AttributeError, ValueError):
            reply = {"jsonrpc": "2.0", "id": None, "error": {"code": -32600, "message": "Invalid request"}}
        if reply is not None:
            print(json.dumps(reply), flush=True)
