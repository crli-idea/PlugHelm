"""Test both OS transports using a disposable, explicitly authorized executable."""
import json, os, shutil, socket, subprocess as sp, sys, tempfile
from pathlib import Path

def send(root, request):
    if os.name == "nt":
        key = 0xcbf29ce484222325
        for b in ("\\\\?\\" + str(root)).lower().encode():
            key = ((key ^ b) * 0x100000001b3) & 0xffffffffffffffff
        channel = open(r"\\.\pipe\plughelm-" + format(key, '016x'), 'r+b', buffering=0)
    else:
        stream = socket.socket(socket.AF_UNIX)
        stream.settimeout(10)
        key = 0xcbf29ce484222325
        for b in os.fsencode(root):
            key = ((key ^ b) * 0x100000001b3) & 0xffffffffffffffff
        stream.connect(f"\0plughelm-{os.getuid()}-{key:016x}")
        channel = stream.makefile("rwb")
    with channel:
        channel.write((request + "\n").encode())
        channel.flush()
        print(channel.readline().decode().strip())

if sys.argv[1] == "client":
    send(Path(sys.argv[2]),sys.argv[3])
    sys.exit()

manager = Path(sys.argv[1]).resolve()
env = {**os.environ,"PYTHONHOME":sys.base_prefix, "PATH":sys.base_prefix+os.pathsep+os.environ["PATH"]}
build = Path(__file__).resolve().parents[2] / "target/test"
build.mkdir(parents=True,exist_ok=True)
with tempfile.TemporaryDirectory(dir=build) as tmp:
    root = Path(tmp).resolve()
    for name in ["editor","untrusted","target"]:
        pkg=root/"plugins"/name
        pkg.mkdir(parents=True)
        binary = pkg/Path(sys.executable).name
        shutil.copy2(sys.executable,binary)
        manifest=dict(id=name,name=name,version="1.0.0",protocol=2,platforms=["windows","linux"],mode="demand",entry=binary.name)
        (pkg/"plugin.yml").write_text(json.dumps(manifest))
    with sp.Popen([manager,"--root",root,"serve","--local"],stdin=sp.PIPE,stdout=sp.PIPE,text=True) as host:
        def admin(op, **kw):
            host.stdin.write(json.dumps(dict(op=op,id=1,plugin="editor",**kw))+"\n")
            host.stdin.flush()
            return json.loads(host.stdout.readline())["result"]
        def local(op,who="editor",**kw):
            cli=root/"plugins"/who/binary.name
            data=json.dumps(dict(op=op,id=2,**kw))
            return json.loads(sp.check_output([cli,__file__,"client",root,data],env=env,timeout=12))
        try:
            admin("enable",revision=0)
            assert local("list")["error"]=="denied"
            admin("access",revision=1,patch={"list":["*"],"commit":["target/n"]})
            assert len(local("list")["result"])==3
            assert local("list","untrusted")["error"]=="denied"
            assert local("exit")["error"]=="denied"
            assert local("access")["error"]=="denied"
            def write(patch):
                return local("commit",plugin="target",revision=0,patch=patch)
            assert write({"other":1})["error"]=="denied"
            assert write({"n":1})["result"]["saved"]==1
            assert write({"n":2})["error"]=="conflict"
            admin("access",revision=2,patch={})
            assert local("list")["error"]=="denied"
            print("PASS local: client identity, field scope, revision, revocation, denied escalation")
        finally:
            admin("exit")
            assert host.wait(10)==0
