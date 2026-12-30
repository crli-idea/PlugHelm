"""Ensure no fixed list, updater ID or mapping from display name to feed."""
import time
import ctypes as c, json, yaml, subprocess as sp, shutil, sys, hashlib, tempfile, secrets, os
from pathlib import Path
here = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(here.parents[1]/'test'))
from context import call
user = c.windll.user32
build = Path(sys.argv[1]).resolve()

def wait(predicate):
    end = time.monotonic()+8
    while time.monotonic()<end:
        if value := predicate():
            return value
        time.sleep(.04)
    raise AssertionError(predicate)

def find(owner, cls, title):
    h=0
    while h:=user.FindWindowExW(0,h,cls,title):
        pid=c.c_ulong()
        user.GetWindowThreadProcessId(h,c.byref(pid))
        if pid.value==owner and user.IsWindowVisible(h):
            return h

def field(h,index):
    text=c.create_unicode_buffer(512)
    user.SendMessageW(user.GetDlgItem(h,index),13,len(text),text)
    return text.value

def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
with tempfile.TemporaryDirectory(dir=build.parent) as d:
    root=Path(d).resolve()
    for n in ('plughelm.exe','plughelm-runtime.exe'):shutil.copy2(build/n,root)
    src=root/'demo.c'
    src.write_text('__declspec(dllexport) int plughelm_v1(unsigned op,void *arg,unsigned long long size){return 0;}')
    sp.run([os.environ.get('CC','gcc'),'-shared',src,'-o',root/'demo.dll'],check=True)
    policy={}
    names={}
    for i in range(13):
        folder=root/'plugins'/('unit'+str(i))/'app'
        folder.mkdir(parents=True)
        if i==0:
            spec=yaml.safe_load((here/'plugin.yml').read_bytes())
            dll=build/spec['entry']
        else:
            dll=root/'demo.dll'
            spec=dict(name="同名示例",version="1.0."+str(i),actions={},entry=dll.name,platform='windows',abi=1,mode="resident",metadata={'distribution.source':'github:sample/repo-'+str(i),'distribution.ed25519':secrets.token_hex(32)})
        uid='x.'+secrets.token_hex(8)
        spec['id']=uid
        if i==0:updater=uid
        names[uid]=spec
        file=folder/'plugin.yml'
        file.write_text(yaml.safe_dump(spec),encoding='utf8')
        shutil.copy2(dll,folder)
        policy[uid]=dict(manifest=sha(file),module=sha(dll),access=spec.get('access',[]))
    (root/'config.yml').write_text(json.dumps(dict(enabled=policy)))
    with sp.Popen([root/'plughelm.exe'],stdin=sp.PIPE,stdout=sp.PIPE) as proc:
        rows=json.loads(call(proc,1,1))
        assert len(rows)==13 and all(a['status']=='ready' for a in rows)
        pid=int(call(proc,2,2))
        call(proc,3,5,updater+'/settings')
        dlg=wait(lambda:find(pid,'#32770','安装与更新 · PlugHelm'))
        wait(lambda:user.IsWindowVisible(dlg))
        listing=user.GetDlgItem(dlg,10)
        assert user.SendMessageW(listing,0x1004,0,0)==13
        for i,uid in enumerate(sorted(names)):
            if i:user.SendMessageW(listing,0x100,0x28,0)
            wait(lambda:field(dlg,32)==uid and field(dlg,13)==names[uid]['metadata']['distribution.ed25519'])
            spec=names[uid]
            assert field(dlg,17)==spec['name']
            assert field(dlg,19)==spec['metadata']['distribution.source']
            assert field(dlg,13)==spec['metadata']['distribution.ed25519']
        call(proc,4,4)
        assert proc.wait(8)==0
        # Windows may briefly hold image mappings after the processes have exited.
        for name in ('plughelm-runtime.exe','plughelm.exe'):
            def released():
                try:
                    (root/name).unlink()
                    return True
                except PermissionError:
                    return False
            wait(released)
        print('PASS 13 randomized IDs including updater; 12 identical names; all selected sources and keys matched')
