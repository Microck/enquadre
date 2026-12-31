#!/usr/bin/env python3
"""Run the frozen capture/editor protocol inside a disposable Unix desktop guest."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import signal
import subprocess
import sys
import time


def pids(app):
    if sys.platform == "linux":
        owned = []
        for process in Path("/proc").iterdir():
            if not process.name.isdigit():
                continue
            try:
                running = (process / "exe").readlink()
                command = (process / "cmdline").read_bytes().split(b"\0")
                if running == app or (running.name.startswith("perl")
                                      and command[1:2] == [os.fsencode(app)]):
                    owned.append(int(process.name))
            except (FileNotFoundError, PermissionError, ProcessLookupError):
                continue
        return owned
    lines = subprocess.check_output(["ps", "-axo", "pid=,comm="], text=True).splitlines()
    app_path = str(app)
    owned = []
    for line in lines:
        if not line.strip():
            continue
        pid, exe = line.split(None, 1)
        if exe == app_path or exe.startswith(app_path + "/"):
            owned.append(int(pid))
    return owned


def stop(app):
    for pid in pids(app):
        try:
            os.kill(pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
    deadline = time.monotonic() + 8
    while pids(app):
        if time.monotonic() >= deadline:
            raise RuntimeError(f"Process survived cleanup: {app}")
        time.sleep(0.1)


def executable(path):
    if path.suffix != ".app":
        return path
    info = plistlib.loads((path / "Contents/Info.plist").read_bytes())
    return path / "Contents/MacOS" / info["CFBundleExecutable"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", type=Path, required=True)
    parser.add_argument("--harness", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--keys", required=True)
    parser.add_argument("--action", required=True)
    parser.add_argument("--probe-only", action="store_true")
    parser.add_argument("--trigger-command", help="Linux capture command when there is no hotkey")
    parser.add_argument("--resident-arg", action="append", default=[])
    parser.add_argument("--on-demand", action="store_true")
    parser.add_argument("--preview-title-suffix")
    parser.add_argument("--editor-title-suffix")
    parser.add_argument("--confirm")
    args = parser.parse_args()
    app, harness, output = (path.resolve() for path in (args.app, args.harness, args.output))
    mac = sys.platform == "darwin"
    if args.on_demand and not args.trigger_command:
        parser.error("--on-demand requires a capture command")
    if mac and (args.trigger_command or args.resident_arg):
        parser.error("Linux launch options are unavailable on macOS")
    if pids(app) or pids(harness):
        raise RuntimeError("App or observer already running; preserving existing processes")
    output.mkdir(parents=True, exist_ok=False)
    settings = output / "settings"
    settings.mkdir()
    (settings / "settings.txt").write_text("onboarded on\n")
    os.environ["ENQUADRE_SETTINGS_DIR"] = str(settings)
    environment = {"os": list(os.uname()), "hashes": {
        str(path): hashlib.sha256(executable(path).read_bytes()).hexdigest()
        for path in (app, harness)
    }}
    commands = {"display": ["system_profiler", "SPDisplaysDataType", "-json"]} if mac else {
        "display": ["xrandr"], "renderer": ["glxinfo", "-B"]}
    environment["host"] = {
        "image": os.environ["ImageOS"], "version": os.environ["ImageVersion"],
        "processors": os.cpu_count(),
        "cpu": (subprocess.check_output(["sysctl", "-n", "machdep.cpu.brand_string"], text=True).strip()
                if mac else next(line.split(":", 1)[1].strip() for line in
                    subprocess.check_output(["lscpu"], text=True).splitlines() if line.startswith("Model name:"))),
    }
    for name, command in commands.items():
        environment[name] = subprocess.check_output(command, text=True, timeout=30)
    if mac:
        environment["display_bounds"] = subprocess.check_output(
            ["swift", "-e", "import CoreGraphics; print(CGDisplayBounds(CGMainDisplayID()), CGDisplayPixelsWide(CGMainDisplayID()), CGDisplayPixelsHigh(CGMainDisplayID()))"],
            text=True, timeout=90).strip()
    if not mac:
        # llvmpipe reports free system memory as GPU memory. Keep the driver and device identity.
        environment["renderer"] = [line for line in environment["renderer"].splitlines()
                                   if line.startswith(("OpenGL ", "direct rendering:", "    Device:"))]
    (output / "environment.json").write_text(json.dumps(environment, indent=2) + "\n")

    def measure(name, mode, count, *options):
        receipt = output / f"{name}.jsonl"
        arguments = [mode, *map(str, options), "--out", str(receipt)]
        command = [str(executable(harness))]
        with (output / f"{name}-stderr.txt").open("w") as errors:
            try:
                process = subprocess.run(command + arguments, stderr=errors, timeout=600)
            finally:
                stop(harness)
        rows = [json.loads(line) for line in receipt.read_text().splitlines()]
        errors = [row["error"] for row in rows if "error" in row]
        if process.returncode or len(rows) != count or errors:
            raise RuntimeError(f"{name}: observer exited {process.returncode}, "
                               f"{len(rows)}/{count} rows, errors: {errors}")
        if mode == "pattern" and any(row.get("frozen", 0) is None or
                row.get("frozen", 0) <= 0 or row.get("closed") != "escape" for row in rows):
            raise RuntimeError(f"{name}: content or closure check failed")
        if mode == "pattern" and not mac and any(row.get("source_frame_ms") is None for row in rows):
            raise RuntimeError(f"{name}: missing frozen source frame")
        if mode == "editor" and any(row.get("closed") is not True for row in rows):
            raise RuntimeError(f"{name}: editor did not close")
        if mode == "mem" and any(row.get("processes", 0) <= 0 for row in rows):
            raise RuntimeError("App did not remain resident")
        return rows

    def start():
        if args.on_demand:
            return
        with (output / "app.log").open("a") as log:
            subprocess.Popen([str(executable(app)), *args.resident_arg], stdout=log, stderr=log)
        time.sleep(20)
        if not pids(app):
            raise RuntimeError("App did not start")

    identity = ["--app", app] if mac else ["--procs", app.name]
    trigger = ["--keys", args.keys]
    if args.trigger_command:
        trigger = ["--keys", "run", "--run", args.trigger_command]
    editor = [*identity, *trigger, "--action", args.action]
    for name in ("preview_title_suffix", "editor_title_suffix", "confirm"):
        if value := getattr(args, name):
            editor += ["--" + name.replace("_", "-"), value]
    capture = [*identity, *trigger]
    if not mac:
        capture += ["--gap", "2500", "--window", "2500"]
    # Shutter presents its main window even on Escape by default. Keep the fixture
    # visible for capture checks and enable the preview again for editor trials.
    shutter = app == Path("/usr/bin/shutter")
    preferences = Path.home() / ".shutter/settings.xml"

    def start_capture():
        if shutter:
            preferences.write_bytes(original.replace(b'present_after="1"', b'present_after="0"'))
        start()

    def start_editor():
        stop(app)
        if shutter:
            preferences.write_bytes(original)
        start()

    try:
        if mac:
            permission = measure("permissions", "check", 1)[0]
            if not all(permission.get(key) for key in ("accessibility", "screen_recording")):
                raise RuntimeError("MacBench needs Accessibility and Screen Recording permission")
        if shutter:
            start()
            stop(app)
            original = preferences.read_bytes()
            if original.count(b'present_after="1"') != 1:
                raise RuntimeError("Shutter did not initialize its preview setting")
        start_capture()
        if shutter:
            subprocess.Popen(["bash","-c",'for i in {1..9}; do scrot "trial/screen-$i.png"; sleep 1; done'])
        measure("capture-proof", "pattern", 1, *capture, "--runs", 1)
        if shutter:
            start_editor()
        measure("editor-proof", "editor", 1, *editor, "--runs", 1)
        stop(app)
        if not args.probe_only:
            start_capture()
            time.sleep(180)
            if not args.on_demand:
                measure("idle", "mem", 12, *identity, "--samples", 12, "--interval", 5)
            measure("capture", "pattern", 21, *capture, "--runs", 21)
            start_editor()
            measure("editor", "editor", 11, *editor, "--runs", 11)
        (output / "complete.txt").write_text("probe\n" if args.probe_only else "full\n")
    finally:
        stop(harness)
        stop(app)
        (output / "cleanup.txt").write_text("Owned app and observer processes stopped\n")


if __name__ == "__main__":
    def interrupted(signum, frame):
        raise InterruptedError(f"Interrupted by signal {signum}")
    signal.signal(signal.SIGTERM, interrupted)
    main()
