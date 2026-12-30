"""Real Manager + signed local releases. Never changes an installed instance."""
from pathlib import Path
import ctypes as c
import zipfile, hashlib, json, os, shutil, subprocess as sp, sys, tempfile, time, yaml
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
HERE = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(HERE.parents[1]/'core'/'test'))
from context import call

u=c.windll.user32
u.SetThreadDpiAwarenessContext(c.c_void_p(-4))
APP='plughelm.update'
ITEM='test.demo'
def wait(predicate):
    end=time.monotonic()+8
    while time.monotonic()<end:
        if v:=predicate():return v
        time.sleep(.05)
    raise AssertionError(predicate)

def digest(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def exercise(build,root):
    for name in ['plughelm.exe','plughelm-runtime.exe']:shutil.copy2(build/name,root)
    home=root/'plugins'/'maintainer'
    leaf=root/'plugins'/'leaf'
    feed=root/'signed release'
    for d in (home/'app',leaf/'app',feed):d.mkdir(parents=True)
    spec=yaml.safe_load((HERE/'plugin.yml').read_bytes())
    spec.pop('metadata') # No network access in offline App revision tests.
    (home/'app/plugin.yml').write_text(json.dumps(spec))
    shutil.copy2(build/'plughelm_update.dll',home/'app')
    src=root/'app.c'
    src.write_text('__declspec(dllexport) int plughelm_v1(unsigned op, void *data, unsigned long long length){return 0;}')
    sp.run([os.environ.get("CC","gcc"),'-shared',src,'-o',feed/'a.dll'],check=True)
    shutil.copy2(feed/'a.dll',leaf/'app')
    key=Ed25519PrivateKey.generate()
    public=key.public_key().public_bytes_raw().hex()
    def make(folder,version):
        (folder/'plugin.yml').write_text(json.dumps(dict(metadata={"distribution.source":str(feed),"distribution.ed25519":public},id=ITEM,name='Test',version=version,entry='a.dll',abi=1,mode='resident',platform='windows',actions={})))
    make(leaf/'app','1.0.0')
    make(feed,'2.0.0')
    signed=json.dumps(dict(id=ITEM,version='2.0.0',platform='windows',files={p.name:digest(p) for p in feed.iterdir()})).encode()
    def publish(sig=None, extra=False):
        sig = key.sign(signed) if sig is None else sig
        (feed/'index.json').write_text(json.dumps({ITEM:dict(manifest=signed.decode(),signature=sig.hex())}))
        with zipfile.ZipFile(feed/(ITEM+'.zip'),'w',zipfile.ZIP_DEFLATED) as z:
            for name in ('plugin.yml','a.dll'):z.write(feed/name,'app/'+name)
            z.writestr('release.json',signed)
            z.writestr('release.sig',sig)
            if extra:z.writestr('../config.yml','bad')
    publish()
    (leaf/'config.yml').write_text('label: keep')
    def grant(d,name):return dict(manifest=digest(d/'plugin.yml'),module=digest(d/name))
    policy={APP:dict(**grant(home/'app','plughelm_update.dll'),access=['lifecycle','list','call'],targets={ITEM:'leaf'}),
            ITEM:dict(**grant(leaf/'app','a.dll'),identities=['/'.join(grant(feed,'a.dll').values())])}
    file=root/'config.yml'
    file.write_text(json.dumps(dict(enabled=policy)))
    config=home/'config.yml'
    public=key.public_key().public_bytes_raw().hex()
    source=dict(interval_hours=1,automatic=True)
    config.write_text('# keep\nunknown: yes\n'+yaml.safe_dump(dict(sources={ITEM:source})))
    def start():
        nonlocal proc,pid,seq
        proc=sp.Popen([root/'plughelm.exe'],stdin=sp.PIPE,stdout=sp.PIPE)
        rows=json.loads(call(proc,1,1))
        pid=int(call(proc,2,2))
        seq=3
        assert next(a['status'] for a in rows if a['id']==APP)=='ready',rows
        return next((a for a in rows if a['id']==ITEM),{})
    def command(action):
        nonlocal seq
        call(proc,seq,5,APP+'/'+action)
        seq+=1
    def stop():
        call(proc,seq,4)
        assert proc.wait(10)==0
        assert (leaf/'config.yml').read_text()=='label: keep'
    def window():
        h=0
        while h:=u.FindWindowExW(0,h,'#32770','安装与更新 · PlugHelm'):
            owner=c.c_ulong()
            u.GetWindowThreadProcessId(h,c.byref(owner))
            if owner.value==pid and u.IsWindowVisible(h):return h
    proc=pid=seq=None
    try:
        assert start()['version']=='1.0.0'
        wait(lambda:(home/'data/outbox'/ITEM/'plugin.yml').exists())
        wait(lambda:(home/'data/packages'/ITEM/'result').exists())
        def live(version):
            nonlocal seq
            items=json.loads(call(proc,seq,1))
            seq+=1
            assert int(call(proc,seq,2))==pid
            seq+=1
            target=next((r for r in items if r['id']==ITEM),None)
            if version:
                assert (target['version'],target['status'])==(version,'ready'),target
            else:
                assert target is None
        live('2.0.0')
        assert not window()
        stop()
        source.update(interval_hours=0,automatic=False)
        config.write_text('# keep\nunknown: yes\n'+yaml.safe_dump(dict(sources={ITEM:source})))
        assert start()['version']=='2.0.0'
        print('PASS automatic signed replacement with source and key from approved manifest only')
        def show(select=True):
            command('settings')
            h=wait(window)
            def control(i):return u.GetDlgItem(h,i)
            def click(i):u.SendMessageW(control(i),0xf5,0,0)
            def field(i):
                text=c.create_unicode_buffer(512)
                u.SendMessageW(control(i),13,len(text),text)
                return text.value
            if not select:return h,control,click,field
            assert u.SendMessageW(control(10),0x1004,0,0)==2
            u.SendMessageW(control(10),0x100,0x23,0) # End selects test.demo
            wait(lambda:field(32)==ITEM and field(12)==str(feed))
            assert field(17)=='Test' and field(30)=='运行中'
            assert not u.IsWindowVisible(control(29))
            return h,control,click,field
        h,control,click,field=show()
        assert '启动成功' in field(18),field(18)
        assert field(19)==str(feed) and not u.IsWindowVisible(control(12)) and not control(13)
        assert not u.SendMessageW(control(24),0xf0,0,0)
        assert u.IsWindowVisible(control(19))
        def expect(text):
            try:wait(lambda:text in field(18))
            except AssertionError:raise AssertionError(field(18))
        u.SendMessageW(control(14),12,0,'999')
        click(16)
        expect('周期')
        u.SendMessageW(control(14),12,0,'2')
        command('settings')
        wait(lambda:u.IsWindowVisible(h) and u.IsWindowEnabled(control(16)))
        assert field(14)=='2'
        assert u.PostMessageW(control(16),0xf5,0,0)
        expect('已保存')
        assert yaml.safe_load(config.read_text())['sources'][ITEM]['interval_hours']==2
        assert 'public_key' not in config.read_text() and str(feed) not in config.read_text()
        assert '# keep' in config.read_text() and 'unknown: yes' in config.read_text()
        click(11)
        click(20)
        expect('未发现更新')
        assert not control(90) and not control(91)
        assert not (home/'data/window-dpi').exists()
        click(2)
        wait(lambda:not window())
        assert show()[0]==h
        click(22)
        expect('再次点击')
        click(22)
        expect('已回滚')
        live('1.0.0')
        stop()
        assert start()['version']=='1.0.0'
        h,control,click,field=show()
        publish(bytes(64))
        click(20)
        expect('签名无效')
        publish(extra=True)
        click(21)
        expect('文件表不匹配')
        original=(feed/'a.dll').read_bytes()
        (feed/'a.dll').write_bytes(b'bad')
        publish()
        click(21)
        expect('摘要不匹配')
        (feed/'a.dll').write_bytes(original)
        publish()
        click(21)
        expect('启动成功')
        stop()
        assert start()['version']=='2.0.0'
        h,control,click,field=show()
        click(23)
        expect('再次点击')
        command('check')
        time.sleep(.45)
        assert '再次点击' in field(18),field(18)
        click(23)
        expect('已卸载')
        live(None)
        stop()
        assert not start()
        stop()
        config.unlink()
        assert not start()
        h,control,click,field=show(False)
        assert field(14)=='0',(field(14),field(18))
        click(28)
        wait(lambda:u.IsWindowVisible(control(29)))
        assert not control(13) and not u.IsWindowVisible(control(24))
        # A plain release requires neither a key nor a catalog.
        (feed/'index.json').unlink()
        with zipfile.ZipFile(feed/'ordinary-2.zip','w') as z:
            app=json.loads((feed/'plugin.yml').read_bytes())
            app.pop('metadata')
            z.writestr('plugin.yml',json.dumps(app))
            z.write(feed/'a.dll','a.dll')
        (feed/(ITEM+'.zip')).unlink()
        policy[ITEM]['identities'].append(hashlib.sha256(json.dumps(app).encode()).hexdigest()+'/'+digest(feed/'a.dll'))
        stop()
        file.write_text(json.dumps(dict(enabled=policy)))
        assert not start()
        h,control,click,field=show(False)
        click(28)
        wait(lambda:u.IsWindowVisible(control(29)))
        u.SendMessageW(control(12),12,0,str(feed))
        click(20)
        expect('可添加')
        assert field(29)=="ordinary-2.zip",field(29)
        archive=feed/'ordinary-2.zip'
        raw=archive.read_bytes()
        archive.write_bytes(raw+b'changed')
        click(16)
        expect('SHA-256 不符')
        assert not config.exists()
        archive.write_bytes(raw)
        click(16)
        expect('启动成功')
        assert 'public_key' not in config.read_text()
        stop()
        assert start()['version']=='2.0.0'
        stop()
        app['version']='3.0.0'
        with zipfile.ZipFile(feed/'ordinary-3.zip','w') as z:
            z.writestr('plugin.yml',json.dumps(app))
            z.write(feed/'a.dll','a.dll')
        policy[ITEM]['identities'].append(hashlib.sha256(json.dumps(app).encode()).hexdigest()+'/'+digest(feed/'a.dll'))
        file.write_text(json.dumps(dict(enabled=policy)))
        assert start()['version']=='2.0.0'
        h,control,click,field=show()
        click(20)
        expect('同一插件')
        (feed/'ordinary-2.zip').unlink()
        click(20)
        expect('发现版本 3.0.0')
        click(21)
        expect('启动成功')
        stop()
        assert start()['version']=='3.0.0'
        h,control,click,field=show()
        click(22)
        expect('再次点击')
        click(22)
        expect('已回滚')
        live('2.0.0')
        stop()
        assert start()['version']=='2.0.0'
        stop()
        print('PASS ordinary ZIP: discovery, no key, no index, install, duplicate refusal, upgrade and rollback')
        print('PASS source settings, stale UI prevention, inherited-only DPI, reopen, invalid signature & digest, rollback, upgrade, uninstall')
    finally:
        if proc and proc.poll() is None:
            proc.stdin.close()
            proc.wait(10)
if __name__=='__main__':
    build=Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(dir=build.parent) as d:
        exercise(build,Path(d).resolve())
