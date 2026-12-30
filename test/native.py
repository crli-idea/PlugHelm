"""Portable native ABI check: two independent modules, with no app or SDK checkout."""
from context import call
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess as sp
import sys
import tempfile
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
        memcpy(path,data,len);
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
    policy = {}
    logs = []
    nested = root/"plugins"/"Team"/"Tools"
    nested.mkdir(parents=True)
    for group in [nested.parent, nested]:
        (group/"group.yml").write_text("name: "+group.name)
    for suffix in ("a","b","disabled","changed"):
        name = "test."+suffix
        home = nested/suffix
        folder = home/"app"
        folder.mkdir(parents=True)
        data = home/"data"
        data.mkdir(parents=True)
        logs.append(data/"events.log")
        (home/"config.yml").write_text("private: "+suffix)
        shutil.copy2(lib,folder)
        path = folder/"plugin.yml"
        path.write_text(json.dumps(dict(id=name,name=name,version="1",platform=sys.platform.replace("win32","windows"),
                                        abi=1,entry=lib.name,mode="resident",actions={"ping":"Ping"},metadata={"sample.origin":suffix})))
        if suffix != "disabled":
            policy[name]=dict(manifest=hashlib.sha256(path.read_bytes()).hexdigest(),
                              module=hashlib.sha256(lib.read_bytes()).hexdigest())
        if suffix == "changed":
            path.write_text(path.read_text()+"\n")
    (root/"config.yml").write_text(json.dumps(dict(enabled=policy)))
    binary = root / ("plughelm" + exe)
    assert sp.run([binary,"--run"],capture_output=True,timeout=8).returncode != 0
    assert not any(f.exists() for f in logs)
    print("PASS standalone without exit grant does not run any module")
    calls=[(1,""),(2,""),(5,"test.a/ping"),(5,"test.a/no"),(5,"test.disabled/ping"),(5,"test.b/ping"),(2,""),(4,"")]
    frames=b"".join(struct.pack(">2sBBII",b"PH",1,op,i,len(text))+text.encode() for i,(op,text) in enumerate(calls,1))
    reply=sp.run([root/("plughelm"+exe)],input=frames,stdout=sp.PIPE,check=True,timeout=20).stdout
    data=[]
    for seq,code in enumerate((128,128,128,255,255,128,128,128),1):
        tag,v,c,i,n=struct.unpack_from(">2sBBII",reply)
        assert (tag,v,c,i)==(b"PH",1,code,seq),(seq,reply)
        data.append(reply[12:12+n])
        reply=reply[12+n:]
    states={r["id"]:r["status"] for r in json.loads(data[0])}
    assert states=={"test.a":"ready","test.b":"ready","test.changed":"untrusted","test.disabled":"disabled"},states
    assert {a["id"]:a["metadata"] for a in json.loads(data[0]) if "metadata" in a}=={
        "test.a":{"sample.origin":"a"},"test.b":{"sample.origin":"b"}}
    assert data[1]==data[6] and data[1].isdigit()
    assert [f.read_text() if f.exists() else "" for f in logs]==["123","123","",""]
    def statuses():
        query=struct.pack(">2sBBII",b"PH",1,1,1,0)
        result=sp.run([root/("plughelm"+exe)],input=query,stdout=sp.PIPE,timeout=15,check=True)
        return json.loads(result.stdout[12:])
    moved=root/"plugins"/"renamed"
    (nested/"a").rename(moved)
    shutil.copytree(moved/"app",nested/"b"/"data"/"app")
    assert {p["id"]:p["status"] for p in statuses()}==states
    duplicate=nested/"copy"
    shutil.copytree(moved/"app",duplicate/"app")
    conflict=[p for p in statuses() if p["id"]=="test.a"]
    assert len(conflict)==2 and all(p["status"]=="duplicate" and "metadata" not in p and not p["actions"] for p in conflict)
    shutil.rmtree(duplicate/"app")
    (moved/"app").rename(root/"old-version")
    assert not any(p["id"]=="test.a" for p in statuses())
    shutil.copytree(root/"old-version",moved/"app")
    assert {p["id"]:p["status"] for p in statuses()}==states
    assert (moved/"config.yml").read_text()=="private: a"
    assert (moved/"data"/"events.log").read_text()=="1231313"
    with sp.Popen([binary], stdin=sp.PIPE, stdout=sp.PIPE) as p:
        assert any(app["id"]=="test.a" and app["status"]=="ready" for app in json.loads(call(p,1,1)))
        second=sp.run([binary], input=b"",capture_output=True,timeout=8)
        assert second.returncode != 0 and b"already_running" in second.stderr, second
        shutil.copytree(moved/"app",duplicate/"app")
        conflict=[a for a in json.loads(call(p,2,1)) if a["id"]=="test.a"]
        assert len(conflict)==2 and all(a["status"]=="duplicate" and "metadata" not in a and not a["actions"] for a in conflict)
        shutil.rmtree(duplicate/"app")
        assert any(a["id"]=="test.a" and a["status"]=="ready" for a in json.loads(call(p,3,1)))
        call(p,4,5,"test.a/ping")
        call(p,5,4)
        assert p.wait(8)==0
    assert (moved/"data"/"events.log").read_text()=="1231313123"
    assert {a["id"]:a["status"] for a in statuses()}==states
    print("PASS concurrent session rejected, same-session duplicate and recovery, restart")
    print("PASS nested groups, move, duplicate rejection, private data, uninstall and package swap")
    if win:
        # Windows can briefly retain the image section after process exit.
        for entry in root.glob("*.exe"):
            for attempt in range(30):
                try:
                    entry.unlink()
                    break
                except PermissionError:
                    time.sleep(.05)
    print("PASS independent modules, explicit trust, authorization, shared PID, shutdown")


if __name__=="__main__":
    base=Path(__file__).resolve().parents[1]/"target/test"
    base.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(dir=base) as tmp:
        run(Path(sys.argv[1]).resolve(),Path(tmp))
