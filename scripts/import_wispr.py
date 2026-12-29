"""Import dictionary entries from Wispr Flow's local database into Murmur.

Reads %APPDATA%\\Wispr Flow\\flow.sqlite (table Dictionary, isDeleted=0) and inserts each
phrase/replacement into Murmur's dictionary table (%APPDATA%\\cc.crenel.murmur\\history.db),
skipping phrases Murmur already has.

usage: python scripts/import_wispr.py [--wispr PATH] [--db PATH]
"""
import argparse
import os
import shutil
import sqlite3
import tempfile
import time


def default_paths():
    appdata = os.environ.get("APPDATA", "")
    return (
        os.path.join(appdata, "Wispr Flow", "flow.sqlite"),
        os.path.join(appdata, "cc.crenel.murmur", "history.db"),
    )


def main() -> None:
    w_def, m_def = default_paths()
    ap = argparse.ArgumentParser()
    ap.add_argument("--wispr", default=w_def)
    ap.add_argument("--db", default=m_def)
    args = ap.parse_args()
    if not os.path.exists(args.wispr):
        raise SystemExit(f"Wispr Flow database not found: {args.wispr}")
    if not os.path.exists(args.db):
        raise SystemExit(f"Murmur database not found: {args.db} (launch Murmur once first)")

    # Work on a copy of the Wispr DB so its WAL is read consistently while the app is running.
    with tempfile.TemporaryDirectory() as td:
        for ext in ("", "-wal", "-shm"):
            src = args.wispr + ext
            if os.path.exists(src):
                shutil.copy2(src, os.path.join(td, "flow.sqlite" + ext))
        w = sqlite3.connect(os.path.join(td, "flow.sqlite"))
        rows = []
        try:
            cur = w.execute(
                "SELECT phrase, replacement FROM Dictionary WHERE isDeleted = 0 AND phrase IS NOT NULL"
            )
            for phrase, replacement in cur.fetchall():
                p = (phrase or "").strip()
                r = (replacement or "").strip()
                if p:
                    rows.append((p, r))
        except sqlite3.Error as e:
            raise SystemExit(f"Could not read Wispr dictionary: {e}")
        finally:
            w.close()

    m = sqlite3.connect(args.db)
    m.execute(
        """CREATE TABLE IF NOT EXISTS dictionary (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            phrase TEXT NOT NULL,
            replacement TEXT DEFAULT '',
            enabled INTEGER DEFAULT 1,
            created INTEGER NOT NULL
        )"""
    )
    existing = {p.strip().lower() for (p,) in m.execute("SELECT phrase FROM dictionary")}
    now = int(time.time() * 1000)
    added = 0
    for phrase, replacement in rows:
        if phrase.lower() in existing:
            continue
        m.execute(
            "INSERT INTO dictionary (phrase, replacement, enabled, created) VALUES (?, ?, 1, ?)",
            (phrase, replacement, now),
        )
        existing.add(phrase.lower())
        added += 1
    m.commit()
    total = m.execute("SELECT COUNT(*) FROM dictionary").fetchone()[0]
    m.close()
    print(f"wispr entries: {len(rows)} · imported: {added} · murmur dictionary now: {total}")


if __name__ == "__main__":
    main()
