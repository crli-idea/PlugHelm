"""Regression guard for known coupling. No external checkout or YAML package required."""
from pathlib import Path
import re
import tomllib

ROOT = Path(__file__).resolve().parents[2]
SOURCES = {".rs", ".toml", ".rc", ".manifest", ".yml", ".yaml", ".ps1", ".py", ".json"}
COMMON = [
    r"(?i)PLUGHELM_(?:POINTER_SETTINGS|LAUNCHER_PID|SESSION_PID)|management\.view",
    r"(?i)plughelm-(?:tray|control)\.exe|[a-z]:[\\/](?:work|users|small soft)[\\/]",
    r"(?i)TrayGroups|crli\.[a-z]",
]

# Keep line numbers when checking Rust expressions (including multiline calls).
LITERAL = re.compile(r"""//[^\n]*|/\*.*?\*/|r(?P<h>#*)".*?"(?P=h)|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\\n])'""", re.S)
UI_IO = re.compile(r"\b(?:fs\s*::\s*\w+|(?:File|OpenOptions|Command)\s*::\s*(?:open|create|create_new|new)|reqwest\s*::\s*\w+|(?:TcpStream|UdpSocket)\s*::\s*\w+)\b")


# Check the source path before a Rust use-tree renames its module, type or function.
UI_IMPORT_IO = re.compile(
    r"\buse\s+(?:::)?(?:reqwest\b|std\s*::\s*(?:\{[^;]*?)?\b(?:fs\b|"
    r"(?:net|process)\s*::\s*(?:\{[^;]*?)?(?:\b(?:TcpStream|UdpSocket|Command)\b|\*)))"
)

SDK_LIFECYCLE = re.compile(r"\bfn\s+(?:start|stop|plughelm_v1)\b|\bstatic\s+(?:mut\s+)?\w+\s*:[^;=]*\bSession\b")
UI_BINDING = re.compile(r"\bstatic\s+(?:mut\s+)?\w+\s*:[^;=]*\b(?:Context|Session)\b|\bplughelm_sdk\b|\bfn\s+plughelm_v1\b")
UI_SESSION = re.compile(r"\b(?:ui|view|dialog|native|window)\s*::\s*(?:session|context|BINDING)\b")
UI_MODULES = {"ui", "view", "dialog", "window", "editor"}
UI_IMPORT = re.compile(r"\b(?:ui|view|dialog|window|editor)\s*::|\buse\s+[^;]*?(?:::|[{,])\s*(?:ui|view|dialog|window|editor)\b")
MODULE_PATH = re.compile(r'#\[\s*path\s*=\s*"([^"]+)"\s*\]')


def blank(match):
    return re.sub(r'[^\n]', ' ', match[0])


def rust_code(source):
    return LITERAL.sub(blank, source)


def is_ui(path, code):
    return bool(UI_MODULES.intersection(path.with_suffix("").parts) or re.search(r"\bHWND\b", code))


def rust_rules(directory, path, code):
    if directory == ROOT / "libs/app":
        yield re.compile(r"\bstatic\s+(?:mut\s+)?\w+\s*:"), "shared instance in App library"
    if directory == ROOT / "libs/sdk":
        yield SDK_LIFECYCLE, "SDK lifecycle"
    if directory == ROOT / "libs/ui":
        yield UI_BINDING, "UI library owns Runtime binding"
    if directory.parent == ROOT / "apps":
        yield UI_SESSION, "session from UI"
        if is_ui(path, code):
            yield UI_IO, "UI direct I/O"
            yield UI_IMPORT_IO, "UI direct I/O"
        if path.parts[0] == "logic" or (path.parts[0] == "src" and path.as_posix() not in {"src/lib.rs", "src/main.rs"}
                and not UI_MODULES.intersection(path.with_suffix("").parts)):
            yield UI_IMPORT, "business depends on UI"


def dependencies(doc):
    for table in (doc, doc.get("workspace", {}), *doc.get("target", {}).values()):
        for key in ("dependencies", "build-dependencies", "dev-dependencies"):
            for alias, spec in table.get(key, {}).items():
                spec = spec if isinstance(spec, dict) else {}
                yield spec.get("package", alias), spec.get("path")


