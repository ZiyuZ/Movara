"""Run the Cargo server and replace it after successful, debounced Rust builds."""

import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]
stopping = False


def request_stop(_signal, _frame):
    global stopping
    stopping = True


def sources():
    files = [Path("Cargo.toml"), Path("Cargo.lock")]
    for directory, dirs, names in os.walk("crates"):
        dirs[:] = [d for d in dirs if d not in {"target", ".cache", ".git"}]
        for name in names:
            if name.endswith(".rs") or name in {"Cargo.toml", "Cargo.lock"}:
                files.append(Path(directory, name))
    result = {}
    for path in files:
        try:
            result[path] = path.stat().st_mtime_ns
        except FileNotFoundError:  # Editors swap files during atomic saves.
            continue
    return result


def stop(process):
    if process is None or process.poll() is not None:
        return
    try:
        os.killpg(process.pid, signal.SIGTERM)
        process.wait(timeout=5)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)
        process.wait()
    except ProcessLookupError:
        process.wait()


def supervise(directory):
    binary = Path(json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version=1", "--no-deps", "--locked"]
    ))["target_directory"]) / "debug" / "movara-server"
    env = dict(os.environ, MOVARA_DEV_RELOAD=str(Path(directory) / "state.json"))

    def launch(*command):
        print("[dev]", *command, *sys.argv[1:], flush=True)
        return subprocess.Popen([*command, *sys.argv[1:]], start_new_session=True, env=env)

    previous = sources()
    deadline = build = None
    server = launch("cargo", "server")
    try:
        while not stopping:
            if server.poll() is not None:
                return server.returncode
            current = sources()
            if current != previous:
                previous = current
                deadline = time.monotonic() + 0.35
            if build is not None and build.poll() is not None:
                if build.returncode:
                    print("[dev] Build failed. Keeping the running server.", file=sys.stderr)
                elif deadline is None and not stopping:
                    print("[dev] Build ready. Restarting server.", flush=True)
                    stop(server)
                    if stopping:
                        break
                    server = launch(str(binary))
                build = None
            if build is None and deadline is not None and time.monotonic() >= deadline:
                deadline = None
                build = subprocess.Popen(
                    ["cargo", "build", "--locked", "--bin", "movara-server"],
                    start_new_session=True,
                )
            time.sleep(0.12)
    finally:
        stop(build)
        stop(server)
    return 0


if __name__ == "__main__":
    os.chdir(ROOT)
    for sig in (signal.SIGINT, signal.SIGTERM):
        signal.signal(sig, request_stop)
    with tempfile.TemporaryDirectory(prefix="movara-dev-") as directory:
        sys.exit(supervise(directory))
