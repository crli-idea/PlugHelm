"""Run unknown C modules with the public v1 context. No official App or SDK needed."""
from pathlib import Path
from contextlib import contextmanager
import json, os, shutil, struct, subprocess as sp, sys, tempfile, time

win = os.name == "nt"
ext = ".dll" if win else ".so"
exe = ".exe" if win else ""


@contextmanager
def sandbox():
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder).resolve()
        try:
            yield root
        finally:
            # Windows can briefly retain executable images after the process exits.
            if win:
                for binary in root.glob("*.exe"):
                    for attempt in range(50):
                        try:
                            binary.unlink()
                            break
                        except PermissionError:
                            time.sleep(.05)


def call(proc, seq, op, data="", ok=True):
    raw = data.encode()
    proc.stdin.write(struct.pack(">2sBBII", b"PH", 1, op, seq, len(raw)) + raw)
    proc.stdin.flush()
    tag, version, result, number, length = struct.unpack(">2sBBII", proc.stdout.read(12))
    reply = proc.stdout.read(length)
    assert (tag, version, result, number) == (b"PH", 1, 128 if ok else 255, seq), (data,reply)
    return reply


def exercise(build, root):
    for name in ("plughelm","plughelm-runtime"):
        shutil.copy2(build/(name+exe),root)
    source = root/"module.c"
    source.write_text(r"""
#include <stdint.h>
#include <string.h>
#include <stddef.h>
typedef intptr_t (*call_fn)(uint64_t, uint32_t, const uint8_t*, size_t, uint8_t*, size_t);
typedef struct { uint64_t token; call_fn call; } Context;
typedef struct {
    const uint8_t *name; size_t length;
    uint8_t *out; size_t capacity; size_t *written;
} Query;
static Context host;
static int hit;
static int check(char *target) {
    return host.call(host.token,5,(uint8_t*)target,strlen(target),NULL,0) == 0;
}
#ifdef _WIN32
__declspec(dllexport)
#endif
int32_t plughelm_v1(uint32_t op,const uint8_t *s,size_t n){
    if(op==4){if(n!=sizeof(host))return 1;memcpy(&host,s,n);return 0;}
    if(op==1)return 0;
    if(op==3)return host.call && host.call(host.token,1,NULL,0,NULL,0)>=0;
    if(op==5 && n==sizeof(Query)){
        const Query *q=(const Query*)s;
        if(q->length==strlen("sample.bad.v1") && !memcmp(q->name,"sample.bad.v1",q->length)){
            *q->written=q->capacity+1; return 0;
        }
        if(q->length!=strlen("sample.info.v1") || memcmp(q->name,"sample.info.v1",q->length) || q->capacity<3)return 1;
        memcpy(q->out,"xyz",3); *q->written=3; return 0;
    }
    if(op!=2)return 1;
#define IS(k) (n==sizeof(k)-1 && !memcmp(s,k,n))
    if(IS("mark")||IS("other")){hit++;return 0;}
    if(IS("touched"))return hit!=1;
    if(IS("invoke"))return !check("@sample.render.v1");
    if(IS("query")){
        uint8_t b[3]={0};
        #define ASK(k,cap) host.call(host.token,9,(uint8_t*)k,strlen(k),b,cap)
        return ASK("@sample.info.v1",2)!=-7 || b[0]!=0
            || ASK("@sample.bad.v1",3)!=-5 || ASK("@sample.render.v1",3)!=-4
            || ASK("one.renderer/mark",3)!=-1 || check("@sample.info.v1")
            || ASK("@sample.info.v1",3)!=3 || memcmp(b,"xyz",3);
    }
    if(IS("codes")){
        #define RESULT(k) host.call(host.token,5,(uint8_t*)k,strlen(k),NULL,0)
        return RESULT("fixture.client/codes")!=-3 || RESULT("one.renderer/missing")!=-1
            || RESULT("two.renderer/fail")!=-5 || RESULT("gone.provider/go")!=-4;
    }
    if(IS("cycle"))return !check("fixture.client/cycle");
    if(IS("direct"))return !check("one.renderer/mark");
    if(IS("canread")){
        uint8_t response[8192]={0};
        if(host.call(host.token,14,NULL,0,response,sizeof(response)-1)<=0)return 1;
        if(!strstr((char*)response,"manager")||!strstr((char*)response,"runtime")||
           !strstr((char*)response,".plughelm.lock")||!strstr((char*)response,"false"))return 1;
        memset(response,0,sizeof response);
        if(host.call(host.token,1,NULL,0,response,sizeof(response)-1)<=0)return 1;
        if(!strstr((char*)response,"fixture.client")||!strstr((char*)response,"DIRECT"))return 1;
        if(host.call(host.token,4,NULL,0,NULL,0)>=0)return 1;
        return host.call(host.token+1,1,NULL,0,response,sizeof(response))>=0;
    }
    return 1;
}
""")
    binary=root/("module"+ext)
    sp.run([os.environ.get("CC","gcc" if win else "cc"),"-shared","-fPIC",source,"-o",binary],check=True)
    spec=root/'data/plugin.yml';spec.parent.mkdir(); groups=[]
    def save():spec.write_text(json.dumps(dict(children=groups)))
    def add(app,directory,actions,**manifest):
        parent,local=app.split('.')
        folder=root/'plugins'/parent/directory
        folder.mkdir(parents=True)
        shutil.copy2(binary,folder)
        child=dict(id=local,path=directory,name=app,version='1',mode='resident',platform='windows' if win else 'linux',arch='x86_64',abi=1,entry=binary.name,actions=actions,**manifest)
        groups.append(dict(id=parent,name=parent,children=[child]));save()
    cap="sample.render.v1"
    queries=["sample.info.v1","sample.bad.v1"]
    add("fixture.client","opaque",{k:k for k in ("invoke","canread","direct","cycle","codes","query")},context=True)
    for providers in (0,1,2):
        if providers:
            name=["one","two"][providers-1]
            add(name+".renderer","folder-"+name,{"mark":"DIRECT","touched":"count","fail":"Fail"},
                provides={cap:"mark"},queries=queries,context=True)
        with sp.Popen([root/("plughelm"+exe), "--stdio"],stdin=sp.PIPE,stdout=sp.PIPE) as p:
            apps=json.loads(call(p,1,1))
            assert len(apps)==providers+1 and all(row["status"]=="ready" for row in apps),apps
            call(p,2,5,"fixture.client/invoke",providers==1)
            call(p,3,5,"fixture.client/query",providers==1)
            call(p,4,5,"fixture.client/cycle",False)
            call(p,5,5,"fixture.client/canread",providers>0)
            call(p,6,5,"fixture.client/direct",providers>0)
            if providers==1:
                original=spec.read_bytes()
                for n, state in enumerate(('restart','duplicate','missing'), 1):
                    temp=json.loads(original); children=temp['children'][1]['children']
                    if state=='restart':children[0]['version']='2'
                    elif state=='duplicate':children.append(dict(children[0],path='copy'))
                    else: temp['children'].pop()
                    spec.write_text(json.dumps(temp))
                    seq=7*n
                    rows=json.loads(call(p,seq,1))
                    statuses=[a['status'] for a in rows if a['id']=='one.renderer']
                    assert statuses=={'restart':['restart'],'duplicate':['duplicate']*2,'missing':[]}[state]
                    for i,route in enumerate(('one.renderer/mark','@sample.render.v1','fixture.client/query'),1):
                        call(p,seq+i,5,route,False)
                    spec.write_bytes(original)
                    assert any(a['id']=='one.renderer' and a['status']=='ready' for a in json.loads(call(p,seq+4,1)))
                    call(p,seq+5,5,'fixture.client/query')
                    call(p,seq+6,5,'@sample.render.v1')
                print('PASS refreshed routes: changed, duplicate, removed, restored; action and query')
            if providers==2:
                call(p,7,5,"one.renderer/touched")
                call(p,8,5,"two.renderer/touched",False)
                assert call(p,9,5,"@sample.render.v1",False)==b"ambiguous"
                call(p,10,5,"fixture.client/codes")
                assert call(p,11,5,"two.renderer/fail",False)==b"app_failed"
                call(p,12,4)
            else:
                call(p,28 if providers else 7,4)
            assert p.wait(8)==0
    print("PASS independent C context, direct action, read-only queries, missing/unique/ambiguous providers, cycle and cleanup")


if __name__=="__main__":
    with sandbox() as folder:
        exercise(Path(sys.argv[1]).resolve(),folder)
