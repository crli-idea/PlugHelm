"""Run against a release manager. No installed plugins or personal configuration."""
import hashlib
import json
import os
from pathlib import Path
import queue
import shutil
import subprocess as sp
import sys
import tempfile
import threading
import time

if not __debug__:
    raise RuntimeError("Assertions required")
here = Path(__file__).resolve().parent
build = here.parents[1] / "target" / "test"
build.mkdir(exist_ok=True)
win = os.name == "nt"
env = os.environ.copy()
if win:
    env["PYTHONHOME"] = sys.base_prefix
    env["PATH"] = sys.base_prefix + os.pathsep + env["PATH"]


def install(name, mode="resident", js=False, **attrs):
    folder = plugins / name
    folder.mkdir()
    src = "fixture.js" if js else "fixture.py"
    target = folder / ("peer.exe" if win else "peer")
    if win:
        shutil.copy2(shutil.which("node") if js else sys.executable, target)
        shutil.copy2(here / src, folder)
    else:
        interpreter = shutil.which("node") if js else sys.executable
        target.write_bytes(f"#!{interpreter}\n".encode() + (here / src).read_bytes())
        target.chmod(0o755)
    manifest = dict(id=name, name=name, version="1.2.3", protocol=2, platforms=["windows", "linux"],
                    mode=mode, entry=target.name, args=[src] if win else [], commands={"echo": 1},
                    defaults={"n": 1})
    manifest.update(attrs)
    (folder / "plugin.yml").write_text(json.dumps(manifest), encoding="utf8")
    return folder


class Session:
    def __init__(self):
        self.child = sp.Popen([exe, "serve"], stdin=sp.PIPE, stdout=sp.PIPE, env=env, cwd=build)
        self.seq = 0
        self.lines = queue.Queue()
        self.pending = {}

        def read():
            for line in self.child.stdout:
                self.lines.put(json.loads(line))
            self.lines.put(None)
        threading.Thread(target=read, daemon=True).start()

    def send(self, op, plugin="", **kw):
        self.seq += 1
        msg = dict(id=self.seq, op=op, plugin=plugin, **kw)
        self.child.stdin.write(json.dumps(msg).encode() + b"\n")
        self.child.stdin.flush()
        return self.seq

    def result(self, seq, error=None, timeout=10):
        while seq not in self.pending:
            frame = self.lines.get(timeout=timeout)
            assert frame, ("unexpected EOF", self.child.poll())
            self.pending[frame["id"]] = frame
        frame = self.pending.pop(seq)
        assert frame.get("error") == error, (seq, error, frame)
        return frame.get("result")

    def do(self, op, plugin="", error=None, **kw):
        return self.result(self.send(op, plugin, **kw), error)

    def __enter__(self):
        return self

    def __exit__(self, exc, *_):
        if not exc:
            assert self.do("exit")["exited"]
        self.child.stdin.close()
        assert self.child.wait(12) == 0


