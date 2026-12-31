"""Opt-in Windows integration test. Uses a fresh Manager and real GitHub fixture releases."""
import ctypes as c
from ctypes import wintypes as w
import json
from pathlib import Path
import shutil
import subprocess as sp
import sys
import time

app = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(app.parents[1] / 'core/test'))
from context import call, sandbox

user = c.windll.user32
send = user.SendMessageW
send.restype = c.c_ssize_t


def wait(fn, timeout=45):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if value := fn():
            return value
        time.sleep(.05)
    raise AssertionError(fn)


def window(pid):
    h = 0
    while h := user.FindWindowExW(0, h, '#32770', 'PlugHelm 更新'):
        owner = w.DWORD()
        user.GetWindowThreadProcessId(h, c.byref(owner))
        if owner.value == pid and user.IsWindowVisible(h):
            return h


def exercise(p, root):
    ids = iter(range(1, 100))
    def rpc(op, data='', ok=True):
        return call(p, next(ids), op, data, ok)
    def apps():
        return {a['id']:a for a in json.loads(rpc(1))}
    assert apps()['plughelm.update']['status'] == 'ready'
    pid = int(rpc(2))
    rpc(5, 'plughelm.update/settings')
    h = wait(lambda: window(pid), 4)
    def child(i):
        return user.GetDlgItem(h, i)
    def status():
        buf = c.create_unicode_buffer(1024)
        send(child(15), 13, len(buf), buf)
        return buf.value
    def rows():
        buf = c.create_unicode_buffer(65536)
        box = child(10)
        return [buf.value for i in range(send(box, 0x18b, 0, 0)) if send(box, 0x189, i, buf)>0]
    def button(i, expected):
        assert user.IsWindowEnabled(child(i))
        send(child(i), 0xf5, 0, 0)
        wait(lambda: expected in status() or '失败' in status())
        print(status(), rows(), flush=True)
        assert expected in status(), status()
    def select(version):
        i = next(i for i, s in enumerate(rows()) if 'demo.echo' in s and version in s)
        assert send(child(10), 0x186, i, 0) == i
    wait(lambda: '选择已安装' in status())
    user.PostMessageW(h, 16, 0, 0)
    wait(lambda: not window(pid))
    rpc(5, 'plughelm.update/install')
    assert wait(lambda: window(pid)) == h
    send(child(11), 12, 0, 'https://github.com/crli-idea/NetDesk')
    send(child(12), 0xf5, 0, 0)
    button(23, '找到')
    assert not user.IsWindowEnabled(child(26))
    # LB_ERR must never select the first candidate or start a download.
    assert send(child(10), 0x186, -1, 0) == -1
    button(25, '请选择版本')
    assert 'demo.echo' not in apps()
    select('0.1.1')
    button(25, '已安装 demo.echo 0.1.1')
    assert apps()['demo.echo']['status'] == 'ready'
    rpc(5, 'demo.echo/echo.0.1.1')
    home = root/'plugins/demo.echo'
    files = [home/name for name in ['config.yml', 'data/keep', 'logs/keep']]
    for f in files:
        f.parent.mkdir(exist_ok=True)
        f.write_bytes(b'keep: true')
    button(20, '找到')
    select('0.1.2')
    button(21, '已更新 demo.echo 0.1.2')
    rpc(5, 'demo.echo/echo.0.1.2')
    rpc(5, 'demo.echo/echo.0.1.1', False)
    assert apps()['demo.echo']['version'] == '0.1.2'
    assert all(f.read_bytes() == b'keep: true' for f in files)
    select('0.1.2')
    button(22, '已卸载 demo.echo')
    assert 'demo.echo' not in apps() and not (home/'app').exists()
    rpc(5, 'demo.echo/ping', False)
    assert all(f.read_bytes() == b'keep: true' for f in files)
    assert int(rpc(2)) == pid
    send(child(2), 0xf5, 0, 0)
    wait(lambda: not window(pid))
    rpc(4)
    assert p.wait(6) == 0 and not user.IsWindow(h)
    print('PASS GitHub discovery, install, hot update, uninstall, data preservation, dialog reuse and exit')


if __name__ == '__main__':
    build = Path(sys.argv[1]).resolve()
    with sandbox() as root:
        for name in ['plughelm.exe','plughelm-runtime.exe']:
            shutil.copy2(build/name, root)
        folder = root/'plugins/tools/update/app'
        folder.mkdir(parents=True)
        (folder.parents[1]/'group.yml').write_text('name: Tools')
        shutil.copy2(app/'plugin.yml',folder)
        shutil.copy2(build/'plughelm_update.dll',folder)
        (folder.parent/'config.yml').write_text('temp: scratch')
        with sp.Popen([root/'plughelm.exe', '--stdio'], cwd=root, stdin=sp.PIPE, stdout=sp.PIPE) as p:
            exercise(p, root)
        assert (folder.parent/'scratch').is_dir() and not list((folder.parent/'scratch').iterdir())
