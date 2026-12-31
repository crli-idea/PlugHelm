"""Build a local index of handwritten Rust functions and their semantic references."""
import argparse
import json
from pathlib import Path

from modules import index, workspaces
from review import ROOT, TEST_MODULE, blank, functions, similar, sources


def purpose(lines, start):
    while start and lines[start - 1].lstrip().startswith('#['):
        start -= 1
    end = start
    while start and lines[start - 1].lstrip().startswith('///') and not lines[start - 1].lstrip().startswith('////'):
        start -= 1
    text = '\n'.join(s.strip()[3:].strip() for s in lines[start:end])
    return text.split('\n\n')[0].strip() if not text.lstrip().startswith('#') else ''


def inventory(roots, base=ROOT):
    rows, texts, blocks = [], {}, []
    for root in roots:
        for file, lines, generated, code, _ in sources(root):
            if generated:
                continue
            source = '\n'.join(lines)
            for m, start, stop, a, b in functions(TEST_MODULE.sub(blank, code)):
                texts[file] = source
                blocks.append((file, a, b, source[a+1:b]))
                rows.append(dict(file=file.relative_to(base).as_posix(), name=m[2], line=start + 1,
                                 column=m.start(2) - m.start(), size=stop - start, doc=purpose(lines, start),
                                 indexed=False, callers=set(), targets=set(), shared=set()))
    if not rows:
        raise ValueError('No handwritten Rust functions found')
    for a, b in similar(blocks):
        rows[a]['shared'].add(b)
        rows[b]['shared'].add(a)
    return rows, texts


def connect(rows, texts, data, base=ROOT):
    docs, symbols = data
    # Generated Rust can embed complete source templates. Only map exact, unique blocks.
    offsets = {p: [(p, 0)] for p in texts}
    for file in docs:
        if file.parent.name == 'out' and file.is_file() and file.suffix == '.rs':
            code = file.read_text('utf8')
            for path, text in texts.items():
                start = code.find(text)
                if start >= 0 and (not start or code[start-1] == '\n') and start == code.rfind(text):
                    offsets[path].append((file, code.count('\n', 0, start)))
    names, owners = {}, {}
    for i, row in enumerate(rows):
        for path, offset in offsets[base/row['file']]:
            start = offset + row['line'] - 1
            names[path, start, row['column']] = i
            for line in range(start, start + row['size']):
                owners[path, line] = i  # Nested functions override the enclosing body.
    for definition, refs in symbols:
        if definition not in names:
            continue
        target = names[definition]
        rows[target]['indexed'] = True
        for path, line, _ in refs:
            caller = owners.get((path, line))
            if caller is not None:
                rows[caller]['targets'].add(target)
                rows[target]['callers'].add(caller)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--check-docs', action='store_true', help='Fail on undocumented functions; no build')
    mode.add_argument('--source-only', action='store_true', help='Omit rust-analyzer references')
    parser.add_argument('--output', type=Path, default=ROOT/'target/functions.html')
    args = parser.parse_args()
    roots = list(workspaces())
    rows, texts = inventory(roots)
    missing = [r for r in rows if not r['doc']]
    print(f'{len(rows)} functions, {len(missing)} missing descriptions')
    for r in missing:
        print(f"{r['file']}:{r['line']} {r['name']}: missing ///")
    if args.check_docs:
        return int(bool(missing))
    if not args.source_only:
        examples = {p.parent for p in texts if 'examples' in p.parts and (p.parent/'Cargo.toml').is_file()}
        for root in [*roots, *sorted(examples - set(roots))]:
            print('Indexing', root.relative_to(ROOT), flush=True)
            try:
                connect(rows, texts, index(root))
            except FileNotFoundError as e:
                parser.error(f'{e}: install rust-analyzer and Cargo or use --source-only')
    print(sum(r['indexed'] for r in rows), 'indexed;', sum(len(r['targets']) for r in rows), 'references')
    data = json.dumps(rows, ensure_ascii=False, default=sorted).replace('<', '\u003c')
    template = Path(__file__).with_name('functions.html').read_text('utf8')
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(template.replace('/*DATA*/', data), encoding='utf8')
    print(args.output)
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
