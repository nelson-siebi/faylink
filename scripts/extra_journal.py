"""Local optional transfer history. No source URLs or credentials are stored."""
import sqlite3
import time
from pathlib import Path

MAX_RECORDS = 128
RETRYABLE = frozenset(("failed", "cancelled", "interrupted"))


class ExtraJournal:
    def __init__(self, root):
        root = Path(root)
        root.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.lock = sqlite3.connect(root / "owner.sqlite", timeout=0)
        self.db = None
        try:
            self.lock.execute("BEGIN IMMEDIATE")
            self.db = sqlite3.connect(root / "history.sqlite", timeout=1)
            self.db.row_factory = sqlite3.Row
            self.db.execute("PRAGMA synchronous=FULL")
            self.db.execute("""CREATE TABLE IF NOT EXISTS attempts (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                kind TEXT NOT NULL CHECK(kind IN ('hls','dash','ftp','https')),
                destination TEXT NOT NULL,
                state TEXT NOT NULL CHECK(state IN ('running','completed','failed','cancelled','interrupted')),
                bytes INTEGER NOT NULL CHECK(bytes >= 0),
                updated INTEGER NOT NULL
            )""")
            schema = self.db.execute("SELECT sql FROM sqlite_master WHERE name='attempts'").fetchone()[0]
            if "'https'" not in schema:
                with self.db:
                    self.db.execute("BEGIN IMMEDIATE")
                    self.db.execute("CREATE TABLE attempts_v2 (id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL CHECK(kind IN ('hls','dash','ftp','https')), destination TEXT NOT NULL, state TEXT NOT NULL CHECK(state IN ('running','completed','failed','cancelled','interrupted')), bytes INTEGER NOT NULL CHECK(bytes >= 0), updated INTEGER NOT NULL)")
                    self.db.execute("INSERT INTO attempts_v2 SELECT * FROM attempts")
                    self.db.execute("DROP TABLE attempts")
                    self.db.execute("ALTER TABLE attempts_v2 RENAME TO attempts")
            # Exclusive ownership proves no prior desktop writer is alive.
            with self.db:
                self.db.execute("UPDATE attempts SET state='interrupted', updated=? WHERE state='running'", (int(time.time()),))
        except Exception:
            self.close()
            raise

    def begin(self, kind, destination):
        if kind not in ("hls", "dash", "ftp", "https"):
            raise ValueError("unknown protocol")
        dest = str(destination)
        if not dest or len(dest.encode("utf-8")) > 8192:
            raise ValueError("destination too long")
        with self.db:
            result = self.db.execute(
                "INSERT INTO attempts(kind,destination,state,bytes,updated) VALUES(?,?,'running',0,?)",
                (kind, dest, int(time.time())))
            self.db.execute("""DELETE FROM attempts WHERE id IN (
                SELECT id FROM attempts WHERE state != 'running' ORDER BY id DESC LIMIT -1 OFFSET ?
            )""", (MAX_RECORDS - 1,))
            return result.lastrowid

    def finish(self, attempt, state, count):
        if state not in ("completed", "failed", "cancelled") or count < 0:
            raise ValueError("invalid attempt outcome")
        with self.db:
            result = self.db.execute(
                "UPDATE attempts SET state=?,bytes=?,updated=? WHERE id=? AND state='running'",
                (state, count if state == "completed" else 0, int(time.time()), attempt))
            if result.rowcount != 1:
                raise ValueError("attempt is not running")

    def history(self):
        return [dict(row) for row in self.db.execute(
            "SELECT id,kind,destination,state,bytes,updated FROM attempts ORDER BY id DESC LIMIT ?", (MAX_RECORDS,))]

    def close(self):
        if self.db is not None:
            self.db.close()
            self.db = None
        if self.lock is not None:
            self.lock.close()
            self.lock = None
