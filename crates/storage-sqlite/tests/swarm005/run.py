"""SWARM-005-INTEGRATION • Linux, Rust 1.99.1, Python 3.11+, Node 24. Pass the 0.3.0 add-on ZIP as the sole argument."""
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = Path(os.environ.get("WF005_BUILD_ROOT", HERE.parents[3])).resolve()
LIBS = {"diesel", "wealthfolio_storage_sqlite", "wealthfolio_core", "serde", "serde_json",
        "sha2", "hex", "tempfile", "rusqlite", "tokio", "rust_decimal", "chrono", "analytics_kernel"}


def compile_tests(dest):
    # Build the storage crate and link this test harness to its production algorithms.
    args = ["rustc", "--edition=2021", "--test", "-Dwarnings", str(HERE / "bench.rs"), "-o", str(dest)]
    paths, libs = set(), {}
    for package in (["-p", "wealthfolio-storage-sqlite"],):
        cmd = ["cargo", "build", "--locked", "--message-format=json-render-diagnostics", *package]
        for line in sp.check_output(cmd, cwd=ROOT, text=True).splitlines():
            msg = json.loads(line)
            if msg["reason"] == "build-script-executed":
                paths.update(msg["linked_paths"])
            if msg["reason"] != "compiler-artifact":
                continue
            for name in msg["filenames"]:
                path = Path(name)
                if path.suffix != ".rlib":
                    continue
                paths.add("dependency=" + str(path.parent))
                lib = msg["target"]["name"]
                # Exclude host-only proc-macro dependencies and the older transitive sha2.
                if lib == "serde" and "rc" not in msg["features"]:
                    continue
                if lib == "sha2" and "#sha2@0.11." not in msg["package_id"]:
                    continue
                if lib in LIBS:
                    if lib in libs and libs[lib] != path:
                        raise ValueError(f"multiple builds of {lib}")
                    libs[lib] = path
    if LIBS != libs.keys():
        raise ValueError(f"missing libraries: {LIBS - libs.keys()}")
    for path in sorted(paths):
        args.extend(["-L", path])
    for name, path in sorted(libs.items()):
        args.extend(["--extern", f"{name}={path}"])
    sp.run(args, cwd=ROOT, check=True)


def main():
    if len(sys.argv) != 2:
        raise SystemExit("usage: python3 run.py /path/to/terminal-analytics-0.3.0.zip")
    addon = Path(sys.argv[1]).resolve(strict=True)
    os.chdir(ROOT)
    os.environ.setdefault("CARGO_PROFILE_DEV_DEBUG", "0")
    os.environ.setdefault("CARGO_INCREMENTAL", "0")
    sp.run(["rustc", "-V"], check=True)
    with tempfile.TemporaryDirectory(prefix="wf005-") as tmp:
        binary = Path(tmp) / "bench"
        output = Path(tmp) / "native.ndjson"
        compile_tests(binary)
        sp.run([binary, "--nocapture", "--test-threads=1"], check=True,
               env=dict(os.environ, WF005_ZIP=str(addon), WF005_ROWS=str(output)))
        sp.run(["node", HERE / "oracle.mjs", addon, output], check=True)


if __name__ == "__main__":
    main()
