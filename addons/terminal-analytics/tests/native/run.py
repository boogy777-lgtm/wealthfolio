"""Run unmodified Wealthfolio ZIP and lifecycle code on test profiles. Python 3.11+."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import tomllib
import zipfile

HERE = Path(__file__).resolve().parent
REVS = ("e20d9f790649f0e5068ab71e74aa722a671aa266", "9de018c185a27e31bad5def2b023323004baf166")


def prepare(src, commit, dest, sqlite):
    """Use tracked content, never edit or build inside Wealthfolio."""
    def read(name):
        return subprocess.check_output(["git", "-C", str(src), "show", f"{commit}:{name}"])

    version = tomllib.loads(read("Cargo.toml").decode())["workspace"]["package"]["version"]
    modules = dest / "src/addons"
    modules.mkdir(parents=True)
    for name in ("Cargo.lock", "Cargo.toml"):
        template = (HERE / (name + ".in")).read_text(encoding="utf-8")
        (dest / name).write_text(template.replace("@VERSION@", version), encoding="utf-8")
    shutil.copyfile(HERE / "lib.rs", dest / "src/lib.rs")
    for name in ("addon_traits", "models", "service", "storage_repository", "tests"):
        code = read(f"crates/core/src/addons/{name}.rs")
        (modules / (name + ".rs")).write_bytes(code)
        if name == "service":
            print(f"Wealthfolio {version} @ {commit}, service.rs SHA256 {hashlib.sha256(code).hexdigest()}", flush=True)

    # Keep only data types and error constants at the edges of unrelated modules.
    errors = read("crates/core/src/errors.rs")
    keys = re.findall(rb"^pub const ADDON_(?:MAIN_FILE_MISSING|MANIFEST_MISSING|NEEDS_NEWER_VERSION):.*$", errors, re.M)
    if len(keys) != 3:
        raise ValueError("Host error codes changed")
    (dest / "src/errors.rs").write_bytes(b"\n".join(keys))
    network = read("crates/core/src/addons/network.rs")
    types = network[network.index(b"#[derive("):network.index(b"pub async fn perform_addon_network_request")]
    (modules / "network_types.rs").write_bytes(types)
    if sqlite:
        package = dest / "src"
        storage = package / "persistent"
        storage.mkdir()
        base = "crates/storage-sqlite/src/"
        (storage / "mod.rs").write_bytes(read(base + "addons/mod.rs"))
        impl = read(base + "addons/storage.rs").split(b"#[cfg(test)]", 1)[0]
        (storage / "storage.rs").write_bytes(impl)
        (package / "migration.sql").write_bytes(read(
            "crates/storage-sqlite/migrations/2026-07-08-000001_addon_storage/up.sql"))
        schema = re.search(rb"diesel::table! \{\s+addon_storage \(.*?\n\}", read(base + "schema.rs"), re.S)[0]
        (package / "schema.rs").write_bytes(schema)
        utils = re.search(rb"pub\(crate\) fn stable_id\(.*?\n\}", read(base + "utils.rs"), re.S)[0]
        (package / "utils.rs").write_bytes(utils)
        with (package / "errors.rs").open("a") as out:
            out.write("\npub type StorageError = diesel::result::Error;\n")
            out.write("pub type Result<T> = std::result::Result<T,StorageError>;\n")
        shutil.copyfile(HERE / "sqlite.rs", package / "sqlite.rs")
        print("Storage: AddonStorageRepository with Diesel + SQLite file, isolated writer", flush=True)
    return version


def make_fixtures(package, profiles, previous=None):
    shutil.copyfile(package, profiles / "current.zip")
    with zipfile.ZipFile(package) as archive:
        manifest = json.loads(archive.read("manifest.json"))
        if len(archive.namelist()) != len(set(archive.namelist())) or archive.testzip() is not None:
            raise ValueError("Duplicate entries or damaged ZIP")
        script = manifest["main"]
        (profiles / "expected.js").write_bytes(archive.read(script))
        for name, updates in [
            ("incompatible.zip", {"minWealthfolioVersion": "999.0.0"}),
        ]:
            with zipfile.ZipFile(profiles / name, "w", zipfile.ZIP_DEFLATED) as out:
                for path in archive.namelist():
                    data = archive.read(path)
                    if path == "manifest.json":
                        data = json.dumps(manifest | updates).encode()
                    out.writestr(path, data)
    if previous is not None:
        shutil.copyfile(previous, profiles / "fixture.zip")
    return manifest


def run():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("zip", type=Path)
    cli.add_argument("fork", type=Path)
    cli.add_argument("upstream", type=Path, nargs="?", help="Optional second pinned host")
    cli.add_argument("--previous-zip", type=Path, required=True, help="Original terminal-analytics 0.1.0 ZIP")
    cli.add_argument("--sqlite", action="store_true", help="Exercise file-backed Diesel settings")
    cli.add_argument("--runtime-dir", type=Path, help="Write normalized runtime payloads")
    args = cli.parse_args()
    digest = hashlib.sha256(args.zip.read_bytes()).hexdigest()
    print(f"{args.zip.name} SHA256 {digest}", flush=True)
    subprocess.run(["rustc", "-V"], check=True)
    with tempfile.TemporaryDirectory(prefix="wf-qa-") as tmp:
        root = Path(tmp).resolve()
        profiles = root / "profiles"
        profiles.mkdir()
        manifest = make_fixtures(args.zip, profiles, args.previous_zip)
        for i, host in enumerate((args.fork, args.upstream) if args.upstream else (args.fork,)):
            build = root / f"host-{i}"
            version = prepare(host, REVS[i], build, args.sqlite)
            run_temp = root / f"tmp-{i}"
            run_temp.mkdir()
            env = dict(os.environ, QA_PROFILE_DIR=str(profiles), QA_INSTALL_SHARED=str(1-i),
                       QA_SHA256=digest, QA_ID=manifest["id"], QA_VERSION=manifest["version"],
                       TMPDIR=str(run_temp), TEMP=str(run_temp), TMP=str(run_temp))
            env.setdefault("CARGO_TARGET_DIR", str(root / "target"))
            # Skip only developer-server tests that exercise the network boundary.
            features = ["--features", "sqlite"] if args.sqlite else []
            subprocess.run(["cargo", "test", "--lib", "--locked", *features, "--", "--skip", "test_dev_manifest",
                            "--test-threads=1"], cwd=build, env=env, check=True)
            data = (profiles / "runtime.json").read_bytes()
            meta = json.loads(data)["metadata"]
            permissions = sorted(f"{p['category']}.{f['name']}" for p in meta["permissions"] for f in p["functions"])
            print(f'Loaded {meta["id"]} {meta["version"]}, {len(meta["contributes"]["routes"])} routes, '
                  f'permissions after scan: {permissions}', flush=True)
            if args.runtime_dir:
                args.runtime_dir.mkdir(parents=True, exist_ok=True)
                (args.runtime_dir / (version + ".json")).write_bytes(data)
            # Next test executable reuses only the shared package directory.
            for folder in ("fresh", "replacement", "rollback", "lifecycle"):
                shutil.rmtree(profiles / folder)
            (profiles / "runtime.json").unlink()


if __name__ == "__main__":
    run()
