"""Build and attach the Linux x86_64 Core package to an existing Release manifest."""
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile
import hashlib
import json
import os
import subprocess
import sys
import yaml

from package import dump


def main(version: str, manifest: Path, out: Path) -> None:
    plan = json.loads(Path('release/plan.json').read_bytes())
    if plan['version'] != version:
        raise ValueError(f"Version {version} does not match release plan {plan['version']}")
    subprocess.run([
        'cargo', 'build', '--release', '--locked',
        '--target-dir', os.environ.get('CARGO_TARGET_DIR', 'target-linux'),
        '--manifest-path', 'core/Cargo.toml',
    ], check=True)
    build = Path(os.environ.get('CARGO_TARGET_DIR', 'target-linux')) / 'release'
    asset = out / f'PlugHelm-Core-linux-x86_64.zip'
    binaries = [Path(name).stem if name.casefold().endswith('.exe') else name
                for name in plan['binaries']]
    with ZipFile(asset, 'w', ZIP_DEFLATED) as archive:
        for name in binaries:
            if not (build / name).is_file():
                raise FileNotFoundError(build / name)
            archive.write(build / name, name)
    digest = hashlib.file_digest(asset.open('rb'), 'sha256').hexdigest()
    doc = yaml.safe_load(manifest.read_bytes())
    core = doc.setdefault('core', {})
    packages = core.setdefault('packages', {})
    packages['linux-x86_64'] = {
        'asset': asset.name,
        'platform': 'linux',
        'arch': 'x86_64',
        'files': binaries,
        'sha256': digest,
    }
    manifest.write_bytes(dump(doc))


if __name__ == '__main__':
    if len(sys.argv) != 3:
        raise SystemExit('Usage: python release/package_linux.py VERSION MANIFEST')
    output = Path('target/linux-dist')
    output.mkdir(parents=True, exist_ok=True)
    main(sys.argv[1], Path(sys.argv[2]), output)
