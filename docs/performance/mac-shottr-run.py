import json, plistlib, subprocess as sp
from pathlib import Path
base=Path.home()/'enquadre-perf-20261204'
domain='cc.ffitch.shottr'
before=plistlib.loads(sp.check_output(['defaults','export',domain,'-']))
saved=base/'shottr-before.plist'
saved.write_bytes(plistlib.dumps(before))
try:
    sp.run(['/usr/bin/python3',str(base/'mac-competitors.py'),'session','shottr','1','onboard-2'])
    setup=[json.loads(line) for line in (base/'mac-editor-shottr-1-onboard-2/shottr-editor.jsonl').read_text().splitlines()]
    assert setup == [{'error':'untimed Shottr setup'}], setup
    sp.run(['/usr/bin/python3',str(base/'mac-competitors.py'),'session','shottr','11','visible-2'],check=True)
finally:
    after=plistlib.loads(sp.check_output(['defaults','export',domain,'-']))
    sp.run(['defaults','import',domain,str(saved)],check=True)
    for key in after.keys()-before.keys():
        sp.run(['defaults','delete',domain,key],check=True)
    restored=plistlib.loads(sp.check_output(['defaults','export',domain,'-']))
    assert restored==before, 'Shottr preferences did not restore exactly'
    (base/'shottr-preferences-restored.txt').write_text('All preference values restored exactly.\n')