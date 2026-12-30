"""Exercise a staged Windows tray session. No installed programs or other trays are changed."""
import hashlib, json, yaml
import ctypes as c
from ctypes import wintypes as w
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile
import time

user = c.windll.user32
kernel = c.windll.kernel32
shell = c.windll.shell32
user.SetProcessDPIAware()
user.SetWindowPos.argtypes = [w.HWND, w.HWND, c.c_int, c.c_int, c.c_int, c.c_int, w.UINT]
user.FindWindowW.restype = c.c_ssize_t
user.FindWindowExW.restype = c.c_ssize_t
kernel.OpenProcess.restype = w.HANDLE
CALLBACK = 0x800A


class Icon(c.Structure):
    _fields_ = [("size", w.DWORD), ("window", w.HWND), ("id", w.UINT), ("guid", c.c_byte * 16)]


def wait(fn, seconds=10):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        result = fn()
        if result:
            return result
        time.sleep(.08)
    raise AssertionError(fn)


def rect(hwnd):
    icon = Icon(c.sizeof(Icon), hwnd, 1)
    area = w.RECT()
    hr = shell.Shell_NotifyIconGetRect(c.byref(icon), c.byref(area))
    if hr >= 0 and area.right > area.left:
        return area.left, area.top, area.right, area.bottom


def pid(hwnd):
    value = w.DWORD()
    user.GetWindowThreadProcessId(w.HWND(hwnd), c.byref(value))
    return value.value


def alive(process):
    handle = kernel.OpenProcess(0x100000, False, process)
    if not handle:
        return False
    try:
        return kernel.WaitForSingleObject(w.HANDLE(handle), 0) == 258
    finally:
        kernel.CloseHandle(w.HANDLE(handle))


def children(parent):
    code = f'Get-CimInstance Win32_Process -Filter "ParentProcessId={parent}" | ForEach-Object {{ "$($_.Name) $($_.ProcessId)" }}'
    lines = sp.check_output(["powershell", "-NoProfile", "-Command", code], text=True).splitlines()
    return [(name, int(n)) for name, n in (row.split() for row in lines)]


def find(runtime, cls, title=None):
    h = 0
    while h := user.FindWindowExW(0, h, cls, title):
        if pid(h) == runtime:
            return h


def field(h, i):
    buf = c.create_unicode_buffer(512)
    user.SendMessageW(user.GetDlgItem(h, i), 13, len(buf), buf)
    return buf.value


def package(root, manifest, build, folder, grant, policy):
    spec = yaml.safe_load(manifest.read_bytes())
    dest = root/"plugins"/"Tools"/folder/"app"
    dest.mkdir(parents=True)
    (dest.parents[1]/"group.yml").write_text("name: Example")
    shutil.copy2(manifest, dest)
    dll = dest/spec["entry"]
    shutil.copy2(build/dll.name, dll)
    def digest(path):
        return hashlib.sha256(path.read_bytes()).hexdigest()
    policy[spec["id"]] = dict(manifest=digest(manifest), module=digest(dll), **grant)
    return dest.parent


def test(root, build, view):
    for name in ("plughelm.exe", "plughelm-runtime.exe"):
        shutil.copy2(build/name, root)
    policy = {}
    grant = dict(access=["list","call","exit"],calls=["plughelm.tray/settings"])
    home = package(root, Path(__file__).resolve().parents[1]/"plugin.yml", build, "a", grant, policy)
    if view:
        spec = yaml.safe_load(view.read_bytes())
        policy["plughelm.tray"]["bindings"] = {"management.open.v1":spec["id"]}
        package(root, view, build, "b", dict(access=["list","probe","call"], bindings={"ui.dpi.v1": "plughelm.tray"},
                calls=["plughelm.tray/settings",spec["id"]+"/settings"]),policy)
    (root/"config.yml").write_text(json.dumps(dict(enabled=policy)))
    proc = sp.Popen([root/"plughelm.exe","--run"])
    tray = None
    def runtime_pid():
        return next((n for name,n in children(proc.pid) if name=="plughelm-runtime.exe"),None)
    try:
        runtime = wait(runtime_pid)
        tray = wait(lambda:find(runtime,"PlugHelm.Tray"))
        wait(lambda:rect(tray))
        second = sp.run([root/"plughelm.exe","--run"],capture_output=True,timeout=8)
        assert second.returncode != 0 and b"already_running" in second.stderr, second
        assert proc.poll() is None and alive(runtime)
        user.SendMessageW(tray, user.RegisterWindowMessageW("TaskbarCreated"),0,0)
        wait(lambda:rect(tray))
        assert not find(runtime,"#32770","PlugHelm")
        assert not find(runtime,"#32770","托盘鼠标设置")
        # Inspect the actual Win32 menu. Without a bound provider the view is disabled.
        user.PostMessageW(tray, CALLBACK, -1, 0x1007b)
        menu=wait(lambda:find(runtime,"#32768"))
        user.SendMessageW.restype=c.c_ssize_t
        handle=user.SendMessageW(menu,0x1e1,0,0)
        flags=user.GetMenuState(c.c_void_p(handle),0,0x400)
        assert flags!=-1 and bool(flags & 3)==(not view), flags
        user.PostMessageW(tray,0x1f,0,0)
        wait(lambda:not user.IsWindowVisible(menu))
        if view:
            exercise_view(tray,runtime,home)
        assert not children(runtime)
        assert user.PostMessageW(tray,16,0,0)
        assert proc.wait(9)==0 and not alive(runtime) and not user.IsWindow(tray)
        print("PASS shared Runtime, standalone exit; view present:",bool(view))
    finally:
        if proc.poll() is None:
            if tray:
                user.PostMessageW(tray,0x1f,0,0)
                user.PostMessageW(tray,16,0,0)
            try:
                proc.wait(6)
            except sp.TimeoutExpired:
                proc.terminate()
                proc.wait(5)
        time.sleep(.6)


