"""A01: build in two clean layouts and exercise the release processes over real pipes."""

import hashlib
import os
from pathlib import Path
import shutil
import struct
import subprocess as sp
import tempfile
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
EXE = ".exe" if os.name == "nt" else ""
HEADER = struct.Struct(">2sBBII")
LIST, PROBE, HELLO, EXIT = 1, 2, 3, 4
OK, ERROR = 128, 255


def request(op, seq=1, length=0):
    return HEADER.pack(b"PH", 1, op, seq, length)


def session(binary, *ops):
    data = b"".join(request(op, i) for i, op in enumerate(ops, 1))
    with sp.Popen([binary, "--stdio"], stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.PIPE) as proc:
        try:
            replies, err = proc.communicate(data, timeout=10)
        except sp.TimeoutExpired:
            proc.kill()
            raise
        assert proc.returncode == 0, (binary, proc.returncode, err)
    result = []
    for i in range(1, len(ops) + 1):
        tag, version, code, seq, size = HEADER.unpack_from(replies)
        assert (tag, version, seq) == (b"PH", 1, i)
        replies = replies[HEADER.size:]
        assert size <= min(len(replies), 65536)
        result.append((code, replies[:size]))
        replies = replies[size:]
    assert not replies
    return proc.pid, result


def exercise(folder):
    manager = folder / ("plughelm" + EXE)
    runtime = folder / ("plughelm-runtime" + EXE)
    apps = folder / "plugins"
    before = set(folder.iterdir())
    assert not apps.exists()
    sp.run([manager], stdin=sp.DEVNULL, timeout=5, check=True)
    log = folder / "data/logs/plughelm.log"
    assert log.is_file()
    assert set(folder.iterdir()) == before | {folder / "data"}
    assert sp.run([manager, "--invalid"], capture_output=True, timeout=5).returncode != 0
    empty = [(OK, b"[]"), (OK, b"")]
    assert session(manager, LIST, EXIT)[1] == empty
    assert set(folder.iterdir()) == before | {folder / "data"}
    apps.mkdir()
    assert session(manager, LIST, EXIT)[1] == empty
    assert not list(apps.iterdir())
    pid, items = session(manager, PROBE, LIST, EXIT)
    assert items[0][0] == OK and int(items[0][1]) not in (0, pid), items
    assert items[1:] == empty
    pid, items = session(runtime, HELLO, EXIT)
    assert items == [(OK, str(pid).encode()), (OK, b"")]
    # Disconnect without a shutdown frame: neither endpoint may outlive the pipe.
    assert session(manager, LIST)[1] == empty[:1]
    assert session(runtime, HELLO)[1][0][0] == OK
    assert session(runtime, EXIT, HELLO, HELLO, EXIT)[1][::2] == [
        (ERROR, b"not_ready"), (ERROR, b"already_ready")
    ]
    assert session(manager, 99, LIST, EXIT)[1] == [(ERROR, b"unsupported"), *empty]
    for malformed in (b"PH", b"PH\x02" + request(LIST)[3:], request(LIST, 2),
                      request(LIST, 1, 65537), request(LIST) * 2):
        bad = sp.run([manager, "--stdio"], input=malformed, capture_output=True, timeout=3)
        assert bad.returncode != 0
        assert len(bad.stdout) == (14 if malformed == request(LIST) * 2 else 0)
    import json
    (folder/'data').mkdir(exist_ok=True)
    (folder/'data/plugin.yml').write_text(json.dumps(dict(children=[dict(id='example',name='Example')])))
    reply = session(manager, LIST)[1][0]
    assert reply[0] == OK and json.loads(reply[1])[0]["status"] == "invalid"
    print("PASS missing/empty catalog, probe, disconnect, frame errors, unrecognized package")


def faults(folder):
    manager = folder / ("plughelm" + EXE)
    runtime = folder / ("plughelm-runtime" + EXE)
    expected = [(ERROR, b"runtime_unavailable"), (OK, b"[]"), (OK, b"")]
    assert session(manager, PROBE, LIST, EXIT)[1] == expected
    sp.run(["rustc", HERE / "fault_runtime.rs", "-o", runtime], check=True)
    start = time.monotonic()
    assert session(manager, PROBE, LIST, EXIT)[1] == expected
    assert time.monotonic() - start < 5
    (folder / "stall").touch()
    start = time.monotonic()
    assert session(manager, PROBE, LIST, EXIT)[1] == expected
    elapsed = time.monotonic() - start
    assert 4.9 <= elapsed < 9, elapsed
    print(f"PASS missing runtime, wrong PID, stalled runtime recovered in {elapsed:.2f}s")


def build(folder, core_only):
    omit = {".git", "target", "apps", "plugins", "sdk", "libs", "__pycache__"}
    if core_only:
        shutil.copytree(ROOT / "core", folder / "core", ignore=shutil.ignore_patterns("target", "libs", "test", "__pycache__"))
    else:
        # Skip external checkouts before descending into any directory junction.
        shutil.copytree(ROOT, folder, ignore=lambda path, names: omit.intersection(names))
    assert not (folder / "libs").exists()
    cargo = ["cargo", "build", "--manifest-path", "core/Cargo.toml", "--release", "--frozen"]
    sp.run(cargo, cwd=folder, check=True, env={**os.environ, "CARGO_TARGET_DIR": str(folder / "out")})
    portable = folder / "portable 测试"
    portable.mkdir()
    for name in ["plughelm", "plughelm-runtime"]:
        artifact = folder / "out/release" / (name + EXE)
        shutil.copy2(artifact, portable)
        print(folder.name, name, hashlib.sha256(artifact.read_bytes()).hexdigest())
    exercise(portable)
    return portable / ("plughelm" + EXE)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O; assertions are required")
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        manager = build(root / "core-only", True)
        build(root / "without-apps", False)
        shutil.copy2(manager, root)
        faults(root)
