"""Windows default launch from a throwaway bundle. Substitute only GitHub transport in the initiating DLL."""
import ctypes as c
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile
import time
import zipfile
import yaml
from github import app, user, send, wait, window

repo = app.parents[1]
sys.path.insert(0, str(repo/'apps/launcher/test'))
from tray import find, field, CALLBACK


def fixture(build, temp):
    # Build the same crate with a local transport, without rewriting Rust sources.
    sp.run(['cargo','build','--lib','--release','--frozen','--features','local-fixture',
            '--manifest-path',app/'Cargo.toml'],check=True,
           env=dict(os.environ,CARGO_TARGET_DIR=str(build.parent)))
    dll=temp/'fixture.dll'
    shutil.copy2(build/'plughelm_update.dll',dll)
    sp.run(['cargo','build','--lib','--release','--frozen','--manifest-path',app/'Cargo.toml'],
           check=True,env=dict(os.environ,CARGO_TARGET_DIR=str(build.parent)))
    return dll


def headless(build, root):
    # A tiny native host can send out-of-order calls that the real Runtime prevents.
    folder = root/'plugins/sample/app'
    folder.mkdir(parents=True)
    shutil.copy2(app/'plugin.yml', folder)
    shutil.copy2(build/'plughelm_update.dll', folder)
    exe = root/'host.exe'
    sp.run(['gcc', app/'test/host.c', '-o', exe], check=True)
    sp.run([exe], cwd=root, check=True, timeout=10)
    assert (folder.parent/'temp').is_dir()
    print('PASS headless bind, failed start, invalid input, stop and restart in one DLL')


def runtime(root):
    cmd = "Get-Process plughelm-runtime -ErrorAction Ignore | Where-Object Path -eq $env:TEST_RUNTIME | Select-Object -ExpandProperty Id"
    result = sp.run(['powershell','-NoProfile','-Command',cmd], env=dict(os.environ,TEST_RUNTIME=str(root/'plughelm-runtime.exe')),
                    capture_output=True,text=True)
    return int(result.stdout.strip() or 0)


def open_update(pid):
    tray = wait(lambda:find(pid,'PlugHelm.Tray'),5)
    user.PostMessageW(tray,CALLBACK,0,0x10400)
    view = wait(lambda:find(pid,'#32770','PlugHelm'),5)
    tree = wait(lambda:user.GetDlgItem(view,10),4)
    def walk(n):
        while n:
            yield n
            yield from walk(send(tree,0x110a,4,c.c_ssize_t(n)))
            n = send(tree,0x110a,1,c.c_ssize_t(n))
    wait(lambda:send(tree,0x1105,0,0)>0,4)
    print('catalog',field(view,15),send(tree,0x1105,0,0),flush=True)
    for n in walk(send(tree,0x110a,0,0)):
        send(tree,0x110b,9,c.c_ssize_t(n))
        time.sleep(.08)
        if field(view,14)=='plughelm.update':
            break
    assert field(view,14)=='plughelm.update'
    send(user.GetDlgItem(view,100),0xf5,0,0)
    h = wait(lambda:window(pid),4)
    wait(lambda:'选择已安装' in field(h,15),5)
    return h


def bad_dll(feed):
    path = feed/'plughelm.update.zip'
    with zipfile.ZipFile(path) as z:
        contents = {k:z.read(k) for k in z.namelist()}
    key = 'plughelm_update.dll'
    contents['app/'+key] = b'not a DLL'
    info = json.loads(contents['release.json'])
    info['files'][key] = hashlib.sha256(contents['app/'+key]).hexdigest()
    contents['release.json'] = json.dumps(info)
    with zipfile.ZipFile(path,'w') as z:
        for k,v in contents.items():
            z.writestr(k,v)
    index = json.loads((feed/'index.json').read_bytes())
    index[info['id']]['manifest'] = contents['release.json']
    (feed/'index.json').write_text(json.dumps(index))


