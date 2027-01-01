"""Build and attach the Linux x86_64 Core package to an existing Release manifest."""
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile
import hashlib
import json
import os
import shutil
import subprocess
import sys
import yaml

from package import dump


def main(version: str, manifest: Path, out: Path) -> None:
    plan = json.loads(Path('release/plan.json').read_bytes())
    if plan['version'] != version:
        raise ValueError(f"Version {version} does not match release plan {plan['version']}")
    cargo = shutil.which('cargo')
    if not cargo:
        raise RuntimeError('cargo was not found on PATH')
    target = Path(os.environ.get('CARGO_TARGET_DIR', 'target-linux')).resolve()
    print(f'Building Linux Core with {cargo} into {target}', flush=True)
    subprocess.run([
        cargo,
        'build', '--release', '--locked',
        '--target-dir', str(target),
        '--manifest-path', 'core/Cargo.toml',
    ], check=True)
    build = target / 'release'
    asset = out / f'PlugHelm-Core-linux-x86_64.zip'
    binaries = [Path(name).stem if name.casefold().endswith('.exe') else name
                for name in plan['binaries']]
    with ZipFile(asset, 'w', ZIP_DEFLATED) as archive:
        for name in binaries:
            binary = build / name
            if not binary.is_file():
                raise FileNotFoundError(f'Linux Core binary missing: {binary}')
            print(f'Adding {binary}', flush=True)
            archive.write(binary, name)
    with asset.open('rb') as stream:
        digest = hashlib.sha256(stream.read()).hexdigest()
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
