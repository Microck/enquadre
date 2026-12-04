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
label = 'dev.micr.enquadre.perf-20261204-editor'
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
    with sp.Popen([Path(os.environ.get('BENCH_OBSERVER', str(Path.home()/'enquadre-bench-20261204.gM41mL/mac-bench-direct'))), 'editor', '--app', app,
                   '--keys', keys, '--action', action, '--close-key', ('esc' if name in ('enquadre', 'shottr') else 'cmd+w'), '--runs', str(count), '--out', path, *(['--snapshot', str(bench.out/'editor.png')] if 'BENCH_OBSERVER' in os.environ else [])]) as opened:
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
        if arm in ('enquadre', 'enquadre-capture', 'enquadre-full'):
            bundle = base / 'Enquadre.app'
            settings = bench.out / 'settings'
            home = bench.out / 'home'
            home.mkdir()
            settings.mkdir()
            (settings / 'settings.txt').write_text('onboarded on\ncheck-updates off\nhotkey control+alt+shift+Digit9\n')
            cleanup.callback(bench.stop, bundle)
            env = dict(os.environ, ENQUADRE_TRACE=str(int(count == 1)), ENQUADRE_SETTINGS_DIR=str(settings))
            with (bench.out/'enquadre-stderr.log').open('w') as log:
                resident = sp.Popen([bundle/'Contents/MacOS/Enquadre'], env=env, stdout=log, stderr=log)
            cleanup.callback(resident.wait, timeout=10)
            cleanup.callback(bench.stop, bundle)
            time.sleep(3)
            if not bench.pids(bundle):
                raise RuntimeError('isolated Enquadre did not start')
            if arm in ('enquadre-capture', 'enquadre-full'):
                time.sleep(180)
                bench.measure('enquadre', 'mem', 12, '--app', bundle)
                rows = bench.measure('enquadre', 'pattern', 21, '--app', bundle,
                                     '--keys', 'ctrl+alt+shift+9', '--runs', '21')
                if any(row['frozen'] is None or row['closed'] == 'still-open' for row in rows):
                    raise RuntimeError('incomplete frozen-frame capture')
                if arm == 'enquadre-full':
                    editor('enquadre', bundle, 'ctrl+alt+shift+9', 'tab,tab,tab,space', 11)
            else:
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
    finally:
        plist.unlink(missing_ok=True)
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        sp.run(['/bin/launchctl', 'bootout', f'{gui}/{label}'], stdout=sp.DEVNULL, stderr=sp.DEVNULL)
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
