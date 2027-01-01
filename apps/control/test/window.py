"""Windows UI test. Pass the folder with independently built binaries."""
import ctypes as c
import json
import yaml
import os
from pathlib import Path
import shutil
import struct
import subprocess as sp
import sys
import tempfile
import time

u = c.windll.user32
u.SetProcessDPIAware()
u.FindWindowW.restype = c.c_void_p
u.GetDlgItem.restype = c.c_void_p


def wait(fn, timeout=8):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = fn()
        if value:
            return value
        time.sleep(.02)
    raise AssertionError(fn)


def find(title, runtime):
    h = None
    u.FindWindowExW.restype = c.c_void_p
    while h := u.FindWindowExW(0, c.c_void_p(h), "#32770", title):
        pid = c.c_ulong()
        u.GetWindowThreadProcessId(c.c_void_p(h),c.byref(pid))
        if pid.value == runtime and u.IsWindowVisible(c.c_void_p(h)):
            return c.c_void_p(h)


def child(i):
    h = c.c_void_p(u.GetDlgItem(main, i))
    assert h
    return h


def text(i):
    buf = c.create_unicode_buffer(512)
    u.SendMessageW(child(i), 13, 512, buf)
    return buf.value


def click(i):
    h = child(i)
    assert u.IsWindowVisible(h) and u.IsWindowEnabled(h), (i, text(i))
    u.SendMessageW(h, 0xf5, 0, 0)
    time.sleep(.05)


