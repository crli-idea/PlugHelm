"""Resolve cross-file Rust references, including aliases, with rust-analyzer's LSIF index."""
from collections import defaultdict
import json
from pathlib import Path
import subprocess as sp
from urllib.parse import urlsplit
from urllib.request import url2pathname

from boundaries import ROOT, is_ui, rust_code
from compiled import workspaces


def index(root):
    data = sp.check_output(['rust-analyzer', 'lsif', str(root), '--exclude-vendored-libraries'], cwd=root)
    docs, points, definitions = {}, {}, {}
    locations, declarations, references = {}, {}, {}
    uses = defaultdict(set)
    for obj in map(json.loads, data.splitlines()):
        if obj['label'] == 'document':
            docs[obj['id']] = Path(url2pathname(urlsplit(obj['uri']).path)).resolve()
        elif obj['label'] == 'range':
            pos = obj['start']
            points[obj['id']] = pos['line'], pos['character']
        elif obj['label'] == 'textDocument/definition':
            declarations[obj['outV']] = obj['inV']
        elif obj['label'] == 'textDocument/references':
            references[obj['outV']] = obj['inV']
        elif obj['label'] == 'item':
            symbol, doc = obj['outV'], docs[obj['document']]
            for ref in obj['inVs']:
                point = (doc, *points[ref])
                if obj.get('property') == 'definitions':
                    definitions[symbol] = point
                elif obj.get('property') == 'references':
                    uses[symbol].add(point)
                elif 'property' not in obj and len(obj['inVs']) == 1:
                    locations[symbol] = point
    # Included sources may have a definitionResult but no definitions item in referenceResult.
    for result, symbol in references.items():
        location = declarations.get(result)
        if location in locations:
            definitions.setdefault(symbol, locations[location])
    return set(docs.values()), [(dest, uses[symbol]) for symbol, dest in definitions.items()]


def verify(root):
    docs, symbols = index(root)
    edges = {(src, dest) for (dest, _, _), refs in symbols for src, _, _ in refs if src != dest}
    files = {p: p.relative_to(root) for p in docs if p.is_relative_to(root)
             and p.relative_to(root).parts[0] in ('src', 'logic', 'manager', 'runtime', 'protocol','contract')}
    # A partially indexed workspace must not look like a clean dependency graph.
    if (root/'plugin.yml').exists() or root == ROOT/'core':
        for folder in ('src', 'logic', 'manager', 'runtime', 'protocol','contract'):
            for p in (root/folder).rglob('*.rs'):
                if p.resolve() not in files:
                    raise ValueError(f'{root}: missing module index for {p}')
    if not files:
        raise ValueError(f'{root}: missing module index')
    ui = {p for p, name in files.items() if is_ui(name, rust_code(p.read_text('utf8')))}
    graph = defaultdict(set)
    for src, dst in edges:
        if src in files and dst in files:
            graph[src].add(dst)
    if len(files) > 1 and not graph:
        raise ValueError(f'{root}: missing symbol references')
    for src, name in files.items():
        if name.as_posix() in ('src/lib.rs', 'src/main.rs') or (src in ui and name.parts[0] != 'logic'):
            continue
        pending, seen = [(src,)], set()
        while pending:
            chain = pending.pop()
            node = chain[-1]
            if node in seen:
                continue
            seen.add(node)
            if node in ui:
                raise ValueError('business depends on UI: ' + ' -> '.join(str(files[p]) for p in chain))
            pending.extend((*chain, dep) for dep in graph[node])
    print(f'PASS {root.name}: {len(files)} files, {sum(map(len, graph.values()))} cross-file references')


if __name__ == '__main__':
    for folder in workspaces():
        verify(folder)
