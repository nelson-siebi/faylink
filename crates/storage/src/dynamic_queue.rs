//! Durable dynamic task metadata. A trusted caller rebinds source/path data.
use super::{check_regular_if_exists, sync_directory, StorageError};
use faylink_domain::{Priority, TaskId};
use rusqlite::{params, Connection};
use std::{
    fs::{self, File, OpenOptions},
    path::Path,
    sync::Mutex,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynamicStatus {
    Pending = 0,
    Running = 1,
    Cancelling = 2,
    Completed = 3,
    Cancelled = 4,
    Failed = 5,
    NeedsReview = 6,
    Pausing = 7,
    Paused = 8,
}

impl DynamicStatus {
    fn decode(value: i64) -> Result<Self, StorageError> {
        match value {
            0 => Ok(Self::Pending),
            1 => Ok(Self::Running),
            2 => Ok(Self::Cancelling),
            3 => Ok(Self::Completed),
            4 => Ok(Self::Cancelled),
            5 => Ok(Self::Failed),
            6 => Ok(Self::NeedsReview),
            7 => Ok(Self::Pausing),
            8 => Ok(Self::Paused),
            _ => Err(StorageError::InvalidCheckpoint),
        }
    }

    fn terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Cancelled | Self::Failed | Self::NeedsReview
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DynamicRecord {
    pub task: TaskId,
    pub fingerprint: [u8; 32],
    pub priority: Priority,
    pub status: DynamicStatus,
}

pub struct DynamicJournal {
    db: Mutex<Connection>,
    _lock: File,
    capacity: usize,
}

fn task_key(task: TaskId) -> String {
    format!("{:032x}", task.get())
}

fn priority_code(priority: Priority) -> i64 {
    match priority {
        Priority::Low => 0,
        Priority::Normal => 1,
        Priority::High => 2,
    }
}

fn priority_decode(code: i64) -> Result<Priority, StorageError> {
    match code {
        0 => Ok(Priority::Low),
        1 => Ok(Priority::Normal),
        2 => Ok(Priority::High),
        _ => Err(StorageError::InvalidCheckpoint),
    }
}

const SCHEMA_VERSION: i64 = 2;

fn read_records(
    db: &Connection,
    capacity: usize,
    version: i64,
) -> Result<Vec<DynamicRecord>, StorageError> {
    let mut stmt = db
        .prepare("SELECT position,task,fingerprint,priority,status FROM tasks ORDER BY position")?;
    let mut rows = stmt.query([])?;
    let mut output = Vec::new();
    let mut previous = 0;
    while let Some(row) = rows.next()? {
        if output.len() >= capacity {
            return Err(StorageError::InvalidCheckpoint);
        }
        let position: i64 = row.get(0)?;
        if position <= previous {
            return Err(StorageError::InvalidCheckpoint);
        }
        previous = position;
        let key: String = row.get(1)?;
        let id = u128::from_str_radix(&key, 16).map_err(|_| StorageError::InvalidCheckpoint)?;
        let task = TaskId::new(id).map_err(|_| StorageError::InvalidCheckpoint)?;
        if key != task_key(task) {
            return Err(StorageError::InvalidCheckpoint);
        }
        let fingerprint: Vec<u8> = row.get(2)?;
        let code: i64 = row.get(4)?;
        if version == 1 && code > 6 {
            return Err(StorageError::InvalidCheckpoint);
        }
        output.push(DynamicRecord {
            task,
            fingerprint: fingerprint
                .try_into()
                .map_err(|_| StorageError::InvalidCheckpoint)?,
            priority: priority_decode(row.get(3)?)?,
            status: DynamicStatus::decode(code)?,
        });
    }
    Ok(output)
}

impl DynamicJournal {
    pub fn open(root: &Path, capacity: usize) -> Result<Self, StorageError> {
        if !(1..=1024).contains(&capacity) || !fs::symlink_metadata(root)?.is_dir() {
            return Err(StorageError::InvalidPath);
        }
        for name in [
            "dynamic.lock",
            "dynamic.sqlite3",
            "dynamic.sqlite3-journal",
            "dynamic.sqlite3-wal",
            "dynamic.sqlite3-shm",
        ] {
            check_regular_if_exists(&root.join(name))?;
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("dynamic.lock"))?;
        lock.try_lock().map_err(|_| StorageError::Busy)?;
        let mut db = Connection::open(root.join("dynamic.sqlite3"))?;
        db.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL;")?;
        let tx = db.transaction()?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta (id INTEGER PRIMARY KEY CHECK(id=1), version INTEGER NOT NULL);
             INSERT OR IGNORE INTO meta VALUES (1,1);
             CREATE TABLE IF NOT EXISTS tasks (
                position INTEGER PRIMARY KEY AUTOINCREMENT,
                task TEXT UNIQUE NOT NULL, fingerprint BLOB NOT NULL CHECK(length(fingerprint)=32),
                priority INTEGER NOT NULL CHECK(priority BETWEEN 0 AND 2),
                status INTEGER NOT NULL CHECK(status BETWEEN 0 AND 6));",
        )?;
        let version: i64 = tx.query_row("SELECT version FROM meta WHERE id=1", [], |r| r.get(0))?;
        if !matches!(version, 1 | SCHEMA_VERSION) {
            return Err(StorageError::InvalidCheckpoint);
        }
        // Validate every bounded row before mutating the old schema.
        read_records(&tx, capacity, version)?;
        if version == 1 {
            tx.execute_batch(
                "CREATE TABLE tasks_v2 (
                    position INTEGER PRIMARY KEY AUTOINCREMENT,
                    task TEXT UNIQUE NOT NULL, fingerprint BLOB NOT NULL CHECK(length(fingerprint)=32),
                    priority INTEGER NOT NULL CHECK(priority BETWEEN 0 AND 2),
                    status INTEGER NOT NULL CHECK(status BETWEEN 0 AND 8));
                 INSERT INTO tasks_v2(position,task,fingerprint,priority,status)
                    SELECT position,task,fingerprint,priority,status FROM tasks ORDER BY position;
                 DROP TABLE tasks;
                 ALTER TABLE tasks_v2 RENAME TO tasks;
                 UPDATE meta SET version=2 WHERE id=1;",
            )?;
        }
        // A crash during pause or cancellation may race final publication.
        // Confirmed paused tasks remain paused; never auto-restart them.
        tx.execute("UPDATE tasks SET status=0 WHERE status=1", [])?;
        tx.execute("UPDATE tasks SET status=6 WHERE status IN (2,7)", [])?;
        tx.commit()?;
        sync_directory(root)?;
        Ok(Self {
            db: Mutex::new(db),
            _lock: lock,
            capacity,
        })
    }

    pub fn records(&self) -> Result<Vec<DynamicRecord>, StorageError> {
        let db = self.db.lock().map_err(|_| StorageError::Poisoned)?;
        read_records(&db, self.capacity, SCHEMA_VERSION)
    }

    pub fn insert(
        &self,
        task: TaskId,
        fingerprint: [u8; 32],
        priority: Priority,
    ) -> Result<(), StorageError> {
        let mut db = self.db.lock().map_err(|_| StorageError::Poisoned)?;
        let tx = db.transaction()?;
        let count: i64 = tx.query_row("SELECT count(*) FROM tasks", [], |r| r.get(0))?;
        if count >= self.capacity as i64 {
            return Err(StorageError::InvalidCheckpoint);
        }
        tx.execute(
            "INSERT INTO tasks(task,fingerprint,priority,status) VALUES (?1,?2,?3,0)",
            params![
                task_key(task),
                fingerprint.as_slice(),
                priority_code(priority)
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn reprioritize(&self, task: TaskId, priority: Priority) -> Result<(), StorageError> {
        let db = self.db.lock().map_err(|_| StorageError::Poisoned)?;
        if db.execute(
            "UPDATE tasks SET priority=?1 WHERE task=?2 AND status IN (0,8)",
            params![priority_code(priority), task_key(task)],
        )? != 1
        {
            return Err(StorageError::InvalidCheckpoint);
        }
        Ok(())
    }

    pub fn transition(
        &self,
        task: TaskId,
        old: DynamicStatus,
        new: DynamicStatus,
    ) -> Result<(), StorageError> {
        let valid = matches!(
            (old, new),
            (
                DynamicStatus::Pending,
                DynamicStatus::Running
                    | DynamicStatus::Cancelled
                    | DynamicStatus::NeedsReview
                    | DynamicStatus::Paused
            ) | (
                DynamicStatus::Running,
                DynamicStatus::Pending
                    | DynamicStatus::Completed
                    | DynamicStatus::Failed
                    | DynamicStatus::Cancelling
                    | DynamicStatus::Pausing
                    | DynamicStatus::Cancelled
                    | DynamicStatus::NeedsReview
            ) | (
                DynamicStatus::Cancelling,
                DynamicStatus::Completed
                    | DynamicStatus::Cancelled
                    | DynamicStatus::Failed
                    | DynamicStatus::NeedsReview
            ) | (
                DynamicStatus::Pausing,
                DynamicStatus::Paused
                    | DynamicStatus::Completed
                    | DynamicStatus::Failed
                    | DynamicStatus::NeedsReview
            ) | (
                DynamicStatus::Paused,
                DynamicStatus::Pending | DynamicStatus::Cancelled | DynamicStatus::NeedsReview
            )
        );
        if !valid {
            return Err(StorageError::InvalidCheckpoint);
        }
        let db = self.db.lock().map_err(|_| StorageError::Poisoned)?;
        if db.execute(
            "UPDATE tasks SET status=?1 WHERE task=?2 AND status=?3",
            params![new as i64, task_key(task), old as i64],
        )? != 1
        {
            return Err(StorageError::InvalidCheckpoint);
        }
        Ok(())
    }

    pub fn forget(&self, task: TaskId, status: DynamicStatus) -> Result<(), StorageError> {
        if !status.terminal() {
            return Err(StorageError::InvalidCheckpoint);
        }
        let db = self.db.lock().map_err(|_| StorageError::Poisoned)?;
        if db.execute(
            "DELETE FROM tasks WHERE task=?1 AND status=?2",
            params![task_key(task), status as i64],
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
    fn journal_recovers_pending_and_ambiguity_without_raw_sources() {
        let root = tempfile::tempdir().unwrap();
        let a = TaskId::new(1).unwrap();
        let b = TaskId::new(2).unwrap();
        let journal = DynamicJournal::open(root.path(), 2).unwrap();
        journal.insert(a, [1; 32], Priority::Low).unwrap();
        journal.insert(b, [2; 32], Priority::Normal).unwrap();
        assert!(journal
            .insert(TaskId::new(3).unwrap(), [3; 32], Priority::Normal)
            .is_err());
        journal.reprioritize(a, Priority::High).unwrap();
        journal
            .transition(a, DynamicStatus::Pending, DynamicStatus::Running)
            .unwrap();
        journal
            .transition(b, DynamicStatus::Pending, DynamicStatus::Running)
            .unwrap();
        journal
            .transition(b, DynamicStatus::Running, DynamicStatus::Cancelling)
            .unwrap();
        assert!(DynamicJournal::open(root.path(), 2).is_err());
        drop(journal);
        let journal = DynamicJournal::open(root.path(), 2).unwrap();
        let records = journal.records().unwrap();
        assert_eq!(records[0].status, DynamicStatus::Pending);
        assert_eq!(records[0].priority, Priority::High);
        assert_eq!(records[0].fingerprint, [1; 32]);
        assert_eq!(records[1].status, DynamicStatus::NeedsReview);
        journal.forget(b, DynamicStatus::NeedsReview).unwrap();
        assert_eq!(journal.records().unwrap().len(), 1);
    }
    fn legacy(root: &Path, task: &str, version: i64) {
        let db = Connection::open(root.join("dynamic.sqlite3")).unwrap();
        db.execute_batch(
            "CREATE TABLE meta (id INTEGER PRIMARY KEY CHECK(id=1), version INTEGER NOT NULL);
             CREATE TABLE tasks (
                position INTEGER PRIMARY KEY AUTOINCREMENT,
                task TEXT UNIQUE NOT NULL, fingerprint BLOB NOT NULL CHECK(length(fingerprint)=32),
                priority INTEGER NOT NULL CHECK(priority BETWEEN 0 AND 2),
                status INTEGER NOT NULL CHECK(status BETWEEN 0 AND 6));",
        )
        .unwrap();
        db.execute("INSERT INTO meta VALUES (1,?1)", [version])
            .unwrap();
        db.execute(
            "INSERT INTO tasks(position,task,fingerprint,priority,status) VALUES (9,?1,?2,2,0)",
            params![task, &[7u8; 32][..]],
        )
        .unwrap();
    }

    #[test]
    fn migrates_v1_preserving_binding_and_position() {
        let root = tempfile::tempdir().unwrap();
        let task = TaskId::new(1).unwrap();
        legacy(root.path(), &task_key(task), 1);
        let journal = DynamicJournal::open(root.path(), 4).unwrap();
        let records = journal.records().unwrap();
        assert_eq!(records[0].fingerprint, [7; 32]);
        assert_eq!(records[0].priority, Priority::High);
        journal
            .transition(task, DynamicStatus::Pending, DynamicStatus::Paused)
            .unwrap();
        drop(journal);
        let db = Connection::open(root.path().join("dynamic.sqlite3")).unwrap();
        let version: i64 = db
            .query_row("SELECT version FROM meta", [], |r| r.get(0))
            .unwrap();
        let position: i64 = db
            .query_row("SELECT position FROM tasks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, 2);
        assert_eq!(position, 9);
        drop(db);
        let journal = DynamicJournal::open(root.path(), 4).unwrap();
        assert_eq!(journal.records().unwrap()[0].status, DynamicStatus::Paused);
    }

    #[test]
    fn invalid_legacy_migration_rolls_back() {
        let root = tempfile::tempdir().unwrap();
        legacy(root.path(), "wrong", 1);
        assert!(DynamicJournal::open(root.path(), 4).is_err());
        let db = Connection::open(root.path().join("dynamic.sqlite3")).unwrap();
        let version: i64 = db
            .query_row("SELECT version FROM meta", [], |r| r.get(0))
            .unwrap();
        let task: String = db
            .query_row("SELECT task FROM tasks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, 1);
        assert_eq!(task, "wrong");
    }

    #[test]
    fn refuses_future_schema_and_recovers_pause_intent_conservatively() {
        let root = tempfile::tempdir().unwrap();
        legacy(root.path(), &task_key(TaskId::new(1).unwrap()), 3);
        assert!(DynamicJournal::open(root.path(), 4).is_err());

        let root = tempfile::tempdir().unwrap();
        let a = TaskId::new(1).unwrap();
        let b = TaskId::new(2).unwrap();
        let journal = DynamicJournal::open(root.path(), 4).unwrap();
        journal.insert(a, [1; 32], Priority::Normal).unwrap();
        journal.insert(b, [2; 32], Priority::Normal).unwrap();
        journal
            .transition(a, DynamicStatus::Pending, DynamicStatus::Paused)
            .unwrap();
        journal.reprioritize(a, Priority::High).unwrap();
        journal
            .transition(b, DynamicStatus::Pending, DynamicStatus::Running)
            .unwrap();
        journal
            .transition(b, DynamicStatus::Running, DynamicStatus::Pausing)
            .unwrap();
        assert!(journal
            .transition(b, DynamicStatus::Pausing, DynamicStatus::Pending)
            .is_err());
        drop(journal);
        let journal = DynamicJournal::open(root.path(), 4).unwrap();
        let records = journal.records().unwrap();
        assert_eq!(records[0].status, DynamicStatus::Paused);
        assert_eq!(records[0].priority, Priority::High);
        assert_eq!(records[1].status, DynamicStatus::NeedsReview);
        journal
            .transition(a, DynamicStatus::Paused, DynamicStatus::Pending)
            .unwrap();
        assert_eq!(journal.records().unwrap()[0].status, DynamicStatus::Pending);
    }
}
