import os, subprocess, struct, time, json
from pathlib import Path
base=Path.home()/'enquadre-perf-20261204'
base.mkdir(exist_ok=True)
env=dict(os.environ,LD_PRELOAD=str(base/'allocator-profile.so'),DISPLAY=':0',XDG_SESSION_TYPE='x11',ENQUADRE_SETTINGS_DIR=str(base/'settings'))
binary=base/'Enquadre'
with (base/'memory-editor.log').open('w') as log:
    p=subprocess.Popen([binary,'--editor'],stdin=subprocess.PIPE,stdout=log,stderr=log,env=env)
    try:
        name=b'Capture'
        p.stdin.write(struct.pack('<iiqI',300,300,0,len(name))+name+struct.pack('<II',600,400)+bytes([80,130,180,255])*(600*400))
        p.stdin.close()
        time.sleep(5)
        content=Path(f'/proc/{p.pid}/smaps').read_text()
        (base/'editor-smaps.txt').write_text(content)
        sums={}
        key=''
        for line in content.splitlines():
            if '-' in line.split()[0]:
                fields=line.split(maxsplit=5)
                key=fields[5] if len(fields)>5 else '[anonymous]'
            elif line.startswith(('Private_Dirty:','Private_Clean:')):
                sums[key]=sums.get(key,0)+int(line.split()[1])
        print(json.dumps(sorted(sums.items(),key=lambda x:-x[1])[:20]))
    finally:
        p.terminate()
        p.wait(timeout=10)