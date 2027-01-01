"""Run on disposable generic manifests without a compiler or external App."""
from pathlib import Path
from tempfile import TemporaryDirectory
import runpy
import yaml
import hashlib

api = runpy.run_path(str(Path(__file__).with_name('package.py')))
with TemporaryDirectory() as tmp:
    root = Path(tmp).resolve()
    def build(doc):
        (root/'plugin.yml').write_bytes(api['dump'](doc))
        return api['tree'](root)

    leaf = dict(id='clock',name='Clock',version='1',entry='clock.dll',platform='windows',arch='x86_64',abi=1,asset='clock.zip')
    assert build(leaf)[0]['children'][0] == leaf
    (root/'child.plugin.yml').write_bytes(api['dump'](leaf))
    ref = dict(path='custom',manifest='child.plugin.yml')
    item = dict(leaf,id='view',entry='view.dll')
    del item['asset']
    group = dict(id='pc',name='电脑管理',version='1',asset='pc.zip',children=[ref,item])
    result, builds = build(dict(children=[group,dict(id='other',name='Other',version='1',asset='other.zip',children=[item])]))
    assert list(builds) == ['pc/custom/', 'pc/view/', 'other/view/']
    assert 'asset' not in result['children'][0]['children'][1]
    for bad in (dict(group,children=[ref,ref]),dict(group,children=[ref,dict(item,path='CUSTOM')]),
                dict(group,children=[dict(manifest='plugin.yml')]),dict(leaf,path='../bad'),item):
        try: build(bad)
        except ValueError: continue
        raise AssertionError(bad)
    api['package'](root,leaf,{'clock.dll':b'program'})
    assert hashlib.sha256((root/'clock.zip').read_bytes()).hexdigest()==leaf['sha256']
    print('PASS inline, references, nested bundles, same child ID in separate groups, invalid trees, ZIP digest')
