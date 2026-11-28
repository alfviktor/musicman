#!/usr/bin/env python3
"""Read Musicman's local listening history from a paired iPhone or an existing copy."""
import argparse
import hashlib
import json
import sqlite3
import subprocess
import tempfile
from contextlib import closing
from pathlib import Path

SOURCE = "Library/Application Support/Pocketwheel/Listening/listening.sqlite3"


def device_copy(device, bundle, directory):
    # The phone uses SQLite rollback journaling. Verify two stable copies across commits.
    previous = None
    for attempt in range(5):
        dest = directory / f"listening-{attempt}.sqlite3"
        subprocess.run(
            ["xcrun", "devicectl", "--timeout", "30", "device", "copy", "from", "--device", device,
             "--domain-type", "appDataContainer", "--domain-identifier", bundle, "--source", SOURCE,
             "--destination", str(dest)], check=True, stdout=subprocess.DEVNULL,
        )
        digest = hashlib.sha256(dest.read_bytes()).digest()
        if digest == previous:
            with closing(sqlite3.connect(dest.resolve().as_uri() + "?mode=ro", uri=True)) as db:
                if db.execute("PRAGMA quick_check").fetchone() == ("ok",):
                    return dest
        previous = digest
    raise RuntimeError("The database changed during the read. Retry after a playback checkpoint.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--device", help="paired iPhone name or identifier")
    source.add_argument("--database", type=Path, help="a previously copied listening.sqlite3")
    parser.add_argument("--bundle", default="dev.musicman.player")
    parser.add_argument("--mode", choices=["Workout", "Work", "all"], default="Workout")
    parser.add_argument("--ratings", action="store_true", help="show all current ratings, including unplayed tracks")
    parser.add_argument("--sort", choices=["recent", "skips", "listening", "rating"], default="recent")
    parser.add_argument("--limit", default=50, type=int)
    args = parser.parse_args()
    if args.limit < 1:
        parser.error("--limit must be positive")
    with tempfile.TemporaryDirectory(prefix="musicman-insights-") as workspace:
        path = args.database or device_copy(args.device, args.bundle, Path(workspace))
        with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)) as db:
            db.row_factory = sqlite3.Row
            if args.ratings:
                rows = db.execute("SELECT * FROM ratings ORDER BY rated_at DESC LIMIT ?", [args.limit])
            else:
                where = "" if args.mode == "all" else "WHERE mode = ?"
                params = [] if args.mode == "all" else [args.mode]
                order = {"recent": "last_heard_at", "skips": "skips", "listening": "total_listened_seconds",
                         "rating": "rating"}[args.sort]
                rows = db.execute(f"SELECT * FROM track_insights {where} ORDER BY {order} DESC, last_heard_at DESC, track_id LIMIT ?",
                                  [*params, args.limit])
            print(json.dumps([dict(row) for row in rows], indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