def nested_reinstall(root, h):
    # Use an existing package in an arbitrary group. No fixture-specific commands.
    directory = next(root.rglob('plughelm_control.dll')).parents[1]
    private = directory/'config.yml'
    private.write_bytes(b'preserve: true')
    box = user.GetDlgItem(h, 10)
    def choose():
        label = c.create_unicode_buffer(2048)
        for i in range(send(box, 0x18b,0,0)):
            send(box,0x189,i,label)
            if label.value.startswith('plughelm.control '):
                assert send(box,0x186,i,0)==i
                return
        raise AssertionError('control not listed')
    def click(i, expected):
        send(user.GetDlgItem(h,i),0xf5,0,0)
        wait(lambda: expected in field(h,15) or '操作失败' in field(h,15),8)
        assert expected in field(h,15), field(h,15)
    choose()
    click(22,'已卸载')
    assert not (directory/'app').exists()
    send(user.GetDlgItem(h,11),12,0,'https://github.com/crli-idea/PlugHelm')
    click(23,'找到')
    assert not user.IsWindowEnabled(user.GetDlgItem(h,26))
    choose()
    click(25,'已安装 plughelm.control')
    assert (directory/'app/plughelm_control.dll').is_file()
    assert private.read_bytes()==b'preserve: true'
    assert not (root/'plugins/plughelm.control').exists()
    print('PASS reinstall at nested relative path and preserve config',flush=True)


