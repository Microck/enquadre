#!/usr/bin/env python3
"""Check copy does not retile i3 clients. Requires Xvfb, i3, xterm, xdotool, xclip and xwd.

Run with a built Linux binary: python3 scripts/test-x11-i3.py target/release/Enquadre
"""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

binary = str(Path(sys.argv[1]).resolve())


def check_capture(hook=False, edit=False):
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
            return subprocess.check_output(command, env=env, timeout=10)

        try:
            server = start(["Xvfb", "-displayfd", "1", "-screen", "0", "1024x768x24", "-nolisten", "tcp"],
                           stdout=subprocess.PIPE)
            env["DISPLAY"] = ":" + server.stdout.readline().decode().strip()
            start(["i3", "-c", str(Path(directory, "i3config"))], stdout=subprocess.DEVNULL)
            time.sleep(1)
            assert b'"human_readable"' in output("i3-msg", "-t", "get_version")
            start(["xterm", "-title", "baseline"], stdout=subprocess.DEVNULL)
            time.sleep(1)
            window = output("xdotool", "search", "--name", "baseline").decode().splitlines()[0]

            def geometry():
                return output("xdotool", "getwindowgeometry", "--shell", window)

            before = geometry()
            with open(Path(directory, "trace"), "wb") as trace:
                capture = subprocess.Popen([binary, "--capture"], env=env, stdout=subprocess.DEVNULL, stderr=trace)
                processes.append(capture)
            deadline = time.monotonic() + 20
            while b"x11-selector-ready" not in Path(directory, "trace").read_bytes():
                assert capture.poll() is None and time.monotonic() < deadline, "capture screen did not open"
                time.sleep(0.05)
            time.sleep(2)
            subprocess.run(["xdotool", "mousemove", "100", "100", "mousedown", "1", "mousemove", "500", "400", "mouseup", "1"], env=env, check=True)
            time.sleep(1)
            during = geometry()
            subprocess.run(["xdotool", "key", "ctrl+e" if edit else ("ctrl+c" if hook else "Return")], env=env, check=True)
            time.sleep(3)
            after = geometry()
            assert before == during, "capture changed the tiled client geometry"
            if edit:
                editor = output("xdotool", "search", "--onlyvisible", "--name", "Enquadre").decode().splitlines()[0]
                subprocess.run(["xdotool", "windowactivate", "--sync", editor, "key", "2"], env=env, check=True)
                time.sleep(1)
                original = output("xwd", "-silent", "-id", editor)
                subprocess.run(["xdotool", "mousemove", "700", "350", "mousedown", "1", "mousemove", "800", "420", "mouseup", "1"], env=env, check=True)
                time.sleep(1)
                annotated = output("xwd", "-silent", "-id", editor)
                assert original != annotated, "drawing did not change the editor window"
            elif hook:
                assert before == after, "copy changed the tiled client geometry"
                assert output("xclip", "-selection", "clipboard", "-o").strip() == b"https://example.test/result"
            else:
                assert before == after, "copy changed the tiled client geometry"
                assert output("xclip", "-selection", "clipboard", "-t", "image/png", "-o").startswith(b"\x89PNG\r\n\x1a\n")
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


check_capture(False)
check_capture(True)
check_capture(edit=True)
print("X11 i3 capture geometry, clipboard and editor checks passed")
