"""Portable native ABI check: two independent modules, with no app or SDK checkout."""
from context import call, sandbox
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess as sp
import sys
import time

win = os.name=="nt"
exe = ".exe" if win else ""
ext = ".dll" if win else ".so"


def run(core, root):
    for binary in ("plughelm", "plughelm-runtime"):
        shutil.copy2(core / (binary + exe),root)
    appfile = root / "sample.c"
    appfile.write_text(r"""
#include <stdio.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
static char path[4096];
#ifdef _WIN32
__declspec(dllexport)
#endif
int32_t plughelm_v1(uint32_t op,const uint8_t *data,size_t len){
    if (op==1) {
        if(len>sizeof(path)-12)return 1;
        const uint8_t *sep=memchr(data,0,len);
        if(!sep || sep+1>=data+len)return 1;
        len=sep-data;memcpy(path,data,len);
        #ifdef _WIN32
        strcpy(path+len,"\\events.log");
#else
        strcpy(path+len,"/events.log");
#endif
    }
    if(op==2 && (len!=4 || memcmp(data,"ping",4)))return 1;
    FILE *f=fopen(path,"ab");
    if(!f)return 1;
    fprintf(f,"%u",op);
    return fclose(f);
}
""")
    lib = root / ("sample"+ext)
    sp.run([os.environ.get("CC","gcc" if win else "cc"),"-shared","-fPIC",appfile,"-o",lib],check=True)
    logs = []
    nested = root/"plugins"/"Team"/"Tools"
    nested.mkdir(parents=True)
    tree=root/'data'/'plugin.yml';tree.parent.mkdir()
    members=[]
    doc=dict(children=[dict(id='team',name='Team',path='Team',children=[dict(id='tools',path='Tools',name='Utilities',children=members)])])
    for suffix in ("a","b","incomplete","changed"):
        name = "team.tools."+suffix
        folder=nested/suffix; folder.mkdir()
        data=root/'data'/'Team'/'Tools'/suffix;data.mkdir(parents=True)
        logs.append(data/'events.log');(data/'config.yml').write_text('private: '+suffix)
        if suffix!='incomplete':shutil.copy2(lib,folder)
        platform = "other" if suffix == "changed" else sys.platform.replace("win32","windows")
        members.append(dict(id=suffix,name=name,version="1",platform=platform,arch="x86_64",abi=1,entry=lib.name,mode="resident",actions={"ping":"Ping"},metadata={"sample.origin":suffix}))
    tree.write_text(json.dumps(doc))
    binary = root / ("plughelm" + exe)
    assert not (root/"config.yml").exists()
    calls=[(1,""),(2,""),(5,"team.tools.a/ping"),(5,"team.tools.a/no"),(5,"team.tools.incomplete/ping"),(5,"team.tools.b/ping"),(2,""),(4,"")]
    frames=b"".join(struct.pack(">2sBBII",b"PH",1,op,i,len(text))+text.encode() for i,(op,text) in enumerate(calls,1))
    reply=sp.run([binary, "--stdio"],input=frames,stdout=sp.PIPE,check=True,timeout=20).stdout
    data=[]
    for seq,code in enumerate((128,128,128,255,255,128,128,128),1):
        tag,v,c,i,n=struct.unpack_from(">2sBBII",reply)
        assert (tag,v,c,i)==(b"PH",1,code,seq),(seq,reply)
        data.append(reply[12:12+n])
        reply=reply[12+n:]
    states={r["id"]:r["status"] for r in json.loads(data[0])}
    first = next(r for r in json.loads(data[0]) if r["id"] == "team.tools.a")
    assert first["folder"] == "a" and first["groups"] == [["Team", "Team"], ["Tools", "Utilities"]]
    assert states=={"team.tools.a":"ready","team.tools.b":"ready","team.tools.changed":"unsupported","team.tools.incomplete":"missing"},states
    assert {a["id"]:a["metadata"] for a in json.loads(data[0]) if "metadata" in a}=={
        "team.tools.a":{"sample.origin":"a"},"team.tools.b":{"sample.origin":"b"}}
    assert data[1]==data[6] and data[1].isdigit()
    assert [f.read_text() if f.exists() else "" for f in logs]==["123","123","",""]
    def statuses():
        query=struct.pack(">2sBBII",b"PH",1,1,1,0)
        result=sp.run([binary, "--stdio"],input=query,stdout=sp.PIPE,timeout=15,check=True)
        return json.loads(result.stdout[12:])
    shutil.copytree(nested/'a',nested/'other')
    def save():tree.write_text(json.dumps(doc))
    a=members.pop(0); save()
    assert {x['id'] for x in statuses()}==set(states)-{'team.tools.a'}
    members.append(a);save()
    assert len(statuses())==4
    for bad in [dict(a,id='new',path='A'),dict(a,path='other')]:
        members.append(bad);save();assert sum(i['status']=='duplicate' for i in statuses())==2
        members.pop()
    b=members[0];b['path']='../tools';save()
    assert next(i for i in statuses() if i['id']=='team.tools.b')['status']=='invalid'
    del b['path'];save()
    (nested/'a').rename(nested/'moved');a['path']='moved';save()
    assert next(i for i in statuses() if i['id']=='team.tools.a')['folder']=='moved'
    (nested/'moved').rename(nested/'a');del a['path'];save()
    tree_before=tree.read_text()
    def commit(expected,next):
        return sp.run([binary,'--commit-tree'],input=json.dumps(dict(expected=expected,next=next)).encode(),capture_output=True).returncode
    assert commit('stale',tree_before) and commit(tree_before,'{') and tree.read_text()==tree_before
    assert not commit(tree_before,tree_before+' ')
    with sp.Popen([binary,'--stdio'],stdin=sp.PIPE,stdout=sp.PIPE) as p:
        assert all(i['status']==states[i['id']] for i in json.loads(call(p,1,1)))
        second=sp.run([binary],input=b'',capture_output=True,timeout=8)
        assert second.returncode!=0 and b'already_running' in second.stderr
        members.append(dict(a,path='other'));save()
        assert sum(i['status']=='duplicate' for i in json.loads(call(p,2,1)))==2
        call(p,3,5,'team.tools.a/ping',False)
        members.pop();save();call(p,4,1);call(p,5,5,'team.tools.a/ping')
        members.pop();save();call(p,6,1);call(p,7,5,'team.tools.a/ping',False)
        call(p,8,4);assert p.wait(8)==0
    assert logs[0].read_text().endswith('123') and logs[0].with_name('config.yml').read_text()=='private: a'
    members.append(a);save();shutil.rmtree(root/'plugins')
    assert all(i['status'] in ('missing','unsupported') for i in statuses()) and logs[0].is_file()
    print("PASS concurrent session rejected, same-session duplicate and recovery, restart")
    print("PASS nested groups, move, duplicate rejection, private data, uninstall and package swap")
    print("PASS independent modules, no platform config, shared PID, shutdown")


if __name__=="__main__":
    with sandbox() as tmp:
        run(Path(sys.argv[1]).resolve(),Path(tmp))
