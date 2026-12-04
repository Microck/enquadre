"""Native Wayland editor workflow proof on a disposable headless Sway desktop."""
import json
import os
from pathlib import Path
import struct
import subprocess as sp
import sys
import time

from PIL import Image

binary, destination = sys.argv[1:]
out = Path(destination)
out.mkdir()
assert not os.environ.get("DISPLAY") and os.environ.get("WAYLAND_DISPLAY")
env = dict(os.environ, ENQUADRE_SETTINGS_DIR=str(out / "settings"))


def command(*args):
    return sp.check_output(args, env=env, timeout=10)


def window_for(pid):
    pending = [json.loads(command("swaymsg", "-rt", "get_tree"))]
    while pending:
        node = pending.pop()
        if node.get("pid") == pid:
            return node
        pending.extend(node.get("nodes", []) + node.get("floating_nodes", []))


def sway(instruction):
    replies = json.loads(command("swaymsg", "-r", instruction))
    assert all(reply.get("success") for reply in replies), replies


with (out / "editor.log").open("w") as log, (out / "copy-report.bin").open("w+b") as report:
    env["ENQUADRE_REPORT_FD"] = str(report.fileno())
    editor = sp.Popen([binary, "--editor"], env=env, pass_fds=(report.fileno(),),
                      stdin=sp.PIPE, stdout=log, stderr=log)
    try:
        time.sleep(2)
        assert editor.poll() is None, "editor exited before handoff"
        assert window_for(editor.pid) is None, "editor visible before handoff"
        title = b"Wayland workflow"
        editor.stdin.write(struct.pack("<iiqI", 300, 300, 0, len(title)) + title
                           + struct.pack("<II", 600, 400)
                           + bytes([80, 130, 180, 255]) * (600 * 400))
        editor.stdin.close()
        deadline = time.monotonic() + 10
        window = None
        while time.monotonic() < deadline:
            assert editor.poll() is None, "editor exited before mapping"
            window = window_for(editor.pid)
            if window:
                break
            time.sleep(.02)
        assert window, "no native Wayland editor"
        assert window.get("shell") == "xdg_shell", window
        (out / "before-resize.json").write_text(json.dumps(window))
        sway(f"[con_id={window['id']}] floating enable")
        time.sleep(.2)
        sway(f"[con_id={window['id']}] resize set width 1000 px height 700 px")
        sway(f"[con_id={window['id']}] move position center, focus")
        time.sleep(3)
        window = window_for(editor.pid)
        (out / "after-resize.json").write_text(json.dumps(window))
        rect = window["rect"]
        cx = rect["x"] + rect["width"] // 2
        cy = rect["y"] + rect["height"] // 2 + 25
        command("wtype", "-s", "100", "-k", "u", "-s", "100")
        command(str(Path(binary).parent / "wayland-pointer"), str(cx - 100), str(cy - 60),
                str(cx + 100), str(cy + 60), "1920", "1080")
        time.sleep(.3)
        command("grim", str(out / "editor.png"))
        screen = Image.open(out / "editor.png").convert("RGB")
        blue = sum(abs(r - 80) <= 1 and abs(g - 130) <= 1 and abs(b - 180) <= 1
                   for r, g, b in screen.getdata())
        assert blue > 10000, f"capture missing or color conversion incorrect: {blue}"
        command("wtype", "-s", "100", "-M", "ctrl", "-k", "c", "-m", "ctrl", "-s", "100")
        time.sleep(1)
        report.seek(0)
        assert report.read(1) == b"C", "no Copy report"
        dimensions = struct.unpack("<II", report.read(8))
        image = Image.frombytes("RGBA", dimensions, report.read()).convert("RGB")
        image.save(out / "copied.png")
        assert image.size == (600, 400), image.size
        marked = sum(r > 153 and r > b + 51 for r, g, b in image.getdata())
        assert marked > 100, f"annotation missing: {marked}"
        command("wtype", "-s", "100", "-k", "Escape", "-s", "200", "-k", "Escape", "-s", "100")
        editor.wait(timeout=10)
        assert editor.returncode == 0 and window_for(editor.pid) is None
        (out / "DONE").write_text(json.dumps({"native_shell": "xdg_shell",
            "hidden_until_handoff": True, "visible_source_pixels": blue,
            "copy_dimensions": image.size, "marked_pixels": marked, "closed": True}) + "\n")
    finally:
        if editor.poll() is None:
            editor.terminate()
            editor.wait(timeout=10)
