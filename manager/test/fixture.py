"""Standalone protocol peer used only inside disposable test directories."""
import json
import sys
import time
from pathlib import Path

settings = {}
Path("created").write_text("1")
for line in sys.stdin:
    request = json.loads(line)
    method = request["method"]
    params = request["params"]
    reply = {"id": request["id"], "instance": request["instance"]}
    if method == "hello":
        if Path("hang").exists():
            time.sleep(20)
        if Path("wrong").exists():
            reply["instance"] = "other"
        reply["result"] = params
    elif method == "validate":
        reply["result"] = {"valid": params["settings"].get("n", 0) >= 0}
    elif method in ("start", "reload"):
        if method == "reload" and params["settings"].get("reject"):
            reply["error"] = "refused"
        else:
            settings = params["settings"]
            reply["result"] = {"ready": True, "applied": True, "revision": params["revision"]}
    elif method == "stop":
        if Path("slow-stop").exists():
            time.sleep(20)
        Path("clean").touch()
        reply["result"] = {"stopped": True}
    elif method == "echo":
        if params == "delay":
            time.sleep(5.35)
        if params == "crash":
            sys.exit(2)
        if params == "overflow":
            print("a" * 65537, flush=True)
            break
        reply["result"] = [params, settings]
    else:
        reply["error"] = "unsupported"
    print(json.dumps(reply), flush=True)
    if method == "stop":
        break
