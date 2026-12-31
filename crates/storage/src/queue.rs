//! Persistent batch journal, deliberately storing no URL or path plaintext.
use super::{check_regular_if_exists, sync_directory, StorageError};
use faylink_domain::TaskId;
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    fs::{self, File, OpenOptions},
    path::Path,
    sync::Mutex,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueStatus {
    Pending = 0,
    Running = 1,
    Completed = 2,
    Failed = 3,
    NeedsReview = 4,
}

impl QueueStatus {
    fn decode(value: i64) -> Result<Self, StorageError> {
        match value {
            0 => Ok(Self::Pending),
            1 => Ok(Self::Running),
            2 => Ok(Self::Completed),
            3 => Ok(Self::Failed),
            4 => Ok(Self::NeedsReview),
            _ => Err(StorageError::InvalidCheckpoint),
        }
    }
}

pub struct QueueJournal {
    db: Mutex<Connection>,
    _lock: File,
}

fn key(id: TaskId) -> String {
    format!("{:032x}", id.get())
}

impl QueueJournal {
    /// Bind one journal to an immutable manifest fingerprint. The caller must
    /// re-supply the same manifest; the journal alone cannot resolve sources.
    pub fn open(root: &Path, fingerprint: [u8; 32], ids: &[TaskId]) -> Result<Self, StorageError> {
        if ids.is_empty() || ids.len() > 1024 || !fs::symlink_metadata(root)?.is_dir() {
            return Err(StorageError::InvalidPath);
        }
        for name in [
            "queue.lock",
            "queue.sqlite3",
            "queue.sqlite3-journal",
            "queue.sqlite3-wal",
            "queue.sqlite3-shm",
        ] {
            check_regular_if_exists(&root.join(name))?;
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("queue.lock"))?;
        lock.try_lock().map_err(|_| StorageError::Busy)?;
        let mut db = Connection::open(root.join("queue.sqlite3"))?;
        db.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL;")?;
        let tx = db.transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS queue_meta (id INTEGER PRIMARY KEY CHECK(id=1), version INTEGER NOT NULL, fingerprint BLOB NOT NULL);
            CREATE TABLE IF NOT EXISTS jobs (position INTEGER NOT NULL UNIQUE, id TEXT PRIMARY KEY, status INTEGER NOT NULL CHECK(status BETWEEN 0 AND 4));")?;
        let previous: Option<(i64, Vec<u8>)> = tx
            .query_row(
                "SELECT version,fingerprint FROM queue_meta WHERE id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((version, old)) = previous {
            if version != 1 || old.as_slice() != fingerprint {
                return Err(StorageError::SourceChanged);
            }
            let count: i64 = tx.query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))?;
            if count != ids.len() as i64 {
                return Err(StorageError::InvalidCheckpoint);
            }
            for (position, id) in ids.iter().enumerate() {
                let stored: String = tx.query_row(
                    "SELECT id FROM jobs WHERE position=?1",
                    [position as i64],
                    |r| r.get(0),
                )?;
                if stored != key(*id) {
                    return Err(StorageError::InvalidCheckpoint);
                }
            }
        } else {
            tx.execute(
                "INSERT INTO queue_meta VALUES (1,1,?1)",
                [fingerprint.as_slice()],
            )?;
            for (position, id) in ids.iter().enumerate() {
                tx.execute(
                    "INSERT INTO jobs VALUES (?1,?2,0)",
                    params![position as i64, key(*id)],
                )?;
            }
        }
        // A killed worker is never still running after this exclusive reopen.
        tx.execute("UPDATE jobs SET status=0 WHERE status=1", [])?;
        tx.commit()?;
        sync_directory(root)?;
        Ok(Self {
            db: Mutex::new(db),
            _lock: lock,
        })
    }

    pub fn status(&self, id: TaskId) -> Result<QueueStatus, StorageError> {
        let db = self.db.lock().map_err(|_| StorageError::Poisoned)?;
        let status = db.query_row("SELECT status FROM jobs WHERE id=?1", [key(id)], |r| {
            r.get(0)
        })?;
        QueueStatus::decode(status)
    }

    pub fn transition(
        &self,
        id: TaskId,
        expected: QueueStatus,
        next: QueueStatus,
    ) -> Result<(), StorageError> {
        let allowed = matches!(
            (expected, next),
            (
                QueueStatus::Pending,
                QueueStatus::Running | QueueStatus::NeedsReview
            ) | (
                QueueStatus::Running,
                QueueStatus::Pending
                    | QueueStatus::Completed
                    | QueueStatus::Failed
                    | QueueStatus::NeedsReview
            ) | (QueueStatus::Failed, QueueStatus::Pending)
        );
        if !allowed {
            return Err(StorageError::InvalidCheckpoint);
        }
        let db = self.db.lock().map_err(|_| StorageError::Poisoned)?;
        if db.execute(
            "UPDATE jobs SET status=?1 WHERE id=?2 AND status=?3",
            params![next as i64, key(id), expected as i64],
        )? != 1
        {
            return Err(StorageError::InvalidCheckpoint);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_manifest_recovery_and_terminal_states() {
        let root = tempfile::tempdir().unwrap();
        let a = TaskId::new(1).unwrap();
        let b = TaskId::new(2).unwrap();
        let ids = [a, b];
        let fingerprint = [7; 32];
        let journal = QueueJournal::open(root.path(), fingerprint, &ids).unwrap();
        assert!(QueueJournal::open(root.path(), fingerprint, &ids).is_err());
        journal
            .transition(a, QueueStatus::Pending, QueueStatus::Running)
            .unwrap();
        journal
            .transition(b, QueueStatus::Pending, QueueStatus::Running)
            .unwrap();
        journal
            .transition(b, QueueStatus::Running, QueueStatus::Completed)
            .unwrap();
        drop(journal);
        assert!(QueueJournal::open(root.path(), [8; 32], &ids).is_err());
        let journal = QueueJournal::open(root.path(), fingerprint, &ids).unwrap();
        assert_eq!(journal.status(a).unwrap(), QueueStatus::Pending);
        assert_eq!(journal.status(b).unwrap(), QueueStatus::Completed);
        assert!(journal
            .transition(b, QueueStatus::Completed, QueueStatus::Pending)
            .is_err());
    }
}
