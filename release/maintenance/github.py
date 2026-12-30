"""Windows: exercise Update All with the previous official platform ZIP against GitHub latest."""
from pathlib import Path
import subprocess as sp, yaml,sys,json,tempfile,shutil,os
from zipfile import ZipFile
root = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(root / 'core/test'), str(root / 'apps/launcher/test')]
from context import call
from tray import user,wait,find,alive,rect,field
def exercise(home):
    with ZipFile(sys.argv[1]) as z:z.extractall(home)
    updater=home/'plugins/PlugHelm/update/app/plugin.yml'
    content=updater.read_bytes()
    config=home/'config.yml'
    shutil.copyfile(home/'config.example.yml',config)
    initial=yaml.safe_load(config.read_bytes())
    version=sys.argv[2]
    assert yaml.safe_load(content)['version']!=version
    p=sp.Popen([home/'plughelm.exe'],cwd=home,stdin=sp.PIPE,stdout=sp.PIPE)
    try:
        apps=json.loads(call(p,1,1))
        assert all(a['status']=='ready' for a in apps)
        rt=int(call(p,2,2))
        call(p,3,5,'plughelm.update/settings')
        dlg=wait(lambda:find(rt,'#32770','安装与更新 · PlugHelm'))
        wait(lambda:user.IsWindowVisible(dlg))
        user.SendMessageW(user.GetDlgItem(dlg,10),0x100,0x23,0)
        wait(lambda:field(dlg,32)=='plughelm.update')
        user.SendMessageW(user.GetDlgItem(dlg,35),0xf5,0,0)
        wait(lambda:'检查完成' in field(dlg,38),25)
        print('check',field(dlg,18),field(dlg,38),flush=True)
        assert version in field(dlg,18)
        user.SendMessageW(user.GetDlgItem(dlg,37),0xf5,0,0)
        wait(lambda:'更新完成' in field(dlg,38),30)
        print('queue',field(dlg,18),field(dlg,38),flush=True)
        assert '正常退出' in field(dlg,18)
        assert updater.read_bytes()==content
    finally:
        if p.poll() is None:
            call(p,4,4)
            assert p.wait(15)==0
    result=updater.parent.parent/'data'/('upgrade-'+version+'-'+str(rt))/'result.txt'
    wait(result.is_file,18)
    print('auto handoff',result.read_text())
    assert result.read_text()=='ok'
    def processes():
        cmd="""$items=Get-CimInstance Win32_Process -Filter "Name LIKE 'plughelm%'" | Where-Object { (Split-Path -Parent $_.ExecutablePath) -eq $env:PH_TEST_HOME } | Select-Object Name,ProcessId,ParentProcessId
ConvertTo-Json -Compress -InputObject @($items)"""
        return json.loads(sp.check_output(['powershell','-NoProfile','-Command',cmd],env=dict(os.environ,PH_TEST_HOME=str(home))))
    pair=wait(lambda: (a if len(a:=processes())==2 else None))
    new=next(a for a in pair if a['Name']=='plughelm-runtime.exe')
    rt=new['ProcessId']
    h=wait(lambda:find(rt,'PlugHelm.Tray'))
    try:
        wait(lambda:rect(h))
        assert yaml.safe_load(updater.read_bytes())['version']==version
        final=yaml.safe_load(config.read_bytes())
        for key in ['manifest','module']:
            initial['enabled']['plughelm.update'][key]=final['enabled']['plughelm.update'][key]
        assert initial==final
    finally:
        assert user.PostMessageW(h,16,0,0)
        wait(lambda:not alive(rt) and not alive(new['ParentProcessId']))
    print('PASS GitHub check all -> update all -> wait for exit -> signed switch -> auto restart, P registered')
with tempfile.TemporaryDirectory(dir=Path(sys.argv[1]).resolve().parent) as d:exercise(Path(d))
