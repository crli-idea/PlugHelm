"""Windows: python -B release/maintenance/test.py OLD.zip NEW.zip platform.json.
Use reviewed release inputs. Exercise only temporary portable directories.
"""
from pathlib import Path
import ctypes as c
import hashlib
import json
import shutil
import subprocess as sp
import sys
import tempfile
from zipfile import ZipFile

import yaml

sys.path.insert(0, str(Path(__file__).resolve().parents[2]/'core'/'test'))
from context import call


def exercise(old, archive, descriptor, tmp):
    base = tmp/'old install'
    with ZipFile(old) as z:
        z.extractall(base)
    config = base/'config.yml'
    config.write_bytes(b'# keep this comment\n'+(base/'config.example.yml').read_bytes())
    original = config.read_bytes()
    grant = yaml.safe_load(original)['enabled']
    stage = tmp/'stage'
    stage.mkdir()
    signature = stage/'platform.json'
    signature.write_bytes(descriptor.read_bytes())
    release = json.loads(json.loads(signature.read_bytes())['manifest'])
    package = stage/release['archive']
    shutil.copyfile(archive, package)
    assert hashlib.sha256(package.read_bytes()).hexdigest() == release['sha256']
    with ZipFile(package) as z:
        assert hashlib.sha256(z.read(release['helper'])).hexdigest()==release['helper_sha256']
        exe = Path(z.extract(release['helper'], stage))
        prefix = 'plugins/'+release['path']+'/app/'
        spec = yaml.safe_load(z.read(prefix+'plugin.yml'))
        expected = {p:z.read(p) for p in ['plughelm.exe','plughelm-runtime.exe',prefix+'plugin.yml',prefix+spec['entry']]}
        if (base/release['helper']).exists():
            expected[release['helper']]=z.read(release['helper'])
    assert spec['version'] == release['version']
    home = (base/prefix).parent
    (home/'config.yml').write_bytes(b'# user preferences\nsources: {}\n')
    (base/'.plughelm.lock').touch()

    def snapshot():
        return {f.relative_to(base):hashlib.sha256(f.read_bytes()).hexdigest()
                for f in base.rglob('*') if f.is_file() and not f.relative_to(base).parts[0].startswith('.upgrade-')}

    before = snapshot()
    def install(accept=False):
        # The app's parent closes both pipes during shutdown. A successful
        # transaction must not depend on being able to print to the console.
        with sp.Popen([exe,base],stdout=sp.PIPE,stderr=sp.PIPE) as child:
            child.stdout.close()
            err=child.stderr.read()
            p=sp.CompletedProcess(child.args,child.wait(15),None,err)
        assert (p.returncode==0)==accept,(p.returncode,p.stderr)
        if not accept:
            assert before==snapshot()
        return p.stderr

    record=json.loads(signature.read_bytes())
    record['signature']='00'*64
    signature.write_text(json.dumps(record))
    assert b'invalid signature' in install()
    signature.write_bytes(descriptor.read_bytes())
    with package.open('ab') as out:
        out.write(b'x')
    assert b'archive digest' in install()
    shutil.copyfile(archive,package)
    # Hold one executable open after earlier files have switched.
    win=c.windll.kernel32
    win.CreateFileW.restype=c.c_void_p
    locked=release['helper'] if release['helper'] in expected else 'plughelm-runtime.exe'
    block=win.CreateFileW(str(base/locked),0x80000000,1,0,3,0,0)
    assert block and block!=c.c_void_p(-1).value
    try:
        install()
        assert list(base.glob('.upgrade-*/paths.json'))
    finally:
        win.CloseHandle(c.c_void_p(block))
    install(True)
    assert all((base/name).read_bytes()==data for name,data in expected.items())
    assert config.read_bytes().startswith(b'# keep this comment\n')
    policy=yaml.safe_load(config.read_bytes())['enabled']
    for field in ('manifest','module'):
        grant[spec['id']][field]=policy[spec['id']][field]
    assert grant==policy
    after=snapshot()
    assert all(after[f]==h for f,h in before.items() if f.as_posix() not in expected and f.name!='config.yml')
    assert (home/'config.yml').read_bytes()==b'# user preferences\nsources: {}\n'
    before=after
    assert b'version mismatch' in install()
    with sp.Popen([base/'plughelm.exe'],cwd=base,stdin=sp.PIPE,stdout=sp.PIPE) as proc:
        try:
            rows=json.loads(call(proc,1,1))
            assert len(rows)==len(grant) and all(a['status']=='ready' for a in rows),rows
            assert next(a['version'] for a in rows if a['id']==spec['id'])==spec['version']
        finally:
            call(proc,2,4)
            assert proc.wait(12)==0
    print('PASS signature, ZIP, locked-file rollback, exact upgrade, grants, settings, replay rejection and restart')


if __name__=='__main__':
    with tempfile.TemporaryDirectory() as d:
        exercise(*map(Path,sys.argv[1:]),Path(d))
