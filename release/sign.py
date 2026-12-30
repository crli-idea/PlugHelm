"""Sign a verified release ZIP locally. Keys are protected by Windows DPAPI."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
from zipfile import ZipFile
import yaml
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey


def protect(value, decrypt=False):
    op = ("$s = ConvertTo-SecureString $inputText; "
          "[Net.NetworkCredential]::new('', $s).Password" if decrypt else
          "ConvertFrom-SecureString (ConvertTo-SecureString $inputText -AsPlainText -Force)")
    return subprocess.check_output(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
         "$ErrorActionPreference='Stop'; $inputText=[Console]::ReadLine(); " + op],
        input=value + "\n", text=True).strip()


def signing_key(repo, init):
    path = Path(os.environ["LOCALAPPDATA"]) / "PlugHelm" / "signing" / (repo + ".dpapi")
    if init:
        path.parent.mkdir(parents=True, exist_ok=True)
        sealed = protect(Ed25519PrivateKey.generate().private_bytes_raw().hex())
        with path.open("x", encoding="ascii") as out:
            out.write(sealed)
    return Ed25519PrivateKey.from_private_bytes(bytes.fromhex(protect(path.read_text("ascii"), True)))


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument("--init", action="store_true")
    cli.add_argument("archive", nargs="?", type=Path)
    args = cli.parse_args()
    config = json.loads(Path("release/plan.json").read_bytes())
    repo = config["repo"]
    key = signing_key(repo, args.init)
    public = key.public_key().public_bytes_raw().hex()
    if args.init:
        print(public)
        return
    if not args.archive:
        cli.error("provide the verified GitHub candidate ZIP")
    approvals = {"sha256": hashlib.sha256(args.archive.read_bytes()).hexdigest(), "signatures": {}}
    with ZipFile(args.archive) as z:
        for folder, spec in config["apps"].items():
            path = Path(folder, "plugin.yml")
            data = yaml.safe_load(path.read_bytes())
            assert data["metadata"]["distribution.ed25519"] == public
            prefix = "plugins/" + spec["path"] + "/app/"
            assert z.read(prefix+"plugin.yml").replace(b"\r\n",b"\n") == path.read_bytes().replace(b"\r\n",b"\n")
            names = ["plugin.yml", data["entry"], *spec.get("extra", [])]
            info = {k:data[k] for k in ("id","version","platform")}
            info["files"] = {name:hashlib.sha256(z.read(prefix+name)).hexdigest() for name in names}
            raw = json.dumps(info, sort_keys=True, separators=(",",":")).encode()
            approvals["signatures"][data["id"]] = key.sign(raw).hex()
        if opt := config.get("maintenance"):
            helper = opt["helper"]
            record = dict(version=args.archive.name.split("-")[1].removeprefix("v"), platform="windows",
                          archive=args.archive.name, sha256=approvals["sha256"],
                          helper=helper, helper_sha256=hashlib.sha256(z.read(helper)).hexdigest(),
                          path=config["apps"][opt["member"]]["path"])
            raw = json.dumps(record,sort_keys=True,separators=(",",":")).encode()
            approvals["platform"] = key.sign(raw).hex()
    print(json.dumps(approvals,sort_keys=True))


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Safety checks required")
    main()
