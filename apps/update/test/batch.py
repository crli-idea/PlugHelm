"""Exercise all three batch buttons and inspect versions after in-session changes."""
from check import APP, HERE, call, digest, wait, u
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from pathlib import Path
import ctypes as c
import hashlib, json, os, shutil, subprocess as sp, sys, tempfile, zipfile, yaml


def exercise(root, build):
    for name in ('plughelm.exe', 'plughelm-runtime.exe'):
        shutil.copy2(build/name, root)
    home = root/'plugins/manager/app'
    home.mkdir(parents=True)
    module = 'plughelm_update.dll'
    shutil.copy2(build/module, home)
    spec = yaml.safe_load((HERE/'plugin.yml').read_bytes())
    spec.pop('metadata')
    (home/'plugin.yml').write_text(json.dumps(spec))
    feed = root/'packages'
    feed.mkdir()
    src = root/'sample.c'
    src.write_text('__declspec(dllexport) int plughelm_v1(unsigned op,void *p,unsigned long long n){return 0;}')
    sp.run([os.environ.get('CC','gcc'),'-shared',src,'-o',root/'example.dll'],check=True)
    targets = {}
    policy = {APP:dict(access=['list','lifecycle','call'], targets=targets,
                       manifest=digest(home/'plugin.yml'), module=digest(home/module))}
    key = Ed25519PrivateKey.generate()
    metadata = {'distribution.source':str(feed),'distribution.ed25519':key.public_key().public_bytes_raw().hex()}
    catalog = {}
    for name in ['a.first','b.denied','c.second']:
        dest = root/'plugins'/name/'app'
        dest.mkdir(parents=True)
        dll = 'example.dll'
        shutil.copy2(root/dll,dest)
        item = dict(id=name,name='Same',version='1.0.0',entry=dll,metadata=metadata,platform='windows',mode='resident',abi=1,actions={})
        (dest/'plugin.yml').write_text(json.dumps(item))
        targets[name]=name
        grant = policy[name]=dict(manifest=digest(dest/'plugin.yml'),module=digest(dest/dll))
        item['version']='2.0.0'
        raw=json.dumps(item).encode()
        sha=hashlib.sha256(raw).hexdigest()
        if name!='b.denied':
            grant['identities']=[sha+'/'+grant['module']]
        info=json.dumps(dict(id=name,version='2.0.0',platform='windows',files={'plugin.yml':sha,dll:grant['module']})).encode()
        sig=key.sign(info)
        catalog[name]=dict(manifest=info.decode(),signature=sig.hex())
        with zipfile.ZipFile(feed/(name+'.zip'),'w') as z:
            z.writestr('release.json',info)
            z.writestr('release.sig',sig)
            z.writestr('app/plugin.yml',raw)
            z.write(root/dll,'app/'+dll)
    (feed/'index.json').write_text(json.dumps(catalog))
    (root/'config.yml').write_text(json.dumps(dict(enabled=policy)))
    for step,versions in enumerate([[1,1,1],[2,1,1],[2,1,2]]):
        with sp.Popen([root/'plughelm.exe'],stdin=sp.PIPE,stdout=sp.PIPE) as p:
            rows=json.loads(call(p,1,1))
            assert all(a['status']=='ready' for a in rows)
            seen={a['id']:a['version'] for a in rows}
            assert [int(seen[k][0]) for k in targets]==versions,seen
            pid=int(call(p,2,2))
            call(p,3,5,APP+'/settings')
            def window():
                h=0
                while h:=u.FindWindowExW(0,h,'#32770','安装与更新 · PlugHelm'):
                    owner=c.c_ulong()
                    u.GetWindowThreadProcessId(h,c.byref(owner))
                    if owner.value==pid and u.IsWindowVisible(h):return h
            h=wait(window)
            def text(i):
                buf=c.create_unicode_buffer(512)
                u.SendMessageW(u.GetDlgItem(h,i),13,len(buf),buf)
                return buf.value
            def click(i): assert u.PostMessageW(u.GetDlgItem(h,i),0xf5,0,0)
            listing=u.GetDlgItem(h,10)
            if step==0:
                click(35)
                wait(lambda:'检查完成：4 项' in text(38))
                assert '发现版本' in text(18)
                assert not (home.parent/'data/outbox').exists()
                click(36)
                wait(lambda:'请先勾选' in text(18))
                u.SendMessageW(listing,0x100,32,0)
                click(36)
                wait(lambda:'更新完成：1 项' in text(38))
                assert '启动成功' in text(18),text(18)
            elif step==1:
                click(37)
                wait(lambda:'更新完成：4 项' in text(38))
                u.SendMessageW(listing,0x100,0x28,0)
                wait(lambda:'未获平台授权' in text(18))
            call(p,4,4)
            assert p.wait(timeout=10)==0
    print('PASS check only, empty selection, one checked, update all, denied digest isolated, actual versions after restart')


if __name__=='__main__':
    build=Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(dir=build.parent) as d:
        exercise(Path(d),build)
