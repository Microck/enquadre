"""Untimed capture, annotation and external-clipboard check on the benchmark VM."""
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import time

from PIL import Image

base = Path(__file__).resolve().parent
out = base / sys.argv[1]
out.mkdir()
settings = out / "settings"
settings.mkdir()
(settings / "settings.txt").write_text("onboarded on\ncheck-updates off\n")
env = dict(os.environ, DISPLAY=":0", XDG_SESSION_TYPE="x11",
           XAUTHORITY=str(Path.home() / ".Xauthority"),
           ENQUADRE_SETTINGS_DIR=str(settings))


def run(*args, **kwargs):
    return subprocess.run(args, env=env, check=True, capture_output=True,
                          timeout=15, **kwargs).stdout


def geometry(window):
    return dict(line.split("=", 1) for line in run(
        "xdotool", "getwindowgeometry", "--shell", window).decode().splitlines())


def drag(x, y, width, height):
    run("xdotool", "mousemove", str(x), str(y), "mousedown", "1")
    for step in range(1, 21):
        run("xdotool", "mousemove", str(x + width * step // 20), str(y + height * step // 20))
        time.sleep(.02)
    run("xdotool", "mouseup", "1")


assert subprocess.run(["pgrep", "-x", "Enquadre"], capture_output=True).returncode == 1
pointer = dict(line.split("=", 1) for line in run("xdotool", "getmouselocation", "--shell").decode().splitlines())
focus = subprocess.run(["xdotool", "getactivewindow"], env=env, capture_output=True, text=True).stdout.strip()
with (out / "tray.log").open("w") as log:
    tray = subprocess.Popen([base / "Enquadre"], env=env, stdout=log, stderr=log)
    fixture = subprocess.Popen(["xmessage", "-title", "WorkflowFixture", "-buttons", "",
        "-geometry", "900x650+200+200", "-bg", "#5082b4", "-file", "/dev/null"], env=env)
    editor_pid = None
    try:
        time.sleep(3)
        fixture_window = run("xdotool", "search", "--onlyvisible", "--name", "^WorkflowFixture$").decode().split()[-1]
        bounds = geometry(fixture_window)
        run("xdotool", "windowactivate", "--sync", fixture_window)
        run("xdotool", "key", "ctrl+shift+F9")
        time.sleep(1)
        drag(int(bounds["X"]) + 100, int(bounds["Y"]) + 100, 600, 400)
        run("xdotool", "key", "shift+Tab", "Return")
        time.sleep(3)
        for proc in Path("/proc").glob("[0-9]*"):
            try:
                args = (proc / "cmdline").read_bytes().split(b"\0")
                if args[:2] == [os.fsencode(base / "Enquadre"), b"--editor"]:
                    editor_pid = proc.name
            except FileNotFoundError:
                pass
        assert editor_pid, "capture did not open an editor"
        window = run("xdotool", "search", "--onlyvisible", "--pid", editor_pid).decode().split()[-1]
        run("xdotool", "windowactivate", "--sync", window)
        bounds = geometry(window)
        cx = int(bounds["X"]) + int(bounds["WIDTH"]) // 2
        cy = int(bounds["Y"]) + int(bounds["HEIGHT"]) // 2 + 25
        run("xdotool", "key", "u")
        drag(cx - 100, cy - 60, 200, 120)
        run("xdotool", "key", "ctrl+c")
        time.sleep(1)
        png = run("xclip", "-selection", "clipboard", "-o", "-t", "image/png")
        (out / "copied.png").write_bytes(png)
        image = Image.open(io.BytesIO(png)).convert("RGB")
        assert image.size == (600, 400), image.size
        marked = sum(r > 153 and r > b + 51 for r, g, b in image.getdata())
        blue = sum(abs(r - 80) < 3 and abs(g - 130) < 3 and abs(b - 180) < 3 for r, g, b in image.getdata())
        assert marked > 100 and blue > 180000, (marked, blue)
        run("xdotool", "key", "Escape", "Escape")
        time.sleep(1)
        assert not Path(f"/proc/{editor_pid}").exists(), "editor stayed alive"
        assert tray.poll() is None, "resident tray exited"
        assert run("xclip", "-selection", "clipboard", "-o", "-t", "image/png") == png
        (out / "DONE").write_text(json.dumps({"capture_edit_copy": True,
            "dimensions": image.size, "marked_pixels": marked, "fixture_pixels": blue,
            "clipboard_survives_editor": True, "tray_survives_editor": True}) + "\n")
    finally:
        if editor_pid and Path(f"/proc/{editor_pid}").exists():
            os.kill(int(editor_pid), 15)
        for child in (fixture, tray):
            if child.poll() is None:
                child.terminate()
            child.wait(timeout=10)
        if focus:
            run("xdotool", "windowactivate", focus)
        run("xdotool", "mousemove", pointer["X"], pointer["Y"])
