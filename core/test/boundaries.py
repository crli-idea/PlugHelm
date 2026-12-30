"""Regression guard for known coupling. No external checkout or YAML package required."""
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[2]
SOURCES = {".rs", ".toml", ".rc", ".manifest", ".yml", ".yaml", ".ps1", ".py", ".json"}
COMMON = [
    r"(?i)PLUGHELM_(?:POINTER_SETTINGS|LAUNCHER_PID|SESSION_PID)|management\.view",
    r"(?i)plughelm-(?:tray|control)\.exe|[a-z]:[\\/](?:work|users|small soft)[\\/]",
    r"(?i)TrayGroups|crli\.[a-z]",
]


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
        packages[manifest.parent] = keys
    errors = []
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
            rules += [r'(?i)plughelm(?:-runtime)?\.exe|[.][.]/(?:[.][.]/)?(?:core|plugins)/',
                      r'(?i)Library::new\(|LoadLibrary[AW]?\(']
        if directory.parent == libraries:
            rules += [r"(?i)(?:apps|plugins|core)/[\w-]+|management\.open\.v|plughelm[_-]protocol"]
        for other, keys in packages.items():
            if directory != other:
                rules += [rf"(?i)(?<![\w.-]){re.escape(k)}(?![\w.-])" for k in keys.values()]
                rules.append(rf"(?i)\.\./{re.escape(other.name)}/")
        for p in files(directory):
            checks = rules
            if directory != core and p.suffix == ".rs" and p.name != "build.rs":
                checks = rules + [r'(?i)Command::new\(\s*"(?:[^"]*[/\\])?explorer(?:\.exe)?"']
            for no, line in enumerate(p.read_text("utf8").splitlines(), 1):
                if any(re.search(pattern, line) for pattern in checks):
                    errors.append(f"{p.relative_to(ROOT)}:{no}: {line.strip()}")
    if errors:
        raise SystemExit("\n".join(errors))
    print("PASS production boundary checks: Core and",len(packages),"App manifests and optional libraries")


if __name__ == "__main__":
    main()
