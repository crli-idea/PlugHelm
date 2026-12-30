"""Build Windows bundles or verify offline approval and emit per-App assets."""
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED
import hashlib
import json
import os
import subprocess
import sys
import yaml

plan = json.loads(Path("release/plan.json").read_bytes())
out = Path("target/dist")
build = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "release"


def sha(data):
    return hashlib.sha256(data).hexdigest()


def apps():
    seen = set()
    for folder, spec in plan["apps"].items():
        raw = Path(folder, "plugin.yml").read_bytes()
        app = yaml.safe_load(raw)
        assert app["id"] not in seen and app["platform"] == "windows"
        seen.add(app["id"])
        assert len(bytes.fromhex(app["metadata"]["distribution.ed25519"])) == 32
        yield app, spec, raw, "plugins/" + spec["path"] + "/app/"


def bundle(archive):
    for directory in [*plan["build"], *plan["apps"]]:
        subprocess.run(["cargo", "build", "--release", "--locked", "--manifest-path",
                        directory + "/Cargo.toml"], check=True)
    grants = plan.get("permissions", {})
    with ZipFile(archive, "x", ZIP_DEFLATED) as z:
        for name in plan.get("binaries", []):
            z.write(build / name, name)
        z.write(build / "compose.exe", "compose.exe")
        z.write(build / plan["maintenance"]["helper"], plan["maintenance"]["helper"])
        for path, label in plan["groups"].items():
            z.writestr("plugins/" + path + "/group.yml", "name: " + label + "\n")
        for app, spec, raw, prefix in apps():
            z.writestr(prefix + "plugin.yml", raw)
            for name in [app["entry"], *spec.get("extra", [])]:
                z.write(build / name, prefix + name)
            if app["id"] in grants:
                grants[app["id"]].update(manifest=sha(raw), module=sha((build / app["entry"]).read_bytes()))
        if grants:
            z.writestr("config.example.yml", yaml.safe_dump({"enabled": grants}))
            start = ('@echo off\r\ncd /d "%~dp0"\r\nif exist config.yml goto run\r\n'
                     'type config.example.yml || exit /b 1\r\nchoice /m "Enable the apps and permissions above"\r\n'
                     'if not "%ERRORLEVEL%"=="1" exit /b 1\r\n'
                     'copy /-y config.example.yml config.yml >nul || exit /b 1\r\n'
                     ':run\r\nstart "" plughelm.exe --run\r\n').encode()
            z.writestr("Start.cmd", start)
            boot = {f:sha((build/f).read_bytes()) for f in plan["binaries"]}
            z.writestr("bootstrap.json", json.dumps({**boot,"Start.cmd":sha(start)}))


def platform_manifest(archive, z, spec):
    helper = plan["maintenance"]["helper"]
    record = dict(version=archive.name.split("-")[1].removeprefix("v"), platform="windows",
                  archive=archive.name, sha256=sha(archive.read_bytes()),
                  helper=helper, helper_sha256=sha(z.read(helper)), path=spec["path"])
    return json.dumps(record, sort_keys=True, separators=(",", ":")).encode()


def publish(archive, approval):
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
    assert sha(archive.read_bytes()) == approval["sha256"]
    catalog = {}
    with ZipFile(archive) as z:
        for app, spec, raw, prefix in apps():
            assert z.read(prefix+"plugin.yml").replace(b"\r\n", b"\n") == raw.replace(b"\r\n", b"\n")
            info = {key: app[key] for key in ("id", "version", "platform")}
            names = ["plugin.yml", app["entry"], *spec.get("extra", [])]
            files = {name: z.read(prefix+name) for name in names}
            info["files"] = {k:sha(v) for k,v in files.items()}
            index = json.dumps(info, sort_keys=True, separators=(",", ":")).encode()
            sig = bytes.fromhex(approval["signatures"][app["id"]])
            public = bytes.fromhex(app["metadata"]["distribution.ed25519"])
            Ed25519PublicKey.from_public_bytes(public).verify(sig, index)
            catalog[app["id"]] = {"manifest": index.decode(), "signature": sig.hex()}
            with ZipFile(out / (app["id"]+".zip"), "x", ZIP_DEFLATED) as package:
                for name, data in files.items():
                    package.writestr("app/" + name, data)
                package.writestr("release.json", index)
                package.writestr("release.sig", sig)
        member = plan["maintenance"]["member"]
        spec = plan["apps"][member]
        meta = yaml.safe_load(Path(member, "plugin.yml").read_bytes())["metadata"]
        raw = platform_manifest(archive, z, spec)
        signature = approval["platform"]
        Ed25519PublicKey.from_public_bytes(bytes.fromhex(meta["distribution.ed25519"])).verify(bytes.fromhex(signature), raw)
        (out / "platform.json").write_text(json.dumps(dict(manifest=raw.decode(),signature=signature)), "utf8")
        with ZipFile(out / "PlugHelm-Core-windows-x64.zip", "x", ZIP_DEFLATED) as core:
            for name in plan["binaries"]:
                core.writestr(name, z.read(name))
        for recipe in Path("release/collections").glob("*.yml"):
            (out / recipe.name).write_bytes(recipe.read_bytes().replace(b"\r\n", b"\n"))
    (out / "index.json").write_text(json.dumps(catalog, indent=2), encoding="utf8")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Safety checks required")
    tag = sys.argv[1]
    out.mkdir(exist_ok=True, parents=True)
    archive = out / (plan["repo"]+"-"+tag+"-windows-x64.zip")
    if len(sys.argv) == 2:
        bundle(archive)
    else:
        publish(archive, json.loads(Path(sys.argv[2]).read_bytes()))
