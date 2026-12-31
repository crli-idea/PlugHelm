"""Check release layouts and reject invalid trees before invoking Cargo."""
from pathlib import Path
from tempfile import TemporaryDirectory
import runpy
import yaml


tree = runpy.run_path(str(Path(__file__).with_name('package.py')))['tree']
with TemporaryDirectory() as tmp:
    root = Path(tmp).resolve()
    top = root / 'plugin.yml'

    def write(file, data):
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(yaml.safe_dump(data), 'utf8')

    def reject(data):
        write(top, data)
        try:
            tree(root, {})
        except ValueError:
            return
        raise AssertionError(data)

    leaf = dict(name='Example', id='example.one', version='1.0.0', platform='windows',
                abi=1, entry='one.dll', metadata={'distribution.source': 'github:example/demo'})
    write(top, leaf)
    nodes, apps, markers = tree(root, {})
    assert nodes[0]['path'] == 'example.one' and not markers and len(apps) == 1
    write(root / 'one/plugin.yml', leaf)
    write(root / 'two/plugin.yml', dict(leaf, id='example.two'))
    ref = dict(path='tools', manifest='one/plugin.yml')
    write(root / 'sub/plugin.yml', dict(name='Nested', children=[ref]))
    a = dict(name='First', path='A', children=[dict(path='nested', manifest='sub/plugin.yml')])
    b = dict(name='Second', path='B', children=[dict(path='tools', manifest='two/plugin.yml')])
    write(top, dict(children=[a, b]))
    nodes, apps, markers = tree(root, {})
    assert [item[0] for item in apps.values()] == ['A/nested/tools/', 'B/tools/']
    assert len(nodes) == 2 and len(markers) == 3
    reject(dict(children=[a, dict(b, path='a')]))
    reject(dict(children=[dict(ref, path='../bad')]))
    reject(dict(children=[dict(ref, manifest='plugin.yml')]))
    reject(dict(children=[dict(ref, manifest='../plugin.yml')]))
    reject(dict(a, children=[dict(ref, path='app')]))
    write(root / 'two/plugin.yml', leaf)
    reject(dict(children=[a, b]))
    print('PASS single, multiple roots, recursion, collisions, traversal and repeated ID')
