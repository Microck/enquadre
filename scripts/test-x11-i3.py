#!/usr/bin/env python3
"""Check copy does not retile i3 clients. Requires Xvfb, i3, xterm, xdotool, xclip, xwd, xwininfo, xev and stdbuf.

Run with a built Linux binary: python3 scripts/test-x11-i3.py target/release/Enquadre
"""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

binary = str(Path(sys.argv[1]).resolve())


def check_capture(key, two_screens=False):
    edit = key == "ctrl+e"
    hook = key == "ctrl+c"
    with tempfile.TemporaryDirectory() as directory:
        env = os.environ.copy()
        env.update(HOME=directory, XDG_CONFIG_HOME=directory, XDG_RUNTIME_DIR=directory,
                   XDG_SESSION_TYPE="x11", ENQUADRE_SETTINGS_DIR=directory, ENQUADRE_TRACE="1")
        for name in ("WAYLAND_DISPLAY", "I3SOCK", "DBUS_SESSION_BUS_ADDRESS"):
            env.pop(name, None)
        Path(directory, "i3config").write_text("font pango:monospace 10\n")
        Path(directory, "settings.txt").write_text(
            "notifications off\nsound off\ncheck-updates off\n"
            + ("after echo https://example.test/result\n" if hook else "")
        )
        processes = []

        def start(command, **kwargs):
            process = subprocess.Popen(command, env=env, stderr=subprocess.DEVNULL, **kwargs)
            processes.append(process)
            return process

        def output(*command):
            return subprocess.check_output(command, env=env, stderr=subprocess.DEVNULL, timeout=10)

        try:
            screens = ["-screen", "0", "1024x768x24"]
            if two_screens:
                screens += ["-screen", "1", "1024x768x24"]
            server = start(["Xvfb", "-displayfd", "1", *screens, "-nolisten", "tcp"], stdout=subprocess.PIPE)
            env["DISPLAY"] = ":" + server.stdout.readline().decode().strip() + (".1" if two_screens else "")
            start(["i3", "-c", str(Path(directory, "i3config"))], stdout=subprocess.DEVNULL)
            time.sleep(1)
            assert b'"human_readable"' in output("i3-msg", "-t", "get_version")
            start(["xterm", "-title", "baseline"], stdout=subprocess.DEVNULL)
            time.sleep(1)
            window = output("xdotool", "search", "--name", "baseline").decode().splitlines()[0]

            def geometry():
                return output("xdotool", "getwindowgeometry", "--shell", window)

            before = geometry()
            event_path = Path(directory, "events")
            with event_path.open("wb") as events:
                observer = start(["stdbuf", "-oL", "xev", "-id", window, "-event", "structure"], stdout=events)
            time.sleep(0.3)
            assert observer.poll() is None, "event observer failed to start"
            with open(Path(directory, "trace"), "wb") as trace:
                capture = subprocess.Popen([binary, "--capture"], env=env, stdout=subprocess.DEVNULL, stderr=trace)
                processes.append(capture)

            def wait_for(stage):
                deadline = time.monotonic() + 20
                while stage not in Path(directory, "trace").read_bytes():
                    if stage == b"editor-capture-prepared":
                        check_layout()
                    assert time.monotonic() < deadline, f"timed out waiting for {stage!r}"
                    time.sleep(0.05)

            def check_layout():
                assert observer.poll() is None, "lost the X11 event observer"
                assert "ConfigureNotify" not in event_path.read_text(), "capture reconfigured the tiled client"
                assert geometry() == before, "capture changed the tiled client geometry"

            wait_for(b"x11-selector-ready")
            output("xdotool", "mousemove", "100", "100", "mousedown", "1",
                   "mousemove", "500", "400", "mouseup", "1")
            wait_for(b"editor-capture-prepared")
            check_layout()
            output("xdotool", "key", key)
            wait_for(b"overlay-closed")
            if key == "Escape":
                capture.wait(timeout=5)
            elif edit:
                wait_for(b"editor-window-open")
                editor = output("xdotool", "search", "--sync", "--onlyvisible", "--name", "Enquadre").decode().splitlines()[0]
                root = output("xwininfo", "-root").decode().split("Window id:")[1].split()[0]
                info = output("xwininfo", "-id", editor, "-tree").decode()
                assert int(info.split("Root window id:")[1].split()[0], 16) == int(root, 16), "editor opened on wrong X screen"
                assert output("xdotool", "getwindowfocus").decode().strip() == editor, "editor lacks natural focus"
                if two_screens:
                    return
                subprocess.run(["xdotool", "key", "2"], env=env, check=True)
                time.sleep(1)
                original = output("xwd", "-silent", "-id", editor)
                subprocess.run(["xdotool", "mousemove", "700", "350", "mousedown", "1", "mousemove", "800", "420", "mouseup", "1"], env=env, check=True)
                time.sleep(1)
                annotated = output("xwd", "-silent", "-id", editor)
                assert original != annotated, "drawing did not change the editor window"
            else:
                target = "UTF8_STRING" if hook else "image/png"
                expected = b"https://example.test/result" if hook else b"\x89PNG\r\n\x1a\n"
                deadline = time.monotonic() + 5
                while True:
                    try:
                        data = output("xclip", "-selection", "clipboard", "-t", target, "-o")
                        assert data.startswith(expected), "unexpected clipboard data"
                        break
                    except subprocess.CalledProcessError:
                        if time.monotonic() >= deadline:
                            raise
                        time.sleep(0.05)
            if not edit:
                check_layout()
        finally:
            for process in reversed(processes):
                if process.poll() is None:
                    process.terminate()
            for process in reversed(processes):
                try:
                    process.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()


check_capture("Return")
check_capture("ctrl+c")
check_capture("Escape")
check_capture("ctrl+e")
check_capture("ctrl+e", two_screens=True)
print("X11 i3 capture geometry, clipboard and editor checks passed")
