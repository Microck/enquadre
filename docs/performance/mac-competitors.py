import contextlib
import importlib.util
import json
import os
from pathlib import Path
import plistlib
import re
import signal
import subprocess as sp
import sys
import time

base = Path(__file__).resolve().parent
label = 'dev.micr.enquadre.perf-competitors-20261204'
plist = Path.home() / 'Library/LaunchAgents' / (label + '.plist')
gui = f'gui/{os.getuid()}'
spec = importlib.util.spec_from_file_location('bench', Path.home() / 'bench-mac-2/run.py')
bench = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bench)


def physical_idle():
    report = sp.check_output(['/usr/sbin/ioreg', '-r', '-c', 'IOHIDSystem', '-d', '1'], timeout=3)
    return int(re.search(rb'"HIDIdleTime"\s*=\s*(\d+)', report)[1]) / 1e9


def editor(name, app, keys, action, count):
    if bench.measure(name, 'occupied', 1, '--app', str(app))[0]['visible']:
        raise RuntimeError(f'{app.name} has an open window')
    path = bench.out / f'{name}-editor.jsonl'
    options = []
    if name == 'shottr':
        options += ['--editor-min-width', '400', '--editor-min-height', '350', '--shottr-resize', 'yes']
    if name == 'shottr' and 'onboard' in bench.out.name:
        options += ['--onboard-shottr', 'yes']
    if name == 'cleanshot':
        action = 'cleanshot-annotate'
        options += ['--editor-min-width', '400', '--editor-min-height', '350']
    with sp.Popen([base/'editor-observer', 'editor', '--app', app,
                   '--keys', keys, '--action', action, '--close-key', ('esc' if name == 'enquadre' else 'ax-close'), '--runs', str(count), '--out', path, *options]) as opened:
        try:
            deadline = time.monotonic() + 180
            while opened.poll() is None:
                if time.monotonic() > deadline:
                    raise TimeoutError('editor arm timed out')
                if count == 1 and name == 'enquadre':
                    with (bench.out/'processes.log').open('a') as log:
                        lines = sp.check_output(['ps','-axo','pid=,ppid=,command='], text=True).splitlines()
                        print(time.monotonic(), *(line for line in lines if f'{app}/Contents/MacOS/Enquadre' in line and 'MacBench' not in line), file=log, sep=' | ')
                time.sleep(0.35)
        finally:
            bench.stop(bench.harness)
            if opened.poll() is None:
                opened.terminate()
    rows = [json.loads(line) for line in path.read_text().splitlines()]
    if len(rows) != count or any(not row.get('closed') for row in rows):
        raise RuntimeError(f'{name}: {len(rows)} rows; last row {rows[-1:]}; expected {count} completed')


def session(arm, count, attempt):
    bench.out = base / f'mac-editor-{arm}-{count}-{attempt}'
    bench.out.mkdir()
    if bench.pids(bench.harness):
        raise RuntimeError('signed harness is already in use')
    with contextlib.ExitStack() as cleanup:
        check = bench.measure('harness', 'check', 1)[0]
        if not (check['accessibility'] and check['screen_recording']):
            raise RuntimeError(f'signed harness permission check failed: {check}')
        pointer = bench.measure('harness', 'pointer', 1)[0]
        owner_pointer = pointer
        def restore_pointer():
            if physical_idle() > 2:
                bench.measure('harness', 'restore-pointer', 1, '--x', str(owner_pointer['x']), '--y', str(owner_pointer['y']))
        cleanup.callback(restore_pointer)
        if arm == 'enquadre':
            bundle = base / 'Enquadre.app'
            settings = bench.out / 'settings'
            home = bench.out / 'home'
            home.mkdir()
            settings.mkdir()
            (settings / 'settings.txt').write_text('onboarded on\ncheck-updates off\nhotkey control+alt+shift+Digit9\n')
            cleanup.callback(bench.stop, bundle)
            bench.run('open', '-n', '-g', '--env', f'HOME={home}', '--env', f'ENQUADRE_TRACE={int(count == 1)}', '--env', f'ENQUADRE_SETTINGS_DIR={settings}',
                      '--stderr', str(bench.out/'enquadre-stderr.log'), bundle)
            time.sleep(3)
            if not bench.pids(bundle):
                raise RuntimeError('isolated Enquadre did not start')
            editor(arm, bundle, 'ctrl+alt+shift+9', 'tab,tab,tab,space', count)
        else:
            _, app, keys, action = next(row for row in bench.tools if row[0] == arm)
            if not bench.pids(app):
                cleanup.callback(bench.stop, app)
                bench.run('open', '-gj', app)
                time.sleep(3)
            editor(arm, app, keys, action, count)


if sys.argv[1] == 'session':
    def interrupted(*_):
        raise InterruptedError('launchd stopped the session')
    signal.signal(signal.SIGTERM, interrupted)
    try:
        session(sys.argv[2], int(sys.argv[3]), sys.argv[4])
    except (OSError, ValueError, RuntimeError, sp.SubprocessError) as exc:
        print(f'FAILED: {exc}', flush=True)
        raise
    else:
        print('DONE', flush=True)
else:
    with plist.open('xb') as f:
        plistlib.dump(dict(Label=label, LimitLoadToSessionType='Aqua', RunAtLoad=True,
                           ProgramArguments=['/usr/bin/caffeinate', '-di', '/usr/bin/python3', __file__, 'session', *sys.argv[1:]],
                           StandardOutPath=str(base/'mac-editor.log'), StandardErrorPath=str(base/'mac-editor.log')), f)
    try:
        sp.run(['/bin/launchctl', 'bootstrap', gui, plist], check=True)
    except BaseException:
        plist.unlink()
        raise
