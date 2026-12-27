#!/usr/bin/env python3
"""Check copy does not retile i3 clients. Requires Xvfb, i3, xterm, xdotool, xclip, xwininfo, xev and stdbuf.

Run with a built Linux binary: python3 scripts/test-x11-i3.py target/release/Enquadre
"""
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time

if not __debug__:
    sys.exit("Run this regression test without Python optimization so assertions are active.")

binary = str(Path(sys.argv[1]).resolve())


def check_capture(key, two_screens=False, grabbed=False):
    edit = key == "ctrl+e"
    hook = key == "ctrl+c"
    with tempfile.TemporaryDirectory() as directory:
        env = dict(PATH=os.environ["PATH"], HOME=directory, XDG_CONFIG_HOME=directory,
                   XDG_RUNTIME_DIR=directory, XDG_SESSION_TYPE="x11",
                   ENQUADRE_SETTINGS_DIR=directory, ENQUADRE_TRACE="1")
        Path(directory, "i3config").write_text("font pango:monospace 10\nbindsym Print nop\n")
        Path(directory, "settings.txt").write_text(
            f"folder {directory}\nask-save off\nnotifications off\nsound off\ncheck-updates off\n"
            + ("after echo https://example.test/result\n" if hook else "")
        )
        processes = []

        def start(command, stderr=subprocess.DEVNULL, **kwargs):
            process = subprocess.Popen(command, env=env, stderr=stderr, start_new_session=True, **kwargs)
            processes.append(process)
            return process

        def output(*command):
            return subprocess.check_output(command, env=env, stderr=subprocess.DEVNULL, timeout=10)

        def save_image():
            output("xdotool", "key", "ctrl+s")
            deadline = time.monotonic() + 10
            while time.monotonic() < deadline:
                for path in Path(directory).glob("*.png"):
                    image = path.read_bytes()
                    # The file becomes visible before the encoder writes the final PNG chunk.
                    if image.endswith(b"IEND\xae\x42\x60\x82"):
                        path.unlink()
                        return image
                time.sleep(0.05)
            raise AssertionError("editor did not save a complete PNG")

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
            window = output("xdotool", "search", "--sync", "--onlyvisible", "--name", "^baseline$").decode().splitlines()[0]

            def geometry():
                return output("xdotool", "getwindowgeometry", "--shell", window)

            before = geometry()
            event_path = Path(directory, "events")
            with event_path.open("wb") as events:
                observer = start(["stdbuf", "-oL", "xev", "-id", window, "-event", "structure"], stdout=events)
            time.sleep(0.3)
            assert observer.poll() is None, "event observer failed to start"
            if grabbed:
                # Hold the pointer in xterm and the keyboard in i3 across capture startup.
                output("xdotool", "mousemove", "100", "100", "mousedown", "1", "keydown", "Print")
            with open(Path(directory, "trace"), "wb") as trace:
                capture = start([binary, "--capture"], stdout=subprocess.DEVNULL, stderr=trace)

            def wait_for(stage):
                deadline = time.monotonic() + 20
                while stage not in Path(directory, "trace").read_bytes():
                    if stage == b"editor-capture-prepared":
                        check_layout()
                    if time.monotonic() >= deadline:
                        raise AssertionError(f"missing {stage!r}: {Path(directory, 'trace').read_text(errors='replace')}")
                    time.sleep(0.05)

            def check_layout():
                assert observer.poll() is None, "lost the X11 event observer"
                assert "ConfigureNotify" not in event_path.read_text(), "capture reconfigured the tiled client"
                assert geometry() == before, "capture changed the tiled client geometry"

            if grabbed:
                wait_for(b"x11-frozen-pixmap")
                output("xdotool", "keyup", "Print")
                wait_for(b"x11-waiting-for-pointer")
                output("xdotool", "mouseup", "1")
            wait_for(b"x11-selector-ready")
            if grabbed:
                assert output("xdotool", "getwindowfocus", "-f").decode().strip() == window, "lost focus after grab"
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
                original = save_image()
                output("xdotool", "key", "2", "mousemove", "700", "350", "mousedown", "1",
                       "mousemove", "800", "420", "mouseup", "1")
                assert save_image() != original, "pen stroke missing from exported image"
            else:
                target = "UTF8_STRING" if hook else "image/png"
                expected = b"https://example.test/result" if hook else b"\x89PNG\r\n\x1a\n"
                deadline = time.monotonic() + 5
                while True:
                    try:
                        content = output("xclip", "-selection", "clipboard", "-t", target, "-o")
                        assert content.startswith(expected), "unexpected clipboard data"
                        break
                    except subprocess.CalledProcessError:
                        if time.monotonic() >= deadline:
                            raise
                        time.sleep(0.05)
            if not edit:
                check_layout()
        finally:
            for process in reversed(processes):
                # The capture parent exits while its editor is still running.
                try:
                    os.killpg(process.pid, signal.SIGTERM)
                except ProcessLookupError:
                    pass
            for process in reversed(processes):
                try:
                    process.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()


check_capture("Return", grabbed=True)
check_capture("Return")
check_capture("ctrl+c")
check_capture("Escape")
check_capture("ctrl+e")
check_capture("ctrl+e", two_screens=True)
print("X11 i3 capture geometry, clipboard and editor checks passed")
