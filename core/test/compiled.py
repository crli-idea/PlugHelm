"""Check resolved Cargo edges and rustc inputs for each production library and binary."""
import json
from pathlib import Path
import subprocess as sp
import tempfile

ROOT = Path(__file__).resolve().parents[2]
UI = {'dialog-layout', 'tauri', 'winit', 'egui', 'iced', 'gpui'}


def dependencies(root, crates, graph, folder, logic):
    pending, seen = [(root,)], set()
    while pending:
        chain = pending.pop()
        node = chain[-1]
        if node in seen:
            continue
        seen.add(node)
        spec = crates[node]
        path = Path(spec['manifest_path']).resolve().parent
        allowed = path.is_relative_to(folder)
        if folder.is_relative_to(ROOT/'apps') and path == ROOT/'core/contract' and spec['name']=='plughelm-tree':
            allowed = True
        if folder != ROOT / 'core' and path.is_relative_to(ROOT / 'libs'):
            allowed = True
        if ((spec['source'] is None and not allowed)
                or (logic or folder in (ROOT/'core', ROOT/'libs/sdk', ROOT/'libs/app', ROOT/'libs/storage')) and spec['name'] in UI
                or folder == ROOT/'core' and spec['name'] in {'reqwest', 'ureq', 'hyper'}
                or folder in (ROOT/'libs/sdk', ROOT/'libs/storage') and spec['source'] is None and path != folder
                or folder == ROOT/'libs/ui' and path in (ROOT/'libs/sdk', ROOT/'libs/app')):
            raise ValueError('Forbidden Cargo chain: ' + ' -> '.join(crates[c]['name'] for c in chain))
        pending.extend((*chain, dep) for dep in graph[node])
    return seen


def inputs(workspace, folder, spec, target, args):
    selector = ['--bin', target['name']] if 'bin' in target['kind'] else ['--lib']
    with tempfile.TemporaryDirectory() as tmp:
        dep = Path(tmp) / 'sources.d'
        output = sp.check_output(['cargo', 'rustc', *args, '-p', spec['name'], *selector,
                                  '--message-format=json-render-diagnostics', '--',
                                  '--emit=dep-info=' + str(dep)], cwd=workspace)
        allowed = [folder]
        for event in map(json.loads, output.splitlines()):
            if event['reason'] == 'build-script-executed' and event['package_id'] == spec['id']:
                allowed.append(Path(event['out_dir']).resolve())
        # rustc emits a phony make rule per source (including macro expansions and #[path]).
        sources = {(workspace / s[:-1].replace(chr(92)+' ', ' ')).resolve()
                   for s in dep.read_text('utf8').splitlines() if s.endswith('.rs:')}
        if Path(target['src_path']).resolve() not in sources:
            raise ValueError(f'{folder}: missing compiler inputs for {target["name"]}')
        for source in sources:
            if not any(source.is_relative_to(d) for d in allowed):
                raise ValueError(f'{target["name"]} compiled outside source {source}')
        return sources


def verify(workspace, target):
    args = ['--manifest-path', workspace/'Cargo.toml', '--locked', '--all-features']
    meta = json.loads(sp.check_output(['cargo', 'metadata', *args, '--format-version=1',
                                       '--filter-platform', target], cwd=workspace))
    crates = {p['id']: p for p in meta['packages']}
    graph = {n['id']: n['dependencies'] for n in meta['resolve']['nodes']}
    for root in meta['workspace_members']:
        spec = crates[root]
        folder = Path(spec['manifest_path']).resolve().parent
        if not folder.is_relative_to(workspace):
            raise ValueError(f'External workspace member: {folder}')
        seen = dependencies(root, crates, graph, folder, folder == workspace/'logic')
        for item in spec['targets']:
            if set(item['kind']) & {'lib', 'cdylib', 'rlib', 'bin', 'staticlib', 'dylib'}:
                sources = inputs(workspace, folder, spec, item, args)
                print(f'PASS {item["name"]}: {len(seen)} resolved packages, {len(sources)} inputs')


def host():
    version = sp.check_output(['rustc', '-vV'], text=True)
    return next(s.split(': ')[1] for s in version.splitlines() if s.startswith('host: '))


def workspaces():
    for folder in [ROOT/'core', *sorted((ROOT/'libs').glob('*')), *sorted((ROOT/'apps').glob('*'))]:
        if (folder/'Cargo.toml').is_file():
            yield folder


if __name__ == '__main__':
    target = host()
    for workspace in workspaces():
        verify(workspace, target)
