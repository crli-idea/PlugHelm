"""Authorized offline changes using unrelated C samples, no App or SDK dependencies."""
from context import call, exe, ext, win
import hashlib, json, os, shutil, subprocess as sp, sys, tempfile
from pathlib import Path

def sha(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()

def exercise(build, root):
    for f in ('plughelm','plughelm-runtime'):
        shutil.copy2(build/(f+exe),root)
    client = root/'plugins'/'client'
    home = root/'plugins'/'leaf'
    target = 'sample.item'
    candidate = client/'data'/'outbox'/target
    for p in (client/'app',home/'app',candidate):
        p.mkdir(parents=True)
    private=home/'config.yml'
    private.write_text('keep: 123')
    src=root/'sample.c'
    src.write_text(r"""
#include <stdint.h>
#include <stddef.h>
#include <string.h>
typedef struct {uint64_t t; intptr_t (*fn)(uint64_t,uint32_t,const uint8_t*,size_t,uint8_t*,size_t);} Session;
static Session h;
#ifdef _WIN32
__declspec(dllexport)
#endif
int plughelm_v1(unsigned op,const uint8_t *p,size_t n){
 if(op==4)memcpy(&h,p,sizeof h);
 if(op==2){
    const char *s=PAYLOAD;
    return h.fn(h.t,10,(void*)s,strlen(s),0,0)!=0;
 }
 return op==1 && FAIL;
}
""")
    def package(folder,identity,v,fail=0,payload=''):
        dll=folder/('sample'+ext)
        sp.run([os.environ.get('CC','gcc' if win else 'cc'),'-shared','-fPIC',src,
                '-DFAIL='+str(fail),'-DPAYLOAD='+json.dumps(payload),'-o',dll],check=True)
        m=folder/'plugin.yml'
        m.write_text(json.dumps(dict(id=identity,platform='windows' if win else 'linux',version=v,
            name=identity,entry=dll.name,abi=1,mode='resident',actions={'go':'Go'},access=['revise'] if payload else [])))
        return dict(manifest=sha(m),module=sha(dll))
    enabled={target:package(home/'app',target,'1')}
    def session(action='',version='',denied=False,quit=True,registered=True,corrupt=False):
        hashes={p.name:sha(p) for p in candidate.iterdir()} if action in ('replace','install') else {}
        if corrupt: hashes['plugin.yml']='0'*64
        data=json.dumps(dict(id=target,current=version,operation=action,files=hashes))
        g=package(client/'app','sample.client','1',payload=data)
        enabled['sample.client']=dict(**g,access=['revise'],targets={target:'leaf'} if registered else {})
        config=root/'config.yml'
        original=json.dumps(dict(enabled=enabled)).encode()
        config.write_bytes(original)
        with sp.Popen([root/('plughelm'+exe)],stdin=sp.PIPE,stdout=sp.PIPE) as proc:
            rows=json.loads(call(proc,1,1))
            seq=2
            if action:
                call(proc,seq,5,'sample.client/go',ok=not denied)
                seq+=1
            if quit:
                call(proc,seq,4)
            proc.stdin.close()
            assert proc.wait(10)==0
        assert private.read_text()=='keep: 123' and config.read_bytes()==original
        return next(((a['version'],a['status']) for a in rows if a['id']==target),None)

    new=package(candidate,target,'2')
    session('replace','1',denied=True)
    assert session()==('1','ready')
    enabled[target]['revisions']=['/'.join(new.values())]
    session('replace','1',quit=False)
    assert session()==('1','ready')
    session('replace','1')
    assert session()==('2','ready')
    session('rollback','2')
    assert session()==('1','ready')
    print('PASS unapproved hash, EOF, switch, rollback, unchanged data and policy')
    # Interrupt both before and after the incoming directory is moved.
    for after_move in (False,True):
        session('replace','1')
        cache=root/'.revisions'/target
        (cache/'trial').rename(cache/'plan')
        if not after_move:
            (home/'app').rename(cache/'incoming')
        assert session()==('1','ready')
        assert (cache/'result').read_text()=='restored'
    marker=cache/'plan'
    marker.write_text('{invalid')
    assert session()==('1','failed')
    marker.unlink()
    assert session()==('1','ready')
    print('PASS interrupted swaps on both sides of the directory rename')
    failed=package(candidate,target,'3',fail=1)
    enabled[target]['revisions'].append('/'.join(failed.values()))
    session('replace','1')
    assert session()==('3','failed')
    assert session()==('1','ready')
    del enabled[target]
    session('replace','1')
    assert session()==('3','disabled')
    session('remove','3')
    assert session() is None
    session('replace','')
    assert session()==('3','disabled')
    print('PASS rejected startup recovery, disabled install, replacement and removal')
    # A brand-new ID is chosen after the manager and caller configuration exist.
    import secrets
    session('replace','3',denied=True,registered=False)
    target='sample.'+secrets.token_hex(6)
    candidate=client/'data'/'outbox'/target
    candidate.mkdir()
    package(candidate,target,'1')
    session('install',registered=False,quit=False)
    assert not session(registered=False)
    session('install',registered=False,corrupt=True)
    assert not (root/'plugins'/('installed-'+target)).exists()
    assert not (root/'.revisions'/target/'installer').exists()
    session('install',registered=False)
    assert session(registered=False)==('1','disabled')
    package(candidate,target,'2')
    session('replace','1',registered=False,corrupt=True)
    assert session(registered=False)==('1','disabled')
    session('replace','1',registered=False)
    assert session(registered=False)==('2','disabled')
    session('rollback','2',registered=False)
    assert session(registered=False)==('1','disabled')
    print('PASS new ID with no mapping, no implicit activation, SHA-256 mismatch, update and rollback')

if __name__=='__main__':
    with tempfile.TemporaryDirectory() as d:
        exercise(Path(sys.argv[1]).resolve(),Path(d).resolve())
