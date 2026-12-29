"""Build two one-request CLI executables for the Playwright host test."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from run import HERE, REVS, prepare


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fork", type=Path)
    parser.add_argument("upstream", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, CARGO_PROFILE_DEV_DEBUG="0", CARGO_PROFILE_DEV_INCREMENTAL="false")
    with tempfile.TemporaryDirectory(prefix="wf-ipc-") as tmp:
        target = Path(env.get("CARGO_TARGET_DIR", Path(tmp) / "target")).resolve()
        env["CARGO_TARGET_DIR"] = str(target)
        for i, repo in enumerate((args.fork, args.upstream)):
            build = Path(tmp) / f"host-{i}"
            version = prepare(repo, REVS[i], build, sqlite=True)
            main_rs = build / "src/main.rs"
            (build / "src/lib.rs").rename(main_rs)
            with main_rs.open("ab") as out:
                out.write(b"\n" + (HERE / "bridge.rs").read_bytes())
            subprocess.run(["cargo", "build", "--locked", "--features", "sqlite"],
                           cwd=build, env=env, check=True)
            ext = ".exe" if os.name == "nt" else ""
            output = args.out / (version + ext)
            shutil.copy(target / "debug" / ("wf-local-addon-qa" + ext), output)
            print(f"Built {output}", flush=True)


if __name__ == "__main__":
    main()
