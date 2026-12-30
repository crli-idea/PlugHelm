"""Check a portable base and one public, pinned collection member in a fresh directory."""
import copy
import subprocess
import sys
import tempfile
from pathlib import Path
from zipfile import ZipFile

import yaml


def exercise(base, member, sources, root):
    with ZipFile(base) as z:
        z.extractall(root)
    recipe = root/'sample.yml'
    dest = root/'Example'
    def run(items, success=False):
        recipe.write_text(yaml.safe_dump(dict(name='Example',sources=sources,apps=items)),'utf8')
        result=subprocess.run([root/'compose.exe',recipe],stdin=subprocess.DEVNULL,timeout=60)
        assert (result.returncode==0)==success
        assert not list(root.glob('.assemble-*'))
    member = copy.deepcopy(member)
    member.pop('grant',None)
    member['path']='Group/Subgroup/Example'
    run([member,dict(member,version='999.0.0')])
    run([member,dict(member,grant={'access':['call']})])
    run([dict(member,path='../example')])
    assert not dest.exists()
    run([member,member],True)
    assert len(list(dest.rglob('plugin.yml')))==1
    assert len(list(dest.rglob('group.yml')))==2
    assert yaml.safe_load((dest/'config.example.yml').read_bytes())=={'enabled':{}}
    assert not (dest/'config.yml').exists()
    (dest/'config.yml').write_bytes(b'keep')
    run([member])
    assert (dest/'config.yml').read_bytes()==b'keep'
    print('PASS nested grouping, deduplication, conflicting grants and versions, disabled by default, no overwrite')


if __name__=='__main__':
    spec=yaml.safe_load(Path(sys.argv[2]).read_bytes())
    with tempfile.TemporaryDirectory(dir=Path(sys.argv[1]).resolve().parent) as tmp:
        exercise(sys.argv[1],spec['apps'][-1],spec['sources'],Path(tmp))
