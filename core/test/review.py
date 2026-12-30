"""Review a rustfmt-formatted App. Findings request review, not a verdict on correctness."""
import argparse
import re
import sys
from pathlib import Path

from boundaries import files


# Preserve physical lines. Only inspect code, not comments or quoted examples.
LITERAL = re.compile(r"""//[^\n]*|/\*.*?\*/|r(?P<h>#*)".*?"(?P=h)|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\\n])'""", re.S)
TEST_MODULE = re.compile(r'^#\[cfg\(test\)\]\n(?:#\[[^\n]*\]\n)*mod \w+(?:;| \{\}| \{\n.*?^\})', re.M | re.S)
DELIMITER = re.compile(r'\{|;[ \t]*$', re.M)
FUNCTION = re.compile(r'^([ ]*)(?:pub(?:\([^)]*\))? |async |unsafe |const |extern +)*fn +(\w+)', re.M)
WRITE = re.compile(r'\b(?:fs::write|File::create|self\.(?:cfg|config|settings)\.save)\s*\(')


def blank(match):
    return re.sub(r'[^\n]', ' ', match[0])


def review(root):
    if not (root / "plugin.yml").is_file():
        raise ValueError(f"Expected App directory with plugin.yml: {root}")
    total = generated = tests = 0
    bodies = {}
    findings = []
    for path in sorted(files(root)):
        if path.suffix != ".rs":
            continue
        name = path.relative_to(root).as_posix()
        source = path.read_text("utf8")
        lines = source.splitlines()
        if source.startswith(("// Generated from ", "// @generated")):
            generated += len(lines)
            continue
        code = LITERAL.sub(blank, source)
        # Mask tests without changing diagnostic line numbers. Count their lines separately.
        excluded = sum(m[0].count("\n") + 1 for m in TEST_MODULE.finditer(code))
        code = TEST_MODULE.sub(blank, code)
        tests += excluded
        size = len(lines) - excluded
        total += size
        if size > 300:
            findings.append(f"{name}: {size} lines" + (" (explain or split)" if size > 500 else ""))
        if re.search(r'(^|/)(ui|window|view|dialog|editor)(/|\.rs$)', name) or "HWND" in code:
            for m in WRITE.finditer(code):
                line = code.count("\n", 0, m.start()) + 1
                findings.append(f"{name}:{line}: check UI write owner: {m[0].rstrip('(')}")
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
            where = f"{name}:{start+1} {m[2]}"
            if stop - start > 40:
                findings.append(f"{where}: {stop-start} lines")
            body = tuple(line.strip() for line in source[opening+1:closing].splitlines() if line.strip())
            if len(body) >= 6 and bodies.setdefault(body, where) != where:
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
    parser.add_argument("apps", type=Path, nargs="+")
    args = parser.parse_args()
    try:
        sys.exit(max(review(root) for root in args.apps))
    except (OSError, ValueError) as error:
        parser.error(str(error))
