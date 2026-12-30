"""Two native samples, a bystander and a single shared Runtime. No official App needed."""
import hashlib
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
    if(code!=2)return 0;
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
    policy={}
    for name in ("owner","target","other"):
        folder=root/"plugins"/name/"app"
        folder.mkdir(parents=True)
        shutil.copy2(lib,folder)
        identity="sample."+name
        access=["lifecycle"] if name=="owner" else []
        commands=["start","stop","sample.other","sample.owner"] if access else ["ping"]
        body=json.dumps(dict(id=identity,name=identity,platform="windows" if win else "linux",version="1",
                             abi=1,mode="resident",entry=lib.name,actions={k:k for k in commands},access=access)).encode()
        (folder/"plugin.yml").write_bytes(body)
        policy[identity]=dict(access=access,manifest=hashlib.sha256(body).hexdigest(),
                              module=hashlib.sha256(lib.read_bytes()).hexdigest())
    policy["sample.owner"]["targets"]={"sample.target":"target"}
    (root/"config.yml").write_text(json.dumps(dict(enabled=policy)))
    with sp.Popen([root/("plughelm"+exe)],cwd=root,stdin=sp.PIPE,stdout=sp.PIPE) as p:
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
            assert int(reply.read_text())==expected,name
            reply.unlink()
        pid=rpc(2)
        command("sample.other",-2)
        command("sample.owner",-2)
        command("stop",0)
        rpc(5,"sample.target/ping",False)
        rpc(5,"sample.other/ping")
        target=root/"plugins/target/app"/lib.name
        with target.open("ab") as out:out.write(b"changed")
        command("start",-2)
        shutil.copyfile(lib,target)
        command("start",0)
        rpc(5,"sample.target/ping")
        assert rpc(2)==pid
        assert all(a["status"]=="ready" for a in json.loads(rpc(1)))
        rpc(4)
        assert p.wait(10)==0
    print("PASS target stop/restart, scope, self denial, changed binary refused, bystander and PID unchanged")


if __name__=="__main__":
    with sandbox() as d:
        exercise(Path(sys.argv[1]).resolve(),Path(d).resolve())
