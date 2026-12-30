"""Exercise the actual Update worker with a broken DLL and interrupted directory switches."""
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile
import zipfile
import yaml
from check import APP, HERE, call, digest, wait


def files(root):
    return {f.name: digest(f) for f in root.iterdir()}


def exercise(root, build):
    for binary in ("plughelm.exe", "plughelm-runtime.exe"):
        shutil.copy2(build / binary, root)
    home = root / "plugins" / "worker"
    leaf = root / "plugins" / "demo"
    active = leaf / "app"
    feed = root / "releases"
    cache = home / "data" / "packages" / "fixture.tool"
    for folder in (home / "app", active, feed):
        folder.mkdir(parents=True)
    manifest = Path(shutil.copy2(HERE / "plugin.yml", home / "app"))
    module = Path(shutil.copy2(build / "plughelm_update.dll", home / "app"))
    item = "fixture.tool"
    src = root / "sample.c"
    src.write_text("__declspec(dllexport) int plughelm_v1(unsigned op,void *p,unsigned long long n){return op==1 && FAIL;}")
    spec = dict(id=item, platform="windows", abi=1, name="Demo", entry="app.dll",
                mode="resident", actions={"ping":"Ping"})
    def make(dest, version, fail):
        sp.run([os.environ.get("CC","gcc"), "-shared", str(src), "-DFAIL="+str(fail),
                "-o", dest/"app.dll"], check=True)
        (dest / "plugin.yml").write_text(json.dumps(dict(spec,version=version)))
        return files(dest)
    old = make(active,"1.0.0",0)
    new = make(feed,"2.0.0",1)
    with zipfile.ZipFile(feed/"package.zip","w") as z:
        for name in new:
            z.write(feed/name,name)
    settings = home/"config.yml"
    settings.write_text(yaml.safe_dump(dict(sources={item:dict(source=str(feed),interval_hours=1,automatic=True)})))
    policy = {APP:dict(manifest=digest(manifest),module=digest(module),access=["list","lifecycle"],targets={item:"demo"}),
              item:dict(manifest=old["plugin.yml"],module=old["app.dll"],identities=[new["plugin.yml"]+"/"+new["app.dll"]])}
    config = json.dumps(dict(enabled=policy)).encode()
    (root/"config.yml").write_bytes(config)
    (leaf/"config.yml").write_text("private: untouched")
    def run(done):
        with sp.Popen([root/"plughelm.exe"],stdin=sp.PIPE,stdout=sp.PIPE) as p:
            pid = call(p,1,2)
            wait(done)
            rows = json.loads(call(p,2,1))
            assert next(r for r in rows if r["id"]==item)["status"]=="ready",rows
            assert files(active)==old
            call(p,3,5,item+"/ping")
            assert pid == call(p,4,2)
            call(p,5,4)
            assert p.wait(8)==0
        assert (leaf/"config.yml").read_text()=="private: untouched"
        assert (root/"config.yml").read_bytes()==config
    run(lambda: (cache/"rejected").is_dir() and not (cache/"plan").exists() and active.is_dir())
    assert files(cache/"rejected")==new
    print("PASS failed START restores old package and route in the same Runtime")
    settings.write_text("sources: {}")
    for moved in (False, True):
        record = cache/"plan"
        record.write_text(json.dumps(dict(target="demo",running=True,old=old,next=new)))
        active.rename(cache/"old")
        if moved:
            shutil.copytree(cache/"rejected",active)
        run(lambda: not record.exists())
        assert (cache/"result").read_text()=="restored"
    print("PASS interrupted before/after switch restored by Update; configuration preserved")


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:
        exercise(Path(tmp).resolve(),Path(sys.argv[1]).resolve())