def check():
    digest = hashlib.sha256(exe.read_bytes()).digest()
    assert json.loads(sp.check_output([exe], timeout=5)) == []
    assert not config.exists() and not plugins.exists()
    plugins.mkdir()
    with Session() as s:
        assert s.do("list") == [] and not config.exists()
        print("PASS empty base, no directory or empty directory")
        a = install("alpha", validate=True)
        js = bool(shutil.which("node"))
        b = install("beta", "demand", js)
        assert len(s.do("refresh")) == 2
        assert not (a / "created").exists()
        s.do("start", "alpha", error="disabled")
        assert not s.do("preview", "alpha", patch={"n": 3})["verified"]
        s.do("commit", "alpha", revision=0, patch={"n": 3}, error="validation_required")
        assert not config.exists()
        assert s.do("stage", "alpha", revision=0, patch={"n": 3})["pending"]
        assert s.do("enable", "alpha", revision=1)["revision"] == 2
        assert not (a / "created").exists()
        first = s.do("start", "alpha")
        assert first["ready"] and first["revision"] == 3
        assert s.do("start", "alpha") == first
        assert s.do("call", command="echo", params="hello") == ["hello", {"n": 3}]
        config.write_bytes(b"# header\nhost:\n  extra: 9  # stay\n" + config.read_bytes())
        old = config.read_bytes()
        s.do("commit", "alpha", revision=3, patch={"n": -1}, error="invalid_settings")
        assert config.read_bytes() == old
        x = s.send("commit", "alpha", revision=3, patch={"n": 4})
        y = s.send("enable", "beta", revision=0)
        assert s.result(x)["applied"] == 4 and s.result(y)["revision"] == 1
        s.do("commit", "alpha", revision=3, patch={"n": 9}, error="conflict")
        assert config.read_bytes().startswith(b"# header\nhost:\n  extra: 9  # stay")
        assert not (b / "created").exists()
        s.do("call", command="echo", error="choose_provider:alpha,beta")
        assert s.do("call", "beta", command="echo", params=2) == [2, {"n": 1}]
        assert s.do("commit", "beta", revision=1, patch={"n": 5})["applied"] == 2
        assert s.do("call", "beta", command="echo") == [None, {"n": 5}]
        s.do("call", "beta", command="stop", error="unsupported_command")
        print("PASS discovery, disabled, startup, routing, CAS, YAML comments, reload; peers:",
              "Python + JavaScript" if js else "Python")
        faults(s, a)
        assert s.do("stop", "alpha")["stopped"]
        assert s.do("stop", "alpha")["stopped"]
        assert (a / "clean").exists()
        s.do("call", "alpha", command="echo", error="stopped")
        assert s.do("start", "alpha")["instance"] != first["instance"]
        s.do("disable", "alpha", revision=4)
        a.rename(root / "removed")
        s.do("refresh")
        assert s.do("status", "alpha")["unavailable"] == "missing_plugin"
        assert s.do("config", "alpha")["node"]["settings"]["n"] == 4
        bad_manifests(s)
        solo = install("solo", "once")
        s.do("refresh")
        s.do("enable", "solo", revision=0)
        assert s.do("call", "solo", command="echo", params=7)[0] == 7
        assert (solo / "clean").exists() and s.do("status", "solo")["state"] == "stopped"
    assert (b / "clean").exists() and hashlib.sha256(exe.read_bytes()).digest() == digest
    print("PASS restart, shutdown, plugin removal, config retained, host digest unchanged")
    routing()
    recovery()


def routing():
    install("caller", commands={"ask": 1}, uses={"echo": 1, "ask": 1})
    install("other", commands={"ask": 1}, uses={"ask": 1})
    with Session() as s:
        for name in ("caller", "other"):
            s.do("enable", name, revision=0)
            s.do("start", name)
        s.do("start", "beta")
        def ask(cmd, params=None):
            return s.do("call", "caller", command="ask", params=dict(command=cmd, params=params))
        assert ask("echo") == {"error": "denied"}
        assert ask("enable") == {"error": "undeclared"}
        s.do("grant", "caller", command="echo", provider="beta", revision=1)
        assert ask("echo", 83)["result"][0] == 83
        s.do("revoke", "caller", command="echo", revision=2)
        assert ask("echo") == {"error": "denied"}
        s.do("grant", "caller", command="ask", provider="other", revision=3)
        s.do("grant", "other", command="ask", provider="caller", revision=1)
        assert ask("ask", dict(command="ask"))["result"] == {"error": "cycle"}
        s.do("stop", "other")
        assert ask("ask") == {"error": "not_ready"}
        s.do("disable", "caller", revision=4)
        s.do("disable", "other", revision=2)
    print("PASS bidirectional calls, declaration, grant, revoke, cycle, stopped provider")