def exercise(root, feed, archive, dll, mode):
    with zipfile.ZipFile(archive) as z:
        z.extractall(root)
    home = next(root.rglob('plughelm_update.dll')).parents[1]
    spec = home/'app/plugin.yml'
    config = home/'config.yml'
    config.write_bytes(b'temp: scratch\n')
    original = yaml.safe_load(spec.read_bytes())
    spec.write_text(yaml.safe_dump(dict(original,version='0.0.1')), encoding='utf8')
    shutil.copyfile(dll,home/'app/plughelm_update.dll')
    core = root/'core.json'
    core.write_text(json.dumps(dict(json.loads(core.read_bytes()),version='0.0.1')))
    # Changed but still valid PE files make replacement and rollback observable.
    files = [root/'plughelm.exe',root/'plughelm-runtime.exe',home/'app/update-helper.exe']
    for f in files:
        with f.open('ab') as out:
            out.write(b'test-original')
    if mode in ('timeout','cancel'):
        # A live child that never reads the plan or replies to the handshake.
        source = root/'stall.c'
        source.write_text('#include <windows.h>\nint main(void){CreateDirectoryA("started",NULL); Sleep(15000); return 1;}')
        sp.run(['gcc',source,'-o',files[-1]],check=True)
    saved = {f:f.read_bytes() for f in [*files,core,spec,home/'app/plughelm_update.dll']}
    if mode=='rollback':
        bad_dll(feed)
    if mode in ('health', 'cleanup'):
        # A bystander starts normally, fails only on the first complete restart,
        # then accepts START again when the helper restores the original files.
        sample = root/'plugins/bystander/app'
        sample.mkdir(parents=True)
        source = root/'bystander.c'
        source.write_text('''#include <windows.h>
__declspec(dllexport) int plughelm_v1(unsigned op,const void *p,size_t n) {
    if (op!=1 || !GetEnvironmentVariableW(L"PH_UPDATE_JOB",NULL,0)) return 0;
    HANDLE f=CreateFileW(L"failed-once",GENERIC_WRITE,0,NULL,CREATE_NEW,0,NULL);
    if(f==INVALID_HANDLE_VALUE)return 0;
    CloseHandle(f);
    return 1;
}''')
        if mode=='cleanup':
            source.write_text('#include <stddef.h>\n__declspec(dllexport) int plughelm_v1(unsigned op,const void *p,size_t n) {return op==3;}')
        sp.run(['gcc','-shared',source,'-o',sample/'extra.dll'],check=True)
        (sample/'plugin.yml').write_text(json.dumps(dict(id='sample.extra',name='Extra',
            version='1.0.0',platform='windows',abi=1,mode='resident',entry='extra.dll',actions={})))
    if mode=='both':
        directory = next(root.rglob('plughelm_control.dll')).parents[1]
        nested = directory.parent/'arbitrary'
        nested.mkdir()
        (nested/'group.yml').write_text('name: Nested')
        directory.rename(nested/'not-the-id')
    p = sp.Popen([root/'plughelm.exe'],stdin=sp.DEVNULL,cwd=root,env=dict(os.environ,FIXTURE_FEED=str(feed)))
    try:
        pid = wait(lambda:runtime(root),6)
        h = open_update(pid)
        if mode=='both':
            nested_reinstall(root,h)
        send(user.GetDlgItem(h,20),0xf5,0,0)
        wait(lambda:'找到' in field(h,15) or '失败' in field(h,15),5)
        box = user.GetDlgItem(h,10)
        assert send(box,0x18b,0,0)==2,field(h,15)
        if mode in ['core','update']:
            buf = c.create_unicode_buffer(1024)
            for i in range(2):
                send(box,0x189,i,buf)
                if 'plughelm.'+mode in buf.value:
                    assert send(box,0x186,i,0)==i
                    break
            else:
                raise AssertionError(mode)
            action=21
        else:
            action=26
        assert user.IsWindowEnabled(user.GetDlgItem(h,action))
        send(user.GetDlgItem(h,action),0xf5,0,0)
        if mode in ('timeout','cancel'):
            scratch=home/'scratch'
            wait(lambda: list(scratch.glob('job-*/started')),4)
            if mode=='timeout':
                wait(lambda:'超时' in field(h,15),8)
                assert user.IsWindowEnabled(user.GetDlgItem(h,20)) and runtime(root)==pid
            else:
                user.PostMessageW(find(pid,'PlugHelm.Tray'),16,0,0)
                assert p.wait(4)==0
            assert all(f.read_bytes()==old for f,old in saved.items())
            assert not list(scratch.glob('job-*'))
            print('PASS stalled helper',mode,'no replacement, worker reclaimed',flush=True)
            return
        try:
            assert (p.wait(12)!=0) == (mode=='cleanup')
        except sp.TimeoutExpired:
            raise AssertionError(field(h,15))
        state = home/'scratch/update-state'
        wait(state.exists,40)
        print(mode,state.read_text(),flush=True)
        if mode=='cleanup':
            assert state.read_text().startswith('failed:')
            assert all(f.read_bytes()==old for f,old in saved.items())
            assert not runtime(root)
            print('PASS failed cleanup leaves installed binaries untouched')
            return
        rollback = mode in ('rollback','health')
        assert state.read_text()==('rolled_back' if rollback else 'committed')
        if mode=='health':
            assert (root/'failed-once').is_file()
        new = wait(lambda:runtime(root),6)
        assert new!=pid
        reopened = open_update(new)
        expected_note = '已恢复原文件' if rollback else '上次系统更新成功'
        assert expected_note in field(reopened, 15), field(reopened, 15)
        wait(lambda:not list((home/'scratch').glob('job-*')),8)
        assert config.read_bytes()==b'temp: scratch\n'
        with zipfile.ZipFile(archive) as z:
            for f,old in saved.items():
                target = 'core' if f.parent==root else 'update'
                expected = z.read(f.relative_to(root).as_posix()) if mode in [target,'both'] else old
                assert f.read_bytes()==expected, f
        print('PASS',mode,'runtime',pid,'->',new,'bytes, configuration, window',flush=True)
    finally:
        pid = runtime(root)
        if pid and (tray:=find(pid,'PlugHelm.Tray')):
            user.PostMessageW(tray,16,0,0)
            wait(lambda:not runtime(root),8)


if __name__=='__main__':
    build = Path(sys.argv[1]).resolve()
    dist = Path(sys.argv[2]).resolve()
    with tempfile.TemporaryDirectory() as tmp:
        temp = Path(tmp)
        headless(build, temp/'headless')
        dll = fixture(build,temp)
        feed = temp/'feed'
        shutil.copytree(dist,feed)
        archive = next(feed.glob('PlugHelm-[0-9]*-windows-x64.zip'))
        for mode in ['timeout','cancel','core','update','both','health','cleanup','rollback']:
            exercise(temp/mode,feed,archive,dll,mode)
