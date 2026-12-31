"""Compile trusted Rust layouts and write or check their adjacent .rc files."""
import argparse
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("sources", type=Path, nargs="+")
    cli.add_argument("--check", action="store_true")
    cli.add_argument("--shared-adapter", type=Path, help="emit the common resize code once")
    args = cli.parse_args()
    crate = Path(__file__).resolve().parent
    with tempfile.TemporaryDirectory() as work:
        tmp = Path(work)
        build = sp.check_output([os.environ.get("CARGO", "cargo"), "build", "--manifest-path", crate / "Cargo.toml",
                                 "--target-dir", tmp, "--frozen", "--features", "win32-rc",
                                 "--message-format=json-render-diagnostics"])
        libs = {event["target"]["name"]: Path(name) for event in map(json.loads, build.splitlines())
                if event["reason"] == "compiler-artifact" for name in event["filenames"] if name.endswith(".rlib")}
        lib = libs.pop("dialog_layout")
        rustc = [os.environ.get("RUSTC", "rustc"), "--edition=2024"]
        for directory in {p.parent for p in libs.values()}:
            rustc.extend(["-L", f"dependency={directory}"])
        common = None
        for i, source in enumerate(args.sources):
            if source.suffix != ".rs":
                cli.error("expected a Rust source file")
            exe = tmp / f"gen{i}{'.exe' if os.name == 'nt' else ''}"
            sp.run([*rustc, source, "--extern", f"dialog_layout={lib}", "-o", exe], check=True)
            body = sp.check_output([exe]).decode("utf-8").replace("\r\n", "\n")
            rc, _, resize = body.partition("// --- dialog-layout:resize.rs ---\n")
            save(source.with_suffix(".rc"), source, rc, args.check)
            if resize:
                if args.shared_adapter:
                    table, marker, adapter = resize.partition("\n];\n")
                    if not marker:
                        cli.error("missing control table")
                    shared = args.shared_adapter
                    if common is None:
                        common = adapter
                        save(shared, Path("dialog-layout"), adapter, args.check)
                    elif common != adapter:
                        cli.error("shared layouts need the same adapter options")
                    relative = Path(os.path.relpath(shared, source.parent)).as_posix()
                    resize = table + marker + f'include!("{relative}");\n'
                save(source.with_name(source.stem + "_resize.rs"), source, resize, args.check)


def save(output, source, body, check):
    data = f"// Generated from {source.name}; edit the Rust layout instead.\n{body}"
    if output.is_file() and output.read_text(encoding="utf-8") == data:
        print("OK", output)
    elif check:
        raise SystemExit(f"Stale or missing generated resource: {output}")
    else:
        with tempfile.TemporaryDirectory(dir=output.parent) as staging:
            new = Path(staging) / output.name
            new.write_bytes(data.encode("utf-8"))
            new.replace(output)
        print("Updated", output)


if __name__ == "__main__":
    main()