def check_hits(*ids):
    from ctypes import wintypes as w
    u.WindowFromPoint.restype=c.c_void_p
    u.SetWindowPos(main,c.c_void_p(-1),0,0,0,0,19)
    try:
        for i in ids:
            r=w.RECT()
            assert u.GetWindowRect(child(i),c.byref(r))
            at=w.POINT((r.left+r.right)//2,(r.top+r.bottom)//2)
            # Z order and the first composited frame may settle after SetWindowPos.
            expected = child(i).value
            try:
                wait(lambda: u.WindowFromPoint(at) == expected, 1)
            except AssertionError as error:
                raise AssertionError(("obstructed control", i, expected, u.WindowFromPoint(at))) from error
    finally:
        u.SetWindowPos(main,c.c_void_p(-2),0,0,0,0,19)


def real(root, runtime):
    wait(lambda:"共 1 个应用" in text(15))
    assert text(14)=="control"
    assert text(13)=="应用管理" and text(18)=="运行中" and text(16).startswith("版本 ")
    assert not u.GetDlgItem(main,26)
    from ctypes import wintypes as w
    def size(hwnd):
        rect = w.RECT()
        assert u.GetWindowRect(hwnd, c.byref(rect))
        return rect.right - rect.left, rect.bottom - rect.top

    assert u.SendMessageW(child(24), 0x1304, 0, 0) == 2
    assert not u.GetDlgItem(main,41)
    assert text(100) == "管理窗口设置"
    before = size(main)
    tree_size = size(child(10))
    u.SendMessageW(main, 0x20A, (120 << 16) | 8, 0)
    assert size(child(10))[0] > tree_size[0]
    u.SendMessageW(main, 0x20A, (-120 << 16) | 8, 0)
    assert max(abs(x - y) for x, y in zip(size(main), before)) <= 2
    button_size = size(child(2))
    assert u.SetWindowPos(main, 0, 0, 0, before[0] + 72, before[1] + 48, 22)
    wait(lambda: size(child(10))[1] > tree_size[1] + 20)
    assert size(child(2)) == button_size and text(14) == "control"
    assert u.SetWindowPos(main, 0, 0, 0, *before, 22)
    print("PASS zoom, resize, tree growth, selection and fixed-size footer")
    check_hits(10,100,20,21,22,25,2)
    for kind in (0, 1):
        assert u.SendMessageW(main, 0x7f, kind, 0)
    click(22)
    wait(lambda: str(runtime) in text(15))
    u.SendMessageW(child(24),256,0x27,0)
    wait(lambda:u.IsWindowVisible(child(30)) and not u.IsWindowVisible(child(10)))
    assert u.SendMessageW(child(30), 0x18b, 0, 0) == 2
    check_hits(30,31)
    click(31)
    wait(lambda:not u.IsWindowEnabled(child(31)))
    u.SendMessageW(child(24),256,0x25,0)
    wait(lambda:u.IsWindowVisible(child(10)))
    click(25)
    about = wait(lambda: find("关于 PlugHelm", runtime))
    u.PostMessageW(about, 16, 0, 0)
    wait(lambda: not u.IsWindow(about))
    print("PASS icons, independent startup, probe, history, clear, about")
    click(21)
    wait((root/"plugins").is_dir)
    sp.run(["powershell","-NoProfile","-Command", """
        $shell = New-Object -ComObject Shell.Application
        for ($i = 0; $i -lt 40; $i++) {
            foreach ($window in $shell.Windows()) {
                if ($window.Document.Folder.Self.Path -eq $env:PH_FOLDER) {
                    $window.Quit()
                    exit 0
                }
            }
            Start-Sleep -Milliseconds 150
        }
        exit 1
    """], env=dict(os.environ,PH_FOLDER=str(root/"plugins")),check=True,timeout=15)
    file=root/'data/plugin.yml'
    original=file.read_bytes()
    doc=json.loads(original);doc['children'].append(dict(id='broken',name='broken'));file.write_text(json.dumps(doc))
    click(20)
    wait(lambda:"共 2 个应用" in text(15))
    select(tree(10))
    wait(lambda: "清单无效" in text(18))
    assert not u.IsWindowVisible(child(100))
    file.write_bytes(original)
    u.PostMessageW(main, 256, 0x74, 0)
    wait(lambda: "共 1 个应用" in text(15))
    print("PASS open directory, invalid manifest, refresh, F5, same Manager")


def request(proc, seq, op, text=""):
    data = text.encode()
    proc.stdin.write(struct.pack(">2sBBII",b"PH",1,op,seq,len(data))+data)
    proc.stdin.flush()
    header = proc.stdout.read(12)
    tag, version, status, number, length = struct.unpack(">2sBBII",header)
    body = proc.stdout.read(length)
    assert (tag,version,status,number)==(b"PH",1,128,seq),body
    return body


def tree(message, w=0, l=0):
    u.SendMessageW.restype = c.c_ssize_t
    return u.SendMessageW(child(10), 0x1100+message, c.c_size_t(w), c.c_ssize_t(l))


def select(node):
    assert node and tree(11, 9, node)
    assert tree(10, 9) == node


def double(row, level=0, posted=False):
    x = tree(6)*(level+1)+6
    y = tree(28)*(2*row+1)//2
    send = u.PostMessageW if posted else u.SendMessageW
    for msg in (513,514,515,514):
        send(child(10), msg, int(msg != 514), (y << 16) | x)
    time.sleep(.08)


def preferences(root, runtime):
    state = root/"data"/"renamed"/"window-dpi"
    opened = lambda: find("管理窗口设置", runtime)
    assert not opened()
    double(0, posted=True)
    dlg = wait(opened)
    def control(i):
        return c.c_void_p(u.GetDlgItem(dlg,i))
    def choose(i):
        assert u.SendMessageW(control(41), 0x14e, i, 0) == i
    def selected():
        return u.SendMessageW(control(41), 0x147, 0, 0)
    def press(i):
        assert u.IsWindowVisible(control(i))
        u.SendMessageW(control(i), 0xf5, 0, 0)
    def reopen():
        wait(lambda:u.IsWindowEnabled(child(100)))
        click(100)
        assert wait(opened).value == dlg.value
    msg = c.create_unicode_buffer(128)
    u.SendMessageW(control(42),13,128,msg)
    assert "不可用" in msg.value and selected() == 0
    choose(2)
    reopen()
    assert selected()==2
    press(2)
    wait(lambda: not opened())
    assert not state.exists()
    for index, expected in [(2, u.GetDpiForWindow(main)), (1, 0), (0, -1)]:
        reopen()
        choose(index)
        press(1)
        wait(lambda: not opened())
        assert int(state.read_text())==expected
    reopen()
    choose(1)
    press(43)
    assert selected()==0
    choose(1)
    u.PostMessageW(dlg,16,0,0)
    wait(lambda: not opened())
    reopen()
    assert selected()==0 and int(state.read_text())==-1
    press(2)
    wait(lambda: not opened())
    print("PASS settings button and double-click, reuse, preserve draft, cancel, OK, reset and X")
    return dlg


def groups(root):
    file=root/'data/plugin.yml';doc=json.loads(file.read_bytes())
    for directory in ('office/shared','tools/shared','tools/inner/photos'):
        parent=doc
        for name in directory.split('/'):
            node=next((c for c in parent['children'] if c['id']==name),None)
            if not node:
                node=dict(id=name,name=name,children=[]);parent['children'].append(node)
            parent=node
        parent['children'].append(dict(id='leaf',name='leaf',version='1',platform='windows',mode='resident',abi=1,entry='view.dll',actions={}))
    file.write_text(json.dumps(doc))
    click(20)
    wait(lambda:tree(5)==10)
    office = tree(10,1,tree(10))
    assert tree(10,4,office)
    tools = tree(10,1,office)
    shared_a = tree(10,4,office)
    shared_b = tree(10,4,tools)
    photos = tree(10,4,tree(10,1,shared_b))
    for node,label in ((shared_a,"office  /  shared"),(shared_b,"tools  /  shared"),
                       (photos,"tools  /  inner  /  photos")):
        select(node)
        wait(lambda:text(14)==label)
        assert not u.IsWindowVisible(child(100))
    for group,ident in ((shared_a,"office.shared.leaf"),(shared_b,"tools.shared.leaf"),(photos,"tools.inner.photos.leaf")):
        select(tree(10,4,group))
        wait(lambda:text(14)==ident)
    select(office)
    double(1)
    wait(lambda:tree(10,6,office)==tools,1)
    click(20)
    wait(lambda:"共 4 个应用" in text(15))
    office=tree(10,1,tree(10))
    assert text(14)=="office" and tree(10,6,office)==tree(10,1,office)
    print("PASS nested and repeated group names, collapse, refresh, no group action")


def exercise(src, root):
    global main
    for name in ("plughelm.exe","plughelm-runtime.exe"):
        shutil.copy2(src/name, root)
    app=root/"plugins"/"renamed"
    app.mkdir(parents=True)
    manifest=Path(__file__).resolve().parents[1]/"plugin.yml"
    spec=yaml.safe_load(manifest.read_bytes())
    (root/'data').mkdir();spec['path']='renamed'
    file=root/'data/plugin.yml';file.write_text(json.dumps(dict(children=[spec])))
    shutil.copy2(src/spec["entry"],app)
    with sp.Popen([root/"plughelm.exe", "--stdio"],stdin=sp.PIPE,stdout=sp.PIPE) as proc:
        assert json.loads(request(proc,1,1))[0]["status"]=="ready"
        runtime=int(request(proc,2,2))
        assert not find("PlugHelm",runtime)
        request(proc,3,5,spec["id"]+"/show")
        main=wait(lambda:find("PlugHelm",runtime))
        real(root,runtime)
        dlg=preferences(root,runtime)
        wait(lambda:u.IsWindowEnabled(child(20)))
        groups(root)
        u.PostMessageW(main,16,0,0)
        wait(lambda:not u.IsWindowVisible(main))
        request(proc,4,5,spec["id"]+"/show")
        wait(lambda:u.IsWindowVisible(main))
        assert int(request(proc,5,2))==runtime
        request(proc,6,4)
        assert proc.wait(8)==0
        assert not u.IsWindow(main) and not u.IsWindow(dlg)
        print("PASS hide, reopen, shutdown and window destruction")
        time.sleep(.5)
    del spec["actions"]["settings"]
    doc=json.loads(file.read_bytes());doc['children'][0]=spec;file.write_text(json.dumps(doc))
    with sp.Popen([root/"plughelm.exe", "--stdio"],stdin=sp.PIPE,stdout=sp.PIPE) as proc:
        runtime=int(request(proc,1,2))
        request(proc,2,5,spec["id"]+"/show")
        main=wait(lambda:find("PlugHelm",runtime))
        wait(lambda:"共 4 个应用" in text(15))
        node = tree(10)
        while node and tree(10,4,node):
            node = tree(10,1,node)
        select(node)
        wait(lambda:text(14)==spec["id"])
        assert text(100)=="打开管理窗口" and not u.IsWindowVisible(child(101))
        double(0)
        wait(lambda:"未提供设置" in text(15))
        assert not find("管理窗口设置",runtime)
        request(proc,3,4)
        assert proc.wait(8)==0
    print("PASS no settings action when not declared")


if __name__=="__main__":
    src=Path(sys.argv[1]).resolve()
    base=src.parent/"test"
    base.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(dir=base) as temp:
        exercise(src,Path(temp))
