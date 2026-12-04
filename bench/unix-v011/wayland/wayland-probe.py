import json
import os
from pathlib import Path
import subprocess as sp
import sys
import time

# The compositor refreshes at 60 Hz. Change a grayscale patch without repeating
# any value for several refreshes so a frozen frame is distinguishable from a live one.
GRAY = 160
LEVELS = (64, 88, 112, 136, 184, 208, 232)

def fixture():
    import gi
    gi.require_version('Gtk', '3.0')
    from gi.repository import GLib, Gtk

    window = Gtk.Window(title='Enquadre Wayland fixture')
    area = Gtk.DrawingArea()
    window.add(area)
    frame = 0

    def draw(_widget, context):
        context.set_source_rgb(*([GRAY / 255] * 3))
        context.paint()
        context.set_source_rgb(*([LEVELS[frame % len(LEVELS)] / 255] * 3))
        context.rectangle(32, 32, 48, 48)
        context.fill()

    def tick():
        nonlocal frame
        frame += 1
        area.queue_draw()
        return True

    area.connect('draw', draw)
    GLib.timeout_add(37, tick)
    window.fullscreen()
    window.show_all()
    Gtk.main()

def sample():
    before = time.monotonic()
    data = sp.check_output(['grim', '-g', '0,0 128x96', '-t', 'ppm', '-'], timeout=3)
    after = time.monotonic()
    magic, size, maximum, pixels = data.split(b'\n', 3)
    if (magic, size, maximum, len(pixels)) != (b'P6', b'128 96', b'255', 128 * 96 * 3):
        raise RuntimeError('unexpected screencopy format')
    return before, after, pixels[(20 * 128 + 20) * 3], pixels[(48 * 128 + 48) * 3]

def wait_for_live():
    deadline = time.monotonic() + 3
    seen = set()
    while time.monotonic() < deadline:
        _, _, still, patch = sample()
        if abs(still - GRAY) <= 1:
            if any(abs(patch - level) <= 1 for level in LEVELS):
                seen.add(patch)
            if len(seen) >= 3:
                return sorted(seen)
        else:
            seen.clear()
    raise RuntimeError(f'live pattern calibration failed: {still=}, {patch=}, {seen=}')

def run(binary, index):
    live = wait_for_live()
    last_live = start = time.monotonic()
    capture = sp.Popen([binary, '--capture'])
    try:
        first = None
        while time.monotonic() - start < 3:
            if capture.poll() is not None:
                raise RuntimeError(f'capture exited early with {capture.returncode}')
            before, after, still, patch = sample()
            if abs(still - 104) <= 1 and any(abs(patch - level * 166 // 255) <= 1 for level in LEVELS):
                if first is None or first[2] != patch:
                    first = (before, after, patch)
                if after - first[1] >= 0.18:
                    break
            else:
                first = None
                if abs(still - GRAY) <= 1:
                    last_live = before
        else:
            raise RuntimeError(f'no frozen pattern: {still=}, {patch=}')
        sp.run(['wtype', '-s', '250', '-k', 'Escape', '-s', '100'], check=True, timeout=3)
        if capture.wait(timeout=5):
            raise RuntimeError('capture failed on close')
        after_close = wait_for_live()
        return {'run': index, 'last_live_ms': round((last_live - start) * 1000, 1),
                'first_frozen_seen_ms': round((first[1] - start) * 1000, 1),
                'first_frozen_probe_ms': round((first[1] - first[0]) * 1000, 1),
                'pixel': first[2], 'live_before': live, 'live_after': after_close, 'closed': True}
    finally:
        if capture.poll() is None:
            capture.terminate()
            capture.wait(timeout=5)

if sys.argv[1:] == ['fixture']:
    fixture()
else:
    binary, count, idle = sys.argv[1:]
    if os.environ.get('DISPLAY') or not os.environ.get('WAYLAND_DISPLAY'):
        raise SystemExit('requires native Wayland with no X11 fallback')
    wait_for_live()
    time.sleep(int(idle))
    for i in range(int(count)):
        print(json.dumps(run(binary, i)), flush=True)
        time.sleep(1.5)
