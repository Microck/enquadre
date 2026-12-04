"""Untimed X11 editor correctness check in the dedicated benchmark VM."""
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import time

from PIL import Image, ImageChops
from Xlib import display

base = Path(__file__).resolve().parent
out = base / sys.argv[1]
out.mkdir()
width, height = map(int, sys.argv[2:] or ["600", "400"])
env = dict(os.environ, DISPLAY=":0", XDG_SESSION_TYPE="x11",
           XAUTHORITY=str(Path.home() / ".Xauthority"),
           ENQUADRE_SETTINGS_DIR=str(out / "settings"))


def command(*args, **kwargs):
    return subprocess.run(args, env=env, check=True, capture_output=True, **kwargs).stdout


def windows(pid):
    found = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(pid)],
                           env=env, capture_output=True, text=True)
    return found.stdout.split()


pointer = dict(line.split("=", 1) for line in command("xdotool", "getmouselocation", "--shell").decode().splitlines())
focus = subprocess.run(["xdotool", "getactivewindow"], env=env, capture_output=True, text=True).stdout.strip()
with (out / "editor.log").open("w") as log, (out / "copy-report.bin").open("w+b") as report:
    env["ENQUADRE_REPORT_FD"] = str(report.fileno())
    editor = subprocess.Popen([base / "Enquadre", "--editor"], env=env, pass_fds=(report.fileno(),),
                              stdin=subprocess.PIPE, stdout=log, stderr=log)
    try:
        time.sleep(2)
        assert editor.poll() is None, "prepared editor exited"
        assert not windows(editor.pid), "prepared editor became visible before handoff"
        name = b"Workflow"
        editor.stdin.write(struct.pack("<iiqI", 300, 300, 0, len(name)) + name
                           + struct.pack("<II", width, height)
                           + bytes([80, 130, 180, 255]) * (width * height))
        editor.stdin.close()
        time.sleep(3)
        visible = windows(editor.pid)
        assert visible, "editor did not appear"
        window = visible[-1]
        command("xdotool", "windowactivate", "--sync", window)
        geometry = dict(line.split("=", 1) for line in command(
            "xdotool", "getwindowgeometry", "--shell", window).decode().splitlines())
        # xdotool double-counts Cinnamon's frame offset for this reparented window.
        connection = display.Display(env["DISPLAY"])
        client = connection.create_resource_object("window", int(window))
        origin = connection.screen().root.translate_coords(client, 0, 0)
        geometry.update(X=origin.x, Y=origin.y)
        connection.close()
        cx = int(geometry["X"]) + int(geometry["WIDTH"]) // 2
        cy = int(geometry["Y"]) + int(geometry["HEIGHT"]) // 2 + 25
        command("xdotool", "key", "u")
        command("xdotool", "mousemove", str(cx - 100), str(cy - 60), "mousedown", "1")
        for step in range(1, 21):
            command("xdotool", "mousemove", str(cx - 100 + step * 10), str(cy - 60 + step * 6))
            time.sleep(.02)
        command("xdotool", "mouseup", "1")
        time.sleep(.3)
        command("import", "-window", window, str(out / "editor.png"))
        screen = Image.open(out / "editor.png").convert("RGB")
        blue = sum(abs(r - 80) <= 1 and abs(g - 130) <= 1 and abs(b - 180) <= 1
                   for r, g, b in screen.getdata())
        assert blue > 10000, f"capture missing or color conversion incorrect: {blue}"
        # The selection toolbar is centered; its custom-color swatch opens the
        # gradient picker without changing the selected annotation's color.
        command("xdotool", "mousemove", str(int(geometry["X"]) + int(geometry["WIDTH"]) // 2 - 12),
                str(int(geometry["Y"]) + 122), "click", "1")
        time.sleep(.3)
        command("import", "-window", window, str(out / "picker.png"))
        picker = Image.open(out / "picker.png").convert("RGB")
        picker_changed = sum(max(pixel) > 8 for pixel in ImageChops.difference(screen, picker).getdata())
        assert picker_changed > 10000, f"color picker did not appear: {picker_changed}"
        command("xdotool", "key", "Escape")
        command("xdotool", "key", "ctrl+c")
        time.sleep(1)
        report.seek(0)
        assert report.read(1) == b"C", "no Copy report from editor"
        dimensions = struct.unpack("<II", report.read(8))
        image = Image.frombytes("RGBA", dimensions, report.read()).convert("RGB")
        image.save(out / "copied.png")
        assert image.size == (width, height), image.size
        marked = sum(r > 153 and r > b + 51 for r, g, b in image.getdata())
        assert marked > 100, f"rectangle absent from copied pixels: {marked}"
        command("xdotool", "key", "Escape")
        time.sleep(.2)
        command("xdotool", "key", "Escape")
        editor.wait(timeout=10)
        assert not windows(editor.pid), "editor stayed visible after Escape"
        (out / "DONE").write_text(json.dumps({"hidden_until_handoff": True,
            "copy_report_dimensions": image.size, "marked_pixels": marked,
            "visible_source_pixels": blue, "picker_changed_pixels": picker_changed,
            "closed": True}) + "\n")
    finally:
        if editor.poll() is None:
            editor.terminate()
            editor.wait(timeout=10)
        if focus:
            command("xdotool", "windowactivate", focus)
        command("xdotool", "mousemove", pointer["X"], pointer["Y"])
