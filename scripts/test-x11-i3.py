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


def check_capture(hook=False, edit=False, two_screens=False, cancel=False):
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
            deadline = time.monotonic() + 20
            while b"x11-selector-ready" not in Path(directory, "trace").read_bytes():
                assert capture.poll() is None and time.monotonic() < deadline, "capture screen did not open"
                time.sleep(0.05)
            time.sleep(2)
            subprocess.run(["xdotool", "mousemove", "100", "100", "mousedown", "1", "mousemove", "500", "400", "mouseup", "1"], env=env, check=True)
            time.sleep(1)
            during = geometry()
            if edit:
                assert b"editor-capture-prepared" in Path(directory, "trace").read_bytes(), "editor capture was not prepared before reveal"
            if edit:
                assert "ConfigureNotify" not in event_path.read_text(), "capture transiently resized the tiled client"
            subprocess.run(["xdotool", "key", "Escape" if cancel else ("ctrl+e" if edit else ("ctrl+c" if hook else "Return"))], env=env, check=True)
            time.sleep(3)
            after = geometry()
            if not edit:
                assert "ConfigureNotify" not in event_path.read_text(), "capture transiently resized the tiled client"
            assert before == during, "capture changed the tiled client geometry"
            if cancel:
                assert before == after, "cancel changed the tiled client geometry"
            elif edit:
                editor = output("xdotool", "search", "--onlyvisible", "--name", "Enquadre").decode().splitlines()[0]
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
check_capture(cancel=True)
check_capture(edit=True)
check_capture(edit=True, two_screens=True)
print("X11 i3 capture geometry, clipboard and editor checks passed")
