"""Install a chosen public release into an empty, isolated plugin set.

Usage: repository.py BUILD REPOSITORY CHOICE EXPECTED_ID
CHOICE is the signed App ID or an ordinary ZIP filename. No target is preapproved.
"""
import ctypes as c
import json
import shutil
import subprocess as sp
import sys
import tempfile
import time
from pathlib import Path

from check import APP, HERE, call, digest, u


def find(pid, cls, title):
    h = 0
    while h := u.FindWindowExW(0, h, cls, title):
        owner = c.c_ulong()
        u.GetWindowThreadProcessId(h, c.byref(owner))
        if pid == owner.value:
            return h


def field(h, i):
    buf = c.create_unicode_buffer(512)
    u.SendMessageW(u.GetDlgItem(h, i), 13, len(buf), buf)
    return buf.value


def wait(predicate, seconds=10, detail=None):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if result := predicate():
            return result
        time.sleep(.05)
    raise AssertionError(detail() if detail else predicate)


def exercise(root, build, source, choice, expected):
    for name in ("plughelm.exe", "plughelm-runtime.exe"):
        shutil.copy2(build / name, root)
    folder = root / "plugins" / "installer" / "app"
    folder.mkdir(parents=True)
    manifest = Path(shutil.copy2(HERE / "plugin.yml", folder))
    dll = Path(shutil.copy2(build / "plughelm_update.dll", folder))
    grant = dict(access=["list", "lifecycle", "call"], manifest=digest(manifest), module=digest(dll))
    policy = json.dumps({"enabled": {APP: grant}})
    (root / "config.yml").write_text(policy)

    with sp.Popen([root / "plughelm.exe"], stdin=sp.PIPE, stdout=sp.PIPE) as proc:
        try:
            pid = int(call(proc, 1, 2))
            call(proc, 2, 5, APP + "/settings")
            h = wait(lambda: find(pid, "#32770", "安装与更新 · PlugHelm"))
            wait(lambda: u.IsWindowVisible(h))

            def send(i, msg, w=0, l=0):
                return u.SendMessageW(u.GetDlgItem(h, i), msg, w, l)

            def status():
                return field(h, 18)

            send(28, 0xf5)
            wait(lambda: u.IsWindowVisible(u.GetDlgItem(h, 29)) and "粘贴仓库" in status())
            send(12, 12, 0, source)
            assert field(h, 12) == source
            send(20, 0xf5)
            wait(lambda: send(29, 0x146) > 0, 25, status)
            i = send(29, 0x158, -1, choice)
            assert i >= 0, (choice, field(h, 18))
            send(29, 0x14e, i)
            assert field(h, 29) == choice
            send(16, 0xf5)
            wait(lambda: "已安装" in status() or "需授权" in status(), 30, status)
            assert "已安装" in status() and "SHA-256" in status(), status()
            stage = folder.parent / "data/outbox" / expected
            files = {f.name: digest(f) for f in stage.iterdir()}
            assert "plugin.yml" in files
        finally:
            call(proc, 3, 4)
            assert proc.wait(12) == 0

    assert (root / "config.yml").read_text() == policy
    installed = root / "plugins" / ("installed-" + expected) / "app"
    assert {f.name: digest(f) for f in installed.iterdir()} == files
    assert (folder.parent / "data/packages" / expected / "result").read_text() == "installed"
    with sp.Popen([root / "plughelm.exe"], stdin=sp.PIPE, stdout=sp.PIPE) as proc:
        try:
            rows = json.loads(call(proc, 1, 1))
            assert next(a for a in rows if a["id"] == expected)["status"] == "disabled"
        finally:
            call(proc, 2, 4)
            assert proc.wait(12) == 0
    print("PASS selected release, no target mapping, installed SHA-256, disabled on restart")


if __name__ == "__main__":
    build = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(dir=build.parent) as tmp:
        exercise(Path(tmp), build, *sys.argv[2:])
