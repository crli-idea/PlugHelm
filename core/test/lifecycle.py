"""Two native samples, a bystander and a single shared Runtime. No official App needed."""
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import time
from context import call, exe, ext, win, sandbox


def exercise(build, root):
    for name in ("plughelm", "plughelm-runtime"):
        shutil.copy2(build / (name+exe), root)
    source = root/"sample.c"
    source.write_text(r"""
#include <stdio.h>
#include <stdint.h>
#include <string.h>
#ifdef _WIN32
#include <windows.h>
#define API __declspec(dllexport)
#define WORK DWORD WINAPI
#else
#include <pthread.h>
#include <unistd.h>
#define API
#define WORK void*
#endif
typedef struct { uint64_t token; intptr_t (*call)(uint64_t,unsigned,const void*,size_t,void*,size_t); } Session;
static Session ctx;
static int fail_stop,slow_stop;
static unsigned op;
static char target[64];
static WORK execute(void *unused) {
    intptr_t rc = -3;
    for(int i=0; i<100 && rc==-3; ++i) {
#ifdef _WIN32
        Sleep(5);
#else
        usleep(5000);
#endif
        rc=ctx.call(ctx.token,op,target,strlen(target),NULL,0);
    }
    FILE *out=fopen("reply.tmp","w");
    fprintf(out,"%d",(int)rc);
    fclose(out);
    rename("reply.tmp","reply");
    return 0;
}
API int plughelm_v1(unsigned code,const unsigned char *p,size_t size) {
    if(code==4)memcpy(&ctx,p,sizeof ctx);
    if(code==3) {
        if(slow_stop) {
#ifdef _WIN32
            Sleep(6200);
#else
            usleep(6200000);
#endif
        }
        return fail_stop;
    }
    if(code!=2)return 0;
    if(size==4&&!memcmp(p,"fail",4)){fail_stop=1;return 0;}
    if(size==4&&!memcmp(p,"slow",4)){slow_stop=1;return 0;}
    if(size==4&&!memcmp(p,"sync",4)) {
        int rc=ctx.call(ctx.token,12,"sample.target",13,NULL,0);
        FILE *out=fopen("reply","w");
        fprintf(out,"%d",rc);
        return fclose(out);
    }
    if(size==6&&!memcmp(p,"nested",6))
        return ctx.call(ctx.token,5,"sample.other/guard",18,NULL,0)!=0;
    if(size==5&&!memcmp(p,"guard",5))
        return ctx.call(ctx.token,12,"sample.target",13,NULL,0)!=-3;
    if(size==4&&!memcmp(p,"ping",4))return 0;
    if(size>=sizeof target)return 1;
    memcpy(target,p,size); target[size]=0;
    op=!strcmp(target,"start")?13:12;
    if(!strcmp(target,"start")||!strcmp(target,"stop"))strcpy(target,"sample.target");
#ifdef _WIN32
    HANDLE h=CreateThread(0,0,execute,0,0,0);
    if(!h)return 1;
    CloseHandle(h);
#else
    pthread_t t;
    if(pthread_create(&t,NULL,execute,NULL))return 1;
    pthread_detach(t);
#endif
    return 0;
}
""")
    lib=root/("sample"+ext)
    sp.run([os.environ.get("CC","gcc" if win else "cc"),"-shared","-fPIC",source,"-o",lib],check=True)
    children=[]
    for name in ("owner","target","other"):
        folder=root/"plugins"/"sample"/name
        folder.mkdir(parents=True)
        shutil.copy2(lib,folder)
        identity="sample."+name
        commands=["start","stop","sync","sample.missing","sample.owner"] if name=="owner" else ["ping","fail","slow","guard","nested"]
        body=json.dumps(dict(id=identity,name=identity,platform="windows" if win else "linux",arch="x86_64",version="1",
                             abi=1,mode="resident",entry=lib.name,actions={k:k for k in commands},context=True)).encode()
        children.append(dict(json.loads(body),id=name))
    (root/'data').mkdir()
    (root/'data/plugin.yml').write_text(json.dumps(dict(children=[dict(id='sample',name='Sample',children=children)])))
    def run(p,case):
        seq=iter(range(1,100))
        def rpc(op,data="",ok=True):
            return call(p,next(seq),op,data,ok)
        def command(name,expected):
            rpc(5,"sample.owner/"+name)
            reply=root/"reply"
            end=time.monotonic()+4
            while not reply.exists():
                assert time.monotonic()<end,name
                time.sleep(.01)
            rc=int(reply.read_text())
            reply.unlink()
            assert rc==expected,(name,rc,expected)
        rpc(5,"sample.target/nested")
        if case == "slow":
            rpc(5,"sample.target/slow")
            start = time.monotonic()
            rpc(4)
            assert 6 <= time.monotonic() - start < 10
            return
        if case == "fail":
            rpc(5,"sample.target/fail")
            command("stop",-8)
            target=next(a for a in json.loads(rpc(1)) if a["id"]=="sample.target")
            assert target["status"]=="cleanup_failed" and not target["actions"],target
            rpc(5,"sample.target/ping",False)
            command("start",-8)
            rpc(5,"sample.other/ping")
            assert rpc(4,ok=False)==b"cleanup_failed"
            return
        pid=rpc(2)
        command("sample.missing",-4)
        command("sample.owner",-1)
        command("sync",0)
        stopped=next(a for a in json.loads(rpc(1)) if a["id"]=="sample.target")
        assert stopped["status"]=="stopped" and not stopped["actions"],stopped
        command("start",0)
        command("stop",0)
        rpc(5,"sample.target/ping",False)
        rpc(5,"sample.other/ping")
        target=root/"plugins/sample/target"/lib.name
        target.unlink()
        command("start",-4)
        shutil.copyfile(lib,target)
        command("start",0)
        rpc(5,"sample.target/ping")
        assert rpc(2)==pid
        assert all(a["status"]=="ready" for a in json.loads(rpc(1)))
        rpc(4)
        assert p.wait(10)==0
    for case in ("normal","fail","slow"):
        with sp.Popen([root/("plughelm"+exe), "--stdio"],cwd=root,stdin=sp.PIPE,stdout=sp.PIPE) as p:
            try:
                run(p,case)
            finally:
                p.stdin.close()
                p.wait(15)
    print("PASS target stop/restart, missing target, self-stop guard, missing entry refused, bystander and PID unchanged")
    print('PASS synchronous stop, in-flight guard, quarantine, slow graceful exit')


if __name__=="__main__":
    with sandbox() as d:
        exercise(Path(sys.argv[1]).resolve(),Path(d).resolve())
