"""Exercise both pinned Wealthfolio SQL selectors against synthetic SQLite data."""
import argparse
import json
from pathlib import Path
import re
import sqlite3
import subprocess
import tomllib

from run import REVS

ASSET = "SEC:DEMO:XMOS"
CLOSES = [100, 100, 100, 104, 101]


def sdk_row(row):
    # Synthetic boundary, not the Diesel/serde/Tauri bridge.
    return {
        "id": row["id"], "assetId": row["asset_id"], "dataSource": row["source"],
        "currency": row["currency"], "timestamp": row["timestamp"],
        "createdAt": row["created_at"], "notes": row["notes"],
        **{k: int(row[k]) for k in ("open", "high", "low", "close", "adjclose", "volume")},
    }


def check(repo, commit):
    def read(name):
        return subprocess.check_output(["git", "-C", str(repo), "show", f"{commit}:{name}"]).decode()

    version = tomllib.loads(read("Cargo.toml"))["workspace"]["package"]["version"]
    migration = read("crates/storage-sqlite/migrations/2026-01-01-000001_quotes_market_data/up.sql")
    rust = read("crates/storage-sqlite/src/market_data/repository.rs")
    method = rust.split("fn get_historical_quotes(&self,", 1)[1].split("let results:", 1)[0]
    if "priority = SOURCE_PRIORITY_CASE_Q" not in method:
        raise ValueError("Recheck upstream query")
    priority = re.search(r'const SOURCE_PRIORITY_CASE_Q: &str =\s*"([^"]+)"', rust)[1]
    sql = re.search(r'format!\(\s*"([^"]+)"', method)[1].replace("{priority}", priority)
    sql = re.sub(r"\\\n\s*", "", sql)  # Rust multiline string continuations
    db = sqlite3.connect(":memory:")
    db.row_factory = sqlite3.Row
    db.execute("PRAGMA foreign_keys = OFF")
    db.execute(re.search(r"CREATE TABLE quotes_new \(.*?\);", migration, re.S)[0])
    db.execute("ALTER TABLE quotes_new RENAME TO quotes")
    db.execute(re.search(r"CREATE UNIQUE INDEX uq_quotes_asset_day_source.*?;", migration)[0])

    def add(day, close, source="DEMO", asset=ASSET, hour=15):
        stamp = f"{day}T{hour:02d}:00:00Z"
        db.execute("INSERT INTO quotes VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                   (f"{asset}_{day}_{source}", asset, day, source, close, close+1, close-1,
                    close, close, 500, "RUB", None, stamp, stamp))

    for i, price in enumerate(CLOSES):
        add(f"2026-01-{12+i:02d}", price)
    add("2026-01-13", 90, "BROKER", hour=18)   # lower priority even when newer
    add("2026-01-14", 91, "OTHER", hour=10)    # same priority, older
    add("2026-01-15", 92, "MANUAL", asset="SEC:OTHER:XMOS")
    add("2026-01-15", 93, "DEMO", asset="SEC:OTHER:XMOS")
    db.commit()
    db.execute("PRAGMA query_only = ON")
    changes = db.total_changes

    def rows(asset):
        return [sdk_row(row) for row in db.execute(sql, (asset,))]

    result = rows(ASSET)
    if ([r["close"] for r in result] != CLOSES[::-1]
            or any(r["dataSource"] != "DEMO" or r["assetId"] != ASSET for r in result)
            or result != rows(ASSET)
            or [r["close"] for r in rows("SEC:OTHER:XMOS")] != [92]
            or rows("MISSING") or db.total_changes != changes):
        raise AssertionError(f"Quote history mismatch for {commit}")
    db.close()
    print(f"{version} @ {commit} · SQLite {sqlite3.sqlite_version}: 9 rows → 5 DEMO, day DESC, "
          "two equal reads, other asset and missing asset checked, 0 writes")
    return version, result


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("fork", type=Path)
    cli.add_argument("upstream", type=Path, nargs="?")
    cli.add_argument("out", type=Path, nargs="?")
    cli.add_argument("--fork-only-out", type=Path, help="Write only the pinned fork fixture")
    args = cli.parse_args()
    if args.fork_only_out:
        args.out = args.fork_only_out
        hosts = (args.fork,)
    else:
        if not args.upstream or not args.out:
            cli.error("provide upstream and out, or --fork-only-out")
        hosts = (args.fork, args.upstream)
    args.out.mkdir(parents=True, exist_ok=True)
    for repo, ref in zip(hosts, REVS):
        version, result = check(repo, ref)
        (args.out / f"daily-{version}.json").write_text(json.dumps(result, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