def dependency_errors(manifests):
    # Follow real paths, including renamed, target-specific and local transitive edges.
    graph = {p.parent: list(dependencies(tomllib.loads(p.read_text("utf8")))) for p in manifests}
    for root in graph:
        parts = root.relative_to(ROOT).parts
        core = parts[0] == "core"
        logic = parts[0] == "apps" and parts[2:3] == ("logic",)
        headless = logic or parts[:2] in (('libs','sdk'), ('libs','app'), ('libs','storage'))
        pending, seen = [(root,)], set()
        while pending:
            chain = pending.pop()
            here = chain[-1]
            if here in seen:
                continue
            seen.add(here)
            for name, path in graph[here]:
                if (core or root==ROOT/"core/contract") and name in {"reqwest", "ureq", "hyper", "tauri", "winit", "dialog-layout"}:
                    yield f"Core cannot depend on network/UI crate {name}"
                if path is None:
                    if headless and name in {"windows-sys", "dialog-layout", "winit", "tauri"}:
                        yield f"business depends on UI: {here} -> {name}"
                    continue
                dest = (here / path).resolve()
                if root == ROOT/'core/contract':
                    yield f"Public tree must not import implementation: {name}"
                elif parts[0]=='apps' and dest == ROOT/'core/contract' and name=='plughelm-tree' and dest in graph:
                    pending.append((*chain, dest))
                elif core and not dest.is_relative_to(ROOT / "core"):
                    yield f"Core dependency outside core/: {name}"
                elif dest not in graph:
                    yield f"Untracked local dependency: {here} -> {dest}"
                elif (parts[0] == 'libs' and not dest.is_relative_to(ROOT/'libs')
                      or parts[0] == 'apps' and not dest.is_relative_to(ROOT.joinpath(*parts[:2])) and not dest.is_relative_to(ROOT/'libs')
                      or headless and dest.is_relative_to(ROOT/'libs/ui')
                      or parts[:2] in (('libs','sdk'), ('libs','storage'))
                      or parts[:2] == ('libs','ui') and dest in (ROOT/'libs/app', ROOT/'libs/sdk')):
                    yield 'Forbidden dependency: ' + ' -> '.join(p.relative_to(ROOT).as_posix() for p in (*chain, dest))
                else:
                    pending.append((*chain, dest))


def files(folder):
    for p in folder.iterdir():
        if p.name in {"test", "target", "tests"} or p.is_symlink() or getattr(p, "is_junction", lambda: False)():
            continue
        if p.is_dir():
            yield from files(p)
        elif p.suffix in SOURCES:
            yield p


def main():
    core = ROOT / "core"
    apps = ROOT / "apps"
    libraries = ROOT / "libs"
    packages = {}
    for manifest in apps.glob("*/plugin.yml"):
        keys = dict(re.findall(r"^(id|entry):\s*([a-z0-9._-]+)\s*$", manifest.read_text("utf8"), re.M))
        if set(keys) != {"id", "entry"}:
            raise SystemExit(f"Cannot check package identity: {manifest}")
        # Match complete route identities, not common local names such as control.
        if '.' not in keys['id'] and (ROOT/'plugin.yml').is_file():
            parent = re.search(r'(?m)^id: ([a-z0-9_-]+)', (ROOT/'plugin.yml').read_text('utf8'))
            if parent:
                keys['id'] = parent[1]+'.'+keys['id']
        packages[manifest.parent] = keys
    errors, manifests = [], []
    for directory in (core, *apps.glob("*"), *libraries.glob("*")):
        if not directory.is_dir():
            continue
        if directory.parent == apps and (directory / "Cargo.toml").exists() and directory not in packages:
            errors.append(f"App missing plugin.yml: {directory.name}")
        rules = COMMON.copy()
        if directory == core:
            rules += [r"(?i)management\.open|plughelm[._-](?:tray|control|update)\b|(?:apps|plugins)/[a-z]+/src",
                      r"(?i)windows[-_]sys|托盘|壁纸|截图|网络盘",
                      r"(?i)\.revisions|\brevise\b|\brollback\b|installed-|outbox|platform\.json|helper_sha256|update\.exe"]
        else:
            rules += [r'(?i)plughelm(?:-runtime)?\.exe|[.][.]/(?:[.][.]/)?(?:core/(?!contract["])|plugins/)',
                      r'(?i)Library::new\(|LoadLibrary[AW]?\(']
        if directory.parent == libraries:
            rules += [r"(?i)(?:apps|plugins|core)/[\w-]+|management\.open\.v|plughelm[_-]protocol"]
        for other, keys in packages.items():
            if directory != other:
                rules += [rf"(?i)(?<![\w.-]){re.escape(k)}(?![\w.-])" for k in keys.values()]
                rules.append(rf"(?i)\.\./{re.escape(other.name)}/")
        for p in files(directory):
            source = p.read_text("utf8")
            if p.name == "Cargo.toml":
                manifests.append(p)
            if p.suffix == ".rs":
                code = rust_code(source)
                if p.is_relative_to(directory / 'logic'):
                    for edge in MODULE_PATH.finditer(source):
                        if code[edge.start()] != '#':
                            continue
                        dest = (p.parent / edge[1]).resolve()
                        if dest.is_relative_to(directory/'logic'):
                            continue
                        if dest.is_relative_to(directory/'test') and code[:edge.start()].rstrip().endswith('#[cfg(test)]'):
                            continue
                        errors.append(f"{p.relative_to(ROOT)}: logic source outside package: {edge[1]}")
                for pattern, rule in rust_rules(directory, p.relative_to(directory), code):
                    for match in pattern.finditer(code):
                        line = code.count("\n", 0, match.start()) + 1
                        errors.append(f"{p.relative_to(ROOT)}:{line}: {rule}: {match[0]}")
            checks = rules
            if directory != core and p.suffix == ".rs" and p.name != "build.rs":
                checks = rules + [r'(?i)Command::new\(\s*"(?:[^"]*[/\\])?explorer(?:\.exe)?"']
            for no, line in enumerate(source.splitlines(), 1):
                if any(re.search(pattern, line) for pattern in checks):
                    errors.append(f"{p.relative_to(ROOT)}:{no}: {line.strip()}")
    errors.extend(dependency_errors(manifests))
    if errors:
        raise SystemExit("\n".join(errors))
    print("PASS production boundary checks: Core and",len(packages),"App manifests and optional libraries")


if __name__ == "__main__":
    main()