def bad_manifests(s):
    install("copy-one", id="duplicate")
    install("copy-two", id="duplicate")
    install("unsupported", platforms=["linux" if win else "windows"])
    install("escape", entry="../beta/peer")
    install("legacy", protocol=1)
    install("future", protocol=3)
    install("broken", unexpected=True)
    denied = {r["id"]: r.get("unavailable") for r in s.do("refresh")}
    for name, error in (("duplicate", "duplicate_id"), ("unsupported", "unsupported_platform"),
                        ("escape", "invalid_entry"), ("legacy", "incompatible"), ("future", "incompatible"), ("broken", "invalid_manifest")):
        assert denied[name] == error
        s.do("enable", name, revision=0, error=error)
    assert not any((p / "created").exists() for p in plugins.iterdir() if p.name != "beta")
    print("PASS duplicate, platform, invalid entry, protocol, unknown fields")


def recovery():
    p = install("persist")
    cmd = [exe, "request", json.dumps(dict(op="enable", plugin="persist", revision=0))]
    sp.run(cmd, check=True, timeout=6, capture_output=True)
    assert not (p / "created").exists()
    with Session() as s:
        assert s.do("start", "persist")["ready"]
        assert sp.run(cmd, timeout=4, capture_output=True).returncode != 0
        failed = s.do("commit", "persist", patch={"reject": True}, revision=1)
        assert failed == {"saved": 2, "applied": 1, "pending": False, "error": "plugin:refused"}
        assert s.do("commit", "persist", patch={"reject": False}, revision=2)["applied"] == 3
        old = config.read_bytes()
        invalid = old + b"\nplugins: {}\n"
        config.write_bytes(invalid)
        problem = s.send("commit", "persist", revision=3)
        result = s.lines.get(timeout=3)
        assert result["id"] == problem and result["error"].startswith("invalid_yaml")
        assert config.read_bytes() == invalid
        assert s.do("stop", "persist")["stopped"]
        config.write_bytes(old)
    with Session() as s:
        for _ in range(100):
            if s.do("status", "persist")["state"] == "ready":
                break
            time.sleep(0.03)
        assert s.do("call", "persist", command="echo")[1]["reject"] is False
        s.do("call", "persist", command="echo", params="crash", error="disconnected")
        assert s.do("status", "persist")["state"] == "stopped"
        assert s.do("restart", "persist")["ready"]
        (p / "slow-stop").touch()
        blocked = s.send("stop", "persist")
        assert s.result(s.send("call", "beta", command="echo"), timeout=2)
        s.result(blocked, "unclean_exit")
        assert s.do("status", "persist")["state"] == "stopped"
    print("PASS one writer, save vs apply, invalid YAML, restart, crash, hung stop")


def faults(s, a):
    slow = s.send("call", "alpha", command="echo", params="delay")
    assert s.result(s.send("call", "beta", command="echo"), timeout=2)[1] == {"n": 5}
    s.result(slow, "timeout")
    assert s.do("call", "alpha", command="echo", params="next")[0] == "next"
    s.do("call", "alpha", command="echo", params="overflow", error="invalid_frame")
    assert s.do("status", "alpha")["state"] == "stopped"
    (a / "wrong").touch()
    s.do("start", "alpha", error="invalid_reply")
    (a / "wrong").unlink()
    (a / "hang").touch()
    blocked = s.send("start", "alpha")
    time.sleep(0.2)
    assert s.result(s.send("call", "beta", command="echo"), timeout=2)
    s.do("stop", "alpha")
    s.result(blocked, "cancelled")
    (a / "hang").unlink()
    s.do("start", "alpha")
    print("PASS slow peer isolation, stale reply, oversized frame, wrong instance, start cancellation")


with tempfile.TemporaryDirectory(dir=build) as tmp:
    root = Path(tmp)
    exe = Path(shutil.copy2(Path(sys.argv[1]).resolve(), root))
    plugins = root / "plugins"
    config = root / "config.yml"
    check()
