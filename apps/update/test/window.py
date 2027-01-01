"""Exercise the real dialog and callbacks against a disposable local tree only."""
import ctypes as c
import json
from pathlib import Path
import shutil
import struct
import subprocess as sp
import sys
import tempfile
import time
import yaml

u = c.windll.user32
u.SendMessageW.restype = c.c_ssize_t

def wait(test):
    until = time.monotonic() + 6
    while time.monotonic() < until:
        if value := test(): return value
        time.sleep(.05)
    raise AssertionError(test)

def call(p, i, op, text=''):
    buf = text.encode()
    p.stdin.write(struct.pack('>2sBBII',b'PH',1,op,i,len(buf))+buf)
    p.stdin.flush()
    _, _, code, seq, length = struct.unpack('>2sBBII',p.stdout.read(12))
    data = p.stdout.read(length)
    assert seq == i and code == 128, data
    return data

def find(pid):
    hwnd = 0
    while hwnd := u.FindWindowExW(0,hwnd,'#32770','安装与更新'):
        owner = c.c_ulong()
        u.GetWindowThreadProcessId(hwnd,c.byref(owner))
        if owner.value == pid and u.IsWindowVisible(hwnd): return hwnd

with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp); build = Path(sys.argv[1])
    for exe in ['plughelm.exe','plughelm-runtime.exe']: shutil.copy2(build/exe,root)
    app = root/'plugins/tools/update';app.mkdir(parents=True)
    spec = yaml.safe_load((Path(__file__).resolve().parents[1]/'plugin.yml').read_bytes())
    shutil.copy2(build/spec['entry'],app)
    (root/'data').mkdir()
    sibling = root/'plugins/tools/view';sibling.mkdir()
    shutil.copy2(build/'plughelm_control.dll',sibling/'view.dll')
    other = dict(id='view',name='Demo',entry='view.dll',version='1',platform='windows',arch='x86_64',mode='resident',abi=1,context=True,actions={},asset='view.zip')
    (root/'data/plugin.yml').write_text(json.dumps(dict(children=[dict(id='tools',name='Tools',children=[spec,other])])))
    with sp.Popen([root/'plughelm.exe','--stdio'],stdin=sp.PIPE,stdout=sp.PIPE,cwd=root) as p:
        try:
            rows=json.loads(call(p,1,1));assert rows[0]['status']=='ready',rows
            pid=int(call(p,2,2));call(p,3,5,'tools.update/settings')
            h=wait(lambda:find(pid))
            def item(i):return u.GetDlgItem(h,i)
            def button(i):u.SendMessageW(item(i),0xf5,0,0)
            def status():
                text=c.create_unicode_buffer(512);u.SendMessageW(item(21),13,512,text);return text.value
            wait(lambda:u.SendMessageW(item(11),0x1105,0,0)==3)
            button(15);button(16);wait(lambda:'检查更新' in status())
            button(15);button(17);wait(lambda:'没有' in status())
            button(14);wait(lambda:'3 项' in status() and u.IsWindowEnabled(item(11)))
            tree=item(11)
            parent=u.SendMessageW(tree,0x110a,0,0)
            first=u.SendMessageW(tree,0x110a,4,c.c_ssize_t(parent))
            second=u.SendMessageW(tree,0x110a,1,c.c_ssize_t(first))
            assert second and u.SendMessageW(tree,0x110b,9,c.c_ssize_t(second))
            u.PostMessageW(tree,256,32,1)
            u.PostMessageW(tree,257,32,0xc0000001)
            wait(lambda:u.SendMessageW(tree,0x1127,c.c_size_t(second),0xf000) & 0xf000 == 8192)
            private=root/'data/tools/view/config.yml'; private.write_text('keep: true')
            button(18)
            def confirmation():
                win=u.FindWindowW('#32770','确认操作'); owner=c.c_ulong()
                u.GetWindowThreadProcessId(win,c.byref(owner))
                if owner.value==pid and u.GetWindow(win,4)==h:return win
            popup=wait(confirmation)
            u.PostMessageW(popup,0x111,1,0)
            wait(lambda:'已完成' in status())
            assert not sibling.exists() and private.read_text()=='keep: true'
            assert [a['id'] for a in json.loads(call(p,4,1))]==['tools.update']
            u.SendMessageW(item(10),0x130c,1,0)
            u.PostMessageW(h,0x8002,10,0)
            wait(lambda:u.IsWindowVisible(item(12)));button(14);wait(lambda:'请输入' in status())
            u.SendMessageW(item(12),12,0,'invalid');button(14);wait(lambda:'GitHub' in status())
            u.PostMessageW(h,16,0,0);wait(lambda:not find(pid))
            call(p,5,5,'tools.update/settings');assert wait(lambda:find(pid))==h
            button(2);wait(lambda:not find(pid))
            print('PASS update window, local tree, check, select/clear, actions, two tabs, bad input, X, reuse and close')
        finally:
            p.stdin.close();assert p.wait(12)==0
