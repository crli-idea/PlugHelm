"""Review a rustfmt-formatted App. Findings request review, not a verdict on correctness."""
import argparse
import re
import sys
from pathlib import Path

from boundaries import LITERAL, ROOT, blank, files, is_ui, rust_code


TEST_MODULE = re.compile(r'^#\[cfg\(test\)\]\n(?:#\[[^\n]*\]\n)*mod \w+(?:;| \{\}| \{\n.*?^\})', re.M | re.S)
DELIMITER = re.compile(r'\{|;[ \t]*$', re.M)
FUNCTION = re.compile(r'^([ ]*)(?:pub(?:\([^)]*\))? |async |unsafe |const |extern +)*fn +(\w+)', re.M)
WRITE = re.compile(r'\b(?:fs::write|File::create|self\.(?:cfg|config|settings)\.save)\s*\(')


def sources(root):
    for path in sorted(files(root)):
        if path.suffix != '.rs':
            continue
        source = path.read_text('utf8')
        generated = source.startswith(('// Generated from ', '// @generated'))
        code = rust_code(source)
        excluded = sum(m[0].count('\n') + 1 for m in TEST_MODULE.finditer(code))
        yield path, source.splitlines(), generated, code, excluded


def budget():
    counts = {}
    for parent in (ROOT/'apps', ROOT/'libs'):
        for path, lines, generated, _, tests in sources(parent):
            if not generated:
                key = ROOT.joinpath(*path.relative_to(ROOT).parts[:2])
                counts[key] = counts.get(key, 0) + len(lines) - tests
    total = sum(counts.values())
    if not total:
        raise ValueError('Missing Rust sources')
    for key, count in counts.items():
        print(f'{key.relative_to(ROOT)}: {count}')
    print(f'{total}/2000 lines, excess={max(0, total - 2000)}')
    return total > 2000


def functions(code):
    for m in FUNCTION.finditer(code):
        # Count braces after the signature; comments and strings were blanked above.
        delimiter = DELIMITER.search(code, m.end())
        if not delimiter or delimiter[0].startswith(";"):
            continue
        opening = delimiter.start()
        depth = 0
        closing = None
        for pos in range(opening, len(code)):
            if code[pos] == "{":
                depth += 1
            elif code[pos] == "}":
                depth -= 1
                if depth == 0:
                    closing = pos
                    break
        if closing is None:
            continue
        start = code.count("\n", 0, m.start())
        stop = code.count("\n", 0, closing) + 1
        yield m, start, stop, opening, closing


TOKEN = re.compile(r'\w+|::|=>|->|==|!=|&&|\|\||\S')
FIXED = set('if else let mut ref for in return as match unsafe true false loop break continue move async await self while'.split())


def fingerprint(body):
    # Preserve literals, APIs and fields; abstract local names, ignore comments.
    tokens, start = [], 0
    for m in LITERAL.finditer(body):
        tokens.extend(TOKEN.findall(body[start:m.start()]))
        if not m[0].startswith('/'):
            tokens.append(m[0])
        start = m.end()
    tokens.extend(TOKEN.findall(body[start:]))
    for i, word in enumerate(tokens):
        if (word.isidentifier() and word[0].islower() and word not in FIXED
                and (not i or tokens[i-1] not in ('.', '::'))
                and (i+1 == len(tokens) or tokens[i+1] not in ('(', '!', '::', ':'))):
            tokens[i] = '$'
    return tokens


def similar(blocks):
    # Short functions must match completely. Skip nested bodies matching their parent.
    seen = {}
    for i, (path, begin, end, body) in enumerate(blocks):
        tokens = fingerprint(body)
        if len(tokens) < 12:
            continue
        width = min(24, len(tokens))
        hits = set()
        for pos in range(len(tokens) - width + 1):
            matches = seen.setdefault(tuple(tokens[pos:pos+width]), set())
            hits.update(matches)
            matches.add(i)
        for j in sorted(hits - {i}):
            other, _, stop, _ = blocks[j]
            if path != other or begin >= stop:
                yield j, i


def review(root, bodies, blocks):
    if not (root / "plugin.yml").is_file():
        raise ValueError(f"Expected App directory with plugin.yml: {root}")
    total = generated = tests = 0
    findings = []
    for path, lines, is_generated, code, excluded in sources(root):
        name = path.relative_to(root).as_posix()
        if is_generated:
            generated += len(lines)
            continue
        source = "\n".join(lines)
        # Mask tests without changing diagnostic line numbers. Count their lines separately.
        code = TEST_MODULE.sub(blank, code)
        tests += excluded
        size = len(lines) - excluded
        total += size
        if size > 300:
            findings.append(f"{name}: {size} lines" + (" (explain or split)" if size > 500 else ""))
        if is_ui(path.relative_to(root), code):
            for m in WRITE.finditer(code):
                line = code.count("\n", 0, m.start()) + 1
                findings.append(f"{name}:{line}: check UI write owner: {m[0].rstrip('(')}")
        for m, start, stop, opening, closing in functions(code):
            where = f"{name}:{start+1} {m[2]}"
            if stop - start > 40:
                findings.append(f"{where}: {stop-start} lines")
            body = tuple(line.strip() for line in source[opening+1:closing].splitlines() if line.strip())
            location = f'{root}/{where}'
            blocks[location] = (path, opening, closing, source[opening+1:closing])
            if len(body) >= 6 and bodies.setdefault(body, location) != location:
                findings.append(f"{where}: same body as {bodies[body]}")
    if not total:
        raise ValueError(f"No handwritten Rust sources: {root}")
    if total > 300:
        findings.append("App exceeds the 300-line small-plugin review target")
    print(f"{root.name}: Rust={total} generated={generated} test-module={tests}")
    for item in findings:
        print("REVIEW", item)
    return bool(findings)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--budget", action="store_true", help="Check the combined App and library Rust budget")
    parser.add_argument("apps", type=Path, nargs="*")
    args = parser.parse_args()
    if not args.apps and not args.budget:
        parser.error('Specify an App or --budget')
    try:
        bodies = {}
        blocks = {}
        findings = [review(root, bodies, blocks) for root in args.apps]
        labels = list(blocks)
        for j, i in similar(list(blocks.values())):
            print('REVIEW shared block:', labels[j], labels[i])
            findings.append(True)
        if args.budget:
            findings.append(budget())
        sys.exit(any(findings))
    except (OSError, ValueError) as error:
        parser.error(str(error))