def exercise_view(tray, runtime, home):
    def mouse():
        return find(runtime,"#32770","托盘鼠标设置")
    user.SendMessageW(tray,CALLBACK,0,0x10400)
    view=wait(lambda:find(runtime,"#32770","PlugHelm"))
    wait(lambda:"共 2 个应用" in field(view,15))
    assert not user.GetDlgItem(view,26)
    wait(lambda:user.IsWindowVisible(view))
    tree=user.GetDlgItem(view,10)
    user.SendMessageW.restype=c.c_ssize_t
    assert user.SendMessageW(tree,0x1105,0,0)==3
    def select_app(name):
        root=user.SendMessageW(tree,0x110a,0,0)
        leaf=user.SendMessageW(tree,0x110a,4,c.c_ssize_t(root))
        while leaf:
            user.SendMessageW(tree,0x110b,9,c.c_ssize_t(leaf))
            time.sleep(.1)
            if field(view,14)==name:
                return
            leaf=user.SendMessageW(tree,0x110a,1,c.c_ssize_t(leaf))
        raise AssertionError(name)
    select_app("plughelm.tray")
    assert field(view,100)=="托盘鼠标设置"
    user.SendMessageW(user.GetDlgItem(view,100),0xf5,0,0)
    dlg=wait(mouse)
    wait(lambda:user.IsWindowVisible(dlg))
    user.WindowFromPoint.restype=c.c_ssize_t
    assert user.SetWindowPos(dlg,-1,0,0,0,0,19)
    try:
        for i in [40,41,42,44,49,50,43,1,2]:
            control=user.GetDlgItem(dlg,i)
            r=w.RECT()
            assert user.GetWindowRect(control,c.byref(r))
            point = w.POINT((r.left+r.right)//2,(r.top+r.bottom)//2)
            def reached():
                hit = user.WindowFromPoint(point)
                return hit == control or user.IsChild(control, hit)
            if not reached():
                print("Waiting for first visible frame", i, user.WindowFromPoint(point), control)
                wait(reached, 1)
    finally:
        user.SetWindowPos(dlg,-2,0,0,0,0,19)
    def button(i):
        wait(lambda:user.IsWindowEnabled(user.GetDlgItem(dlg,i)))
        user.SendMessageW(user.GetDlgItem(dlg,i),0xf5,0,0)
    user.SendMessageW(user.GetDlgItem(dlg,44),12,0,"100")
    # Ctrl+wheel over a combo must resize the dialog, not change its selection.
    combo = user.GetDlgItem(dlg, 40)
    choice = field(dlg, 40)
    state = home/"data"/"window-dpi"
    assert not state.exists()
    button(50)
    user.SendMessageW(user.GetDlgItem(dlg,49),0x14e,1,0)
    assert not state.exists() and not (home/"config.yml").exists()
    def combo_width():
        r = w.RECT()
        assert user.GetWindowRect(combo, c.byref(r))
        return r.right - r.left
    width = combo_width()
    for delta in (60, 60):
        assert user.PostMessageW(combo, 0x20A, (delta << 16) | 8, 0)
    wait(lambda: combo_width() > width)
    user.SendMessageW(dlg, 0x20A, (-120 << 16) | 8, 0)
    wait(lambda: abs(combo_width() - width) <= 2)
    assert field(dlg, 40) == choice and field(dlg, 44) == "100"
    print("PASS queued Ctrl+wheel and direct reset preserve choice and draft")
    button(2)
    wait(lambda:not user.IsWindowVisible(dlg))
    assert all(user.SendMessageW(dlg,0x7f,kind,0) for kind in (0,1))
    cfg=home/"config.yml"
    assert not cfg.exists()
    height=user.SendMessageW(tree,0x111c,0,0)
    x=2*user.SendMessageW(tree,0x1106,0,0)+6
    for msg in (513,514,515,514):
        user.PostMessageW(tree,msg,int(msg!=514),((height*5//2)<<16)|x)
    wait(lambda:user.IsWindowVisible(dlg))
    assert field(dlg,44)=="0"
    assert not user.SendMessageW(user.GetDlgItem(dlg,50),0xf0,0,0)
    assert user.SendMessageW(user.GetDlgItem(dlg,49),0x147,0,0)==0
    user.SendMessageW(user.GetDlgItem(dlg,44),12,0,"100")
    button(1)
    wait(lambda:cfg.exists() and not user.IsWindowVisible(dlg))
    assert yaml.safe_load(cfg.read_bytes())["double_click_ms"]==100
    # A newer manual edit must win over a stale dialog, even if only the delay was edited.
    def settings():
        wait(lambda:user.IsWindowEnabled(user.GetDlgItem(view,100)) and field(view,14)=="plughelm.tray")
        user.SendMessageW(user.GetDlgItem(view,100),0xf5,0,0)
        wait(lambda:user.IsWindowVisible(dlg))
    settings()
    manual = b"# keep\nleft: open\ndouble: same\nright: none\nextra: 88\ndouble_click_ms: 175 # ms\n"
    cfg.write_bytes(manual)
    user.SendMessageW(user.GetDlgItem(dlg,44),12,0,"150")
    button(1)
    wait(lambda:user.IsWindowVisible(user.GetDlgItem(dlg,48)) and "配置已被修改" in field(dlg,48))
    assert user.IsWindowVisible(dlg) and field(dlg,44)=="150" and cfg.read_bytes()==manual
    button(2)
    wait(lambda:not user.IsWindowVisible(dlg))
    settings()
    assert field(dlg,44)=="175" and not user.IsWindowVisible(user.GetDlgItem(dlg,48))
    user.SendMessageW(user.GetDlgItem(dlg,44),12,0,"200")
    button(1)
    wait(lambda:not user.IsWindowVisible(dlg))
    assert cfg.read_bytes()==manual.replace(b"175",b"200")
    settings()
    button(43)
    wait(lambda: field(dlg,44)=="0")
    assert field(dlg,40)=="打开管理界面" and field(dlg,41).startswith("跟随单击")
    assert field(dlg,42)=="显示托盘菜单"
    assert cfg.read_bytes()==manual.replace(b"175",b"200")
    user.PostMessageW(dlg,16,0,0)
    wait(lambda:not user.IsWindowVisible(dlg))
    settings()
    assert field(dlg,44)=="200" and field(dlg,42)=="不执行操作"
    button(2)
    wait(lambda:not user.IsWindowVisible(dlg))
    settings()
    button(50)
    fixed = user.GetDpiForWindow(dlg)
    button(1)
    wait(lambda: not user.IsWindowVisible(dlg))
    assert yaml.safe_load(cfg.read_bytes())["default_dpi"] == fixed and not state.exists()
    assert b"# keep" in cfg.read_bytes()
    user.SendMessageW(tray, CALLBACK, 0, 0x10400)
    wait(lambda: "共 2 个应用" in field(view,15) and user.IsWindowEnabled(user.GetDlgItem(view,100)))
    select_app("plughelm.control")
    assert field(view,100)=="管理窗口设置"
    user.SendMessageW(user.GetDlgItem(view,100),0xf5,0,0)
    prefs=wait(lambda:find(runtime,"#32770","管理窗口设置"))
    wait(lambda:user.IsWindowVisible(prefs) and str(fixed) in field(prefs,42))
    user.PostMessageW(prefs,16,0,0)
    wait(lambda:not user.IsWindowVisible(prefs))
    select_app("plughelm.tray")
    settings()
    assert user.SendMessageW(user.GetDlgItem(dlg,50),0xf0,0,0)==1
    button(43)
    wait(lambda: not user.SendMessageW(user.GetDlgItem(dlg,50),0xf0,0,0))
    user.PostMessageW(dlg,16,0,0)
    wait(lambda:not user.IsWindowVisible(dlg))
    assert yaml.safe_load(cfg.read_bytes())["default_dpi"] == fixed
    settings()
    before = cfg.read_bytes()
    user.SendMessageW(user.GetDlgItem(dlg,49),0x14e,1,0)
    button(1)
    wait(lambda: not user.IsWindowVisible(dlg))
    assert int(state.read_text()) == 0 and cfg.read_bytes()==before
    settings()
    button(50)
    button(1)
    wait(lambda: not user.IsWindowVisible(dlg))
    assert yaml.safe_load(cfg.read_bytes())["default_dpi"] == 0
    print("PASS DPI default, bound consumer, independent override and X discards reset")
    print("PASS icon, restore defaults, close discards draft")
    print("PASS stale draft rejected, cancel, reload and lossless save")
    user.PostMessageW(view,16,0,0)
    wait(lambda:not user.IsWindowVisible(view))
    user.PostMessageW(tray,CALLBACK,0,0x10400)
    wait(lambda:user.IsWindowVisible(view))
    assert view==find(runtime,"#32770","PlugHelm")
    print("PASS single click opens capability, discovered settings, cancel, save and reuse")


if __name__=="__main__":
    build=Path(sys.argv[1]).resolve()
    base=build.parent/"test"
    base.mkdir(exist_ok=True)
    options = [None]
    if len(sys.argv)>2:
        options.append(Path(sys.argv[2]).resolve())
    for view in options:
        with tempfile.TemporaryDirectory(dir=base) as temp:
            test(Path(temp),build,view)
