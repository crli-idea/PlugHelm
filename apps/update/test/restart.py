"""Exercise the shipped helper with a real isolated Manager and Runtime."""
from pathlib import Path
import json,sys,subprocess as sp,tempfile,time,shutil,struct,yaml,os
build=Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as temp:
    root=Path(temp).resolve();stage=root/'job';stage.mkdir();(root/'data').mkdir()
    app=root/'plugins/update';app.mkdir(parents=True)
    binaries=['plughelm.exe','plughelm-runtime.exe']
    for file in binaries:shutil.copy2(build/file,root)
    for file in ['plughelm_update.dll','update-helper.exe']:shutil.copy2(build/file,app)
    spec=yaml.safe_load((Path(__file__).resolve().parents[1]/'plugin.yml').read_bytes())
    before=json.dumps({'children':[spec]});file=root/'data/plugin.yml';file.write_text(before)
    src=root/'exit.c';src.write_text(r"""
#include <stdint.h>
#include <windows.h>
#include <stdio.h>
#include <string.h>
typedef struct { uint64_t token; intptr_t (*call)(uint64_t,unsigned,const void*,size_t,void*,size_t); } Session;
static Session session; static HANDLE task; static char logpath[4096];
static DWORD WINAPI close_session(void *unused) {
    Sleep(300);char data[2048]={0};
    if(session.call(session.token,14,NULL,0,data,sizeof(data)-1)>0 && strstr(data,"\"standalone\":true")) {
        FILE *f=fopen(logpath,"wb"); if(f){fputs("started",f);fclose(f);}
        session.call(session.token,4,NULL,0,NULL,0);
    }return 0;
}
__declspec(dllexport) int plughelm_v1(unsigned op,const char *data,size_t n) {
    if(op==4)memcpy(&session,data,sizeof session);
    if(op==1){snprintf(logpath,sizeof logpath,"%s\\started",data);task=CreateThread(NULL,0,close_session,NULL,0,NULL);}
    if(op==3 && task){WaitForSingleObject(task,3000);CloseHandle(task);}return 0;
}
""")
    hook=root/'plugins/witness';hook.mkdir()
    compiler = os.environ.get('CC', 'gcc' if shutil.which('gcc') else 'cl')
    command = [compiler, '/nologo', '/LD', src, '/Fe:'+str(hook/'exit.dll')] if Path(compiler).stem == 'cl' else [compiler,'-shared',src,'-o',hook/'exit.dll']
    sp.run(command,cwd=root,check=True)
    witness=dict(id='witness',name='Witness',version='1',entry='exit.dll',abi=1,context=True,mode='resident',platform='windows',arch='x86_64',actions={})
    after=json.dumps({'children':[dict(spec,version='2'),witness]})
    manager=root/binaries[0];swaps=[]
    for i,target in enumerate([app,*(root/f for f in binaries)]):
        new=stage/f'new{i}'
        (shutil.copytree if target.is_dir() else shutil.copy2)(target,new)
        swaps.append(dict(dest=str(target),stage=str(new),backup=str(stage/f'old{i}')))
    job=dict(manager=str(manager),before=before,after=after,swaps=swaps,start=['update','witness'],stop=['update'])
    with sp.Popen([manager,'--stdio'],stdin=sp.PIPE,stdout=sp.PIPE,cwd=root) as p:
        p.stdin.write(struct.pack('>2sBBII',b'PH',1,2,1,0));p.stdin.flush()
        n=struct.unpack('>2sBBII',p.stdout.read(12))[-1];pid=int(p.stdout.read(n))
        shutil.copy2(app/'update-helper.exe',stage/'apply.exe')
        with sp.Popen([stage/'apply.exe',stage],stdin=sp.PIPE,stdout=sp.PIPE,cwd=root) as h:
            h.stdin.write(json.dumps([job,dict(manager=p.pid,runtime=pid)]).encode()+bytes([10]));h.stdin.flush()
            assert h.stdout.read(1)==bytes([1]);h.stdin.write(bytes([1]));h.stdin.close()
            time.sleep(.25);assert file.read_text()==before and h.poll() is None
            p.stdin.write(struct.pack('>2sBBII',b'PH',1,4,2,0));p.stdin.flush();assert p.wait(12)==0
            assert h.wait(18)==0, (stage/'failure.log').read_text('utf8')
    for _ in range(100):
        if (root/'data/witness/started').exists(): break
        time.sleep(.05)
    assert file.read_text()==after and (root/'data/witness/started').exists()
    time.sleep(.8)
    print('PASS helper waited for Manager + Runtime, swapped itself and Core, verified and restarted standalone')
