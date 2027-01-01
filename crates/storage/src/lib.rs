//! Per-task durable storage for trusted local workspaces. Blocking disk I/O.
//! Do not expose paths chosen by remote/untrusted clients without a separate
//! directory-capability and authorization layer.
pub mod dynamic_queue;
pub mod queue;
mod ranges;

use faylink_contracts::{
    Cancellation, CheckpointStore, DurableCheckpoint, PortFuture, StorageBackend,
};
use faylink_domain::{DownloadError, SegmentRange, TaskId, TaskState};
use ranges::{complete, contains, union, validate};
use rusqlite::{params, Connection, OpenFlags};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

const MAX_LEASES: usize = 256;
const MAX_VALIDATOR: usize = 4096;

type StoredMeta = (i64, String, i64, Vec<u8>, i64, i64, i64, i64);

#[derive(Debug)]
pub enum StorageError {
    Io(io::Error),
    Database(rusqlite::Error),
    Busy,
    InvalidRange,
    StaleLease,
    InvalidCheckpoint,
    SourceChanged,
    Integrity,
    InvalidPath,
    Exists,
    Cancelled,
    Poisoned,
}

impl From<io::Error> for StorageError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<rusqlite::Error> for StorageError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Database(e)
    }
}

impl From<StorageError> for DownloadError {
    fn from(e: StorageError) -> Self {
        match e {
            StorageError::Io(e) if e.kind() == io::ErrorKind::StorageFull => Self::DiskFull,
            StorageError::Database(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::DiskFull =>
            {
                Self::DiskFull
            }
            StorageError::InvalidRange => Self::InvalidRange,
            StorageError::StaleLease | StorageError::InvalidCheckpoint | StorageError::Busy => {
                Self::IllegalTransition
            }
            StorageError::SourceChanged => Self::SourceChanged,
            StorageError::Integrity => Self::Integrity,
            StorageError::Cancelled => Self::Cancelled,
            StorageError::InvalidPath | StorageError::Exists => Self::Permission,
            _ => Self::StorageFailure,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Lease {
    range: SegmentRange,
    written_end: u64,
}

struct State {
    data: File,
    db: Connection,
    epoch: u64,
    checkpoint_epoch: u64,
    revision: u64,
    state: TaskState,
    committed: Vec<SegmentRange>,
    leases: BTreeMap<u64, Lease>,
    last_generation: u64,
}

/// One exclusive session per task. The OS lock is held until this object is dropped.
/// Epoch is advanced before issuing any new leases on each reopen.
pub struct StorageSession {
    task: TaskId,
    total: u64,
    validator: String,
    directory: PathBuf,
    inner: Mutex<State>,
    _lock: File,
}

impl StorageSession {
    /// Root must be an existing, trusted, user-owned directory. The task ID
    /// selects the directory; URLs and suggested filenames never form paths.
    pub fn open(
        root: &Path,
        task: TaskId,
        total: u64,
        validator: &str,
    ) -> Result<Self, StorageError> {
        if total > i64::MAX as u64 || validator.is_empty() || validator.len() > MAX_VALIDATOR {
            return Err(StorageError::InvalidCheckpoint);
        }
        if !fs::symlink_metadata(root)?.file_type().is_dir() {
            return Err(StorageError::InvalidPath);
        }
        let directory = root.canonicalize()?.join(format!("{:032x}", task.get()));
        let new = match create_private_dir(&directory) {
            Ok(()) => true,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => false,
            Err(e) => return Err(e.into()),
        };
        if !fs::symlink_metadata(&directory)?.file_type().is_dir() {
            return Err(StorageError::InvalidPath);
        }
        let lock_path = directory.join("session.lock");
        check_regular_if_exists(&lock_path)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;
        lock.try_lock().map_err(|_| StorageError::Busy)?;
        let data_path = directory.join("payload.part");
        let db_path = directory.join("checkpoint.sqlite3");
        for name in [
            "payload.part",
            "checkpoint.sqlite3",
            "checkpoint.sqlite3-journal",
            "checkpoint.sqlite3-wal",
            "checkpoint.sqlite3-shm",
        ] {
            check_regular_if_exists(&directory.join(name))?;
        }
        let digest = Sha256::digest(validator.as_bytes()).to_vec();
        let mut data_opts = OpenOptions::new();
        data_opts.read(true).write(true);
        if new {
            data_opts.create_new(true);
        }
        let data = data_opts.open(&data_path)?;
        let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE;
        if new {
            flags |= OpenFlags::SQLITE_OPEN_CREATE;
        }
        let mut db = Connection::open_with_flags(db_path, flags)?;
        db.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL;")?;
        if new {
            data.set_len(total)?;
            data.sync_all()?;
            sync_directory(&directory)?;
            let tx = db.transaction()?;
            tx.execute_batch("CREATE TABLE meta (id INTEGER PRIMARY KEY CHECK(id=1), schema_version INTEGER NOT NULL, task TEXT NOT NULL, total INTEGER NOT NULL, source BLOB NOT NULL, epoch INTEGER NOT NULL, checkpoint_epoch INTEGER NOT NULL, revision INTEGER NOT NULL, state INTEGER NOT NULL);
                CREATE TABLE ranges (start INTEGER PRIMARY KEY, end INTEGER NOT NULL CHECK(end>start));")?;
            tx.execute(
                "INSERT INTO meta VALUES(1,1,?1,?2,?3,0,0,0,0)",
                params![format!("{:032x}", task.get()), total as i64, digest],
            )?;
            tx.commit()?;
            sync_directory(&directory)?;
            sync_directory(root)?;
        }
        if data.metadata()?.len() != total {
            return Err(StorageError::Integrity);
        }
        let (schema, stored_task, stored_total, stored_digest, epoch, checkpoint_epoch, revision, state): StoredMeta =
            db.query_row("SELECT schema_version,task,total,source,epoch,checkpoint_epoch,revision,state FROM meta WHERE id=1", [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?)))?;
        if schema != 1
            || stored_task != format!("{:032x}", task.get())
            || epoch < 0
            || checkpoint_epoch < 0
            || checkpoint_epoch > epoch
            || revision < 0
        {
            return Err(StorageError::InvalidCheckpoint);
        }
        if stored_total != total as i64 || stored_digest != digest {
            return Err(StorageError::SourceChanged);
        }
        let state = decode_state(state)?;
        let committed = {
            let mut stmt = db.prepare("SELECT start,end FROM ranges ORDER BY start LIMIT 1025")?;
            let mut rows = stmt.query([])?;
            let mut ranges = Vec::new();
            while let Some(row) = rows.next()? {
                let a: i64 = row.get(0)?;
                let b: i64 = row.get(1)?;
                if a < 0 || b < 0 {
                    return Err(StorageError::InvalidCheckpoint);
                }
                ranges.push(
                    SegmentRange::new(a as u64, b as u64)
                        .map_err(|_| StorageError::InvalidCheckpoint)?,
                );
            }
            validate(&ranges, total)?
        };
        let epoch = epoch
            .checked_add(1)
            .ok_or(StorageError::InvalidCheckpoint)?;
        let tx = db.transaction()?;
        tx.execute("UPDATE meta SET epoch=?1 WHERE id=1", [epoch])?;
        tx.commit()?;
        Ok(Self {
            task,
            total,
            validator: validator.to_owned(),
            directory,
            inner: Mutex::new(State {
                data,
                db,
                epoch: epoch as u64,
                checkpoint_epoch: checkpoint_epoch as u64,
                revision: revision as u64,
                state,
                committed,
                leases: BTreeMap::new(),
                last_generation: 0,
            }),
            _lock: lock,
        })
    }

    fn state(&self) -> Result<MutexGuard<'_, State>, StorageError> {
        self.inner.lock().map_err(|_| StorageError::Poisoned)
    }

    pub fn epoch(&self) -> Result<u64, StorageError> {
        Ok(self.state()?.epoch)
    }

    /// Claim a planner lease inside this specific session epoch. Reject overlap
    /// with both previously durable data and any active worker.
    pub fn claim(
        &self,
        epoch: u64,
        generation: u64,
        range: SegmentRange,
    ) -> Result<(), StorageError> {
        let mut s = self.state()?;
        if epoch != s.epoch || generation <= s.last_generation {
            return Err(StorageError::StaleLease);
        }
        if range.end() > self.total
            || s.leases.len() >= MAX_LEASES
            || s.committed.iter().any(|r| r.overlaps(range))
            || s.leases.values().any(|l| l.range.overlaps(range))
        {
            return Err(StorageError::InvalidRange);
        }
        s.last_generation = generation;
        s.leases.insert(
            generation,
            Lease {
                range,
                written_end: range.start(),
            },
        );
        Ok(())
    }

    /// Positional write with exact length and contiguous cursor progression.
    /// Serialized seek/write under the mutex avoids shared file-offset races.
    pub fn write_at(
        &self,
        epoch: u64,
        generation: u64,
        range: SegmentRange,
        bytes: &[u8],
    ) -> Result<(), StorageError> {
        let mut s = self.state()?;
        if epoch != s.epoch {
            return Err(StorageError::StaleLease);
        }
        let lease = *s.leases.get(&generation).ok_or(StorageError::StaleLease)?;
        if range.start() != lease.written_end
            || range.end() > lease.range.end()
            || range.byte_len() != bytes.len() as u64
        {
            return Err(StorageError::InvalidRange);
        }
        s.data.seek(SeekFrom::Start(range.start()))?;
        s.data.write_all(bytes)?;
        s.leases
            .get_mut(&generation)
            .expect("lease held under mutex")
            .written_end = range.end();
        Ok(())
    }

    /// Caller must stop worker first. Any uncheckpointed prefix becomes untrusted.
    pub fn release(&self, epoch: u64, generation: u64) -> Result<(), StorageError> {
        let mut s = self.state()?;
        if epoch != s.epoch || s.leases.remove(&generation).is_none() {
            return Err(StorageError::StaleLease);
        }
        Ok(())
    }

    /// Atomic logical checkpoint: validate coverage, sync payload, then commit SQLite.
    /// Prior committed ranges cannot disappear from a later checkpoint.
    pub fn commit_checkpoint(&self, cp: &DurableCheckpoint) -> Result<(), StorageError> {
        let mut s = self.state()?;
        if cp.task != self.task
            || cp.generation != s.epoch
            || cp.revision < s.revision
            || cp.revision > i64::MAX as u64
            || (s.checkpoint_epoch != 0 && cp.revision == s.revision && cp.state != s.state)
            || cp.strong_validator.as_deref() != Some(self.validator.as_str())
        {
            return Err(StorageError::InvalidCheckpoint);
        }
        let candidate = validate(&cp.durable_ranges, self.total)?;
        let mut available = s.committed.clone();
        available.extend(
            s.leases
                .values()
                .filter_map(|l| SegmentRange::new(l.range.start(), l.written_end).ok()),
        );
        let available = union(available);
        if !contains(&available, &candidate) || !contains(&candidate, &s.committed) {
            return Err(StorageError::InvalidCheckpoint);
        }
        if matches!(
            cp.state,
            TaskState::Paused | TaskState::Verifying | TaskState::Finalizing | TaskState::Completed
        ) && !s.leases.is_empty()
        {
            return Err(StorageError::InvalidCheckpoint);
        }
        if matches!(
            cp.state,
            TaskState::Verifying | TaskState::Finalizing | TaskState::Completed
        ) && !complete(&candidate, self.total)
        {
            return Err(StorageError::InvalidCheckpoint);
        }
        // Completed requires future finalization/DB protocol; do not claim it here.
        if matches!(cp.state, TaskState::Finalizing | TaskState::Completed) {
            return Err(StorageError::InvalidCheckpoint);
        }
        s.data.sync_all()?;
        let tx = s.db.transaction()?;
        tx.execute("DELETE FROM ranges", [])?;
        for r in &candidate {
            tx.execute(
                "INSERT INTO ranges(start,end) VALUES(?1,?2)",
                params![r.start() as i64, r.end() as i64],
            )?;
        }
        tx.execute(
            "UPDATE meta SET checkpoint_epoch=?1,revision=?2,state=?3 WHERE id=1",
            params![
                cp.generation as i64,
                cp.revision as i64,
                encode_state(cp.state)
            ],
        )?;
        tx.commit()?;
        s.committed = candidate;
        s.revision = cp.revision;
        s.state = cp.state;
        s.checkpoint_epoch = cp.generation;
        Ok(())
    }

    pub fn checkpoint(&self) -> Result<DurableCheckpoint, StorageError> {
        let s = self.state()?;
        Ok(DurableCheckpoint {
            task: self.task,
            revision: s.revision,
            state: s.state,
            generation: s.checkpoint_epoch,
            durable_ranges: s.committed.clone(),
            strong_validator: Some(self.validator.clone()),
        })
    }

    /// Verify and publish a separate file without overwriting an existing destination.
    /// The application must supply an authorized destination in a trusted directory.
    /// Keep partial data for recovery; the independent copy avoids aliases to live data.
    pub fn publish(
        &self,
        destination: &Path,
        expected: Option<[u8; 32]>,
    ) -> Result<[u8; 32], StorageError> {
        self.publish_cancelable(destination, expected, &Cancellation::default())
    }

    /// Cancellation is honored through the copy and before atomic publication.
    /// Once the no-clobber rename succeeds, publication cannot be undone.
    pub fn publish_cancelable(
        &self,
        destination: &Path,
        expected: Option<[u8; 32]>,
        cancel: &Cancellation,
    ) -> Result<[u8; 32], StorageError> {
        check_cancel(cancel)?;
        let mut s = self.state()?;
        if !complete(&s.committed, self.total) || !s.leases.is_empty() {
            return Err(StorageError::InvalidCheckpoint);
        }
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or(StorageError::InvalidPath)?;
        if !fs::symlink_metadata(parent)?.file_type().is_dir() || destination.file_name().is_none()
        {
            return Err(StorageError::InvalidPath);
        }
        if destination.exists() || fs::symlink_metadata(destination).is_ok() {
            return Err(StorageError::Exists);
        }
        // Never publish into the task's private state directory.
        if parent.canonicalize()?.starts_with(&self.directory) {
            return Err(StorageError::InvalidPath);
        }
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        s.data.seek(SeekFrom::Start(0))?;
        let actual = copy_verified(&mut s.data, &mut temp, self.total, expected, cancel)?;
        temp.as_file().sync_all()?;
        check_cancel(cancel)?;
        temp.persist_noclobber(destination).map_err(|e| {
            if e.error.kind() == io::ErrorKind::AlreadyExists {
                StorageError::Exists
            } else {
                StorageError::Io(e.error)
            }
        })?;
        sync_directory(parent)?;
        Ok(actual)
    }
}

fn check_cancel(cancel: &Cancellation) -> Result<(), StorageError> {
    cancel.check().map_err(|_| StorageError::Cancelled)
}

fn copy_verified(
    source: &mut impl Read,
    destination: &mut impl Write,
    total: u64,
    expected: Option<[u8; 32]>,
    cancel: &Cancellation,
) -> Result<[u8; 32], StorageError> {
    let mut hash = Sha256::new();
    let mut remaining = total;
    let mut buf = [0u8; 64 * 1024];
    while remaining > 0 {
        check_cancel(cancel)?;
        let count = remaining.min(buf.len() as u64) as usize;
        source.read_exact(&mut buf[..count])?;
        hash.update(&buf[..count]);
        destination.write_all(&buf[..count])?;
        remaining -= count as u64;
    }
    check_cancel(cancel)?;
    let actual: [u8; 32] = hash.finalize().into();
    if expected.is_some_and(|e| e != actual) {
        return Err(StorageError::Integrity);
    }
    Ok(actual)
}

impl StorageBackend for StorageSession {
    fn write<'a>(
        &'a self,
        task: TaskId,
        epoch: u64,
        generation: u64,
        range: SegmentRange,
        bytes: &'a [u8],
        cancel: &'a Cancellation,
    ) -> PortFuture<'a, ()> {
        Box::pin(async move {
            cancel.check()?;
            if task != self.task {
                return Err(DownloadError::Permission);
            }
            self.write_at(epoch, generation, range, bytes)?;
            Ok(())
        })
    }
    fn sync<'a>(&'a self, task: TaskId, cancel: &'a Cancellation) -> PortFuture<'a, ()> {
        Box::pin(async move {
            cancel.check()?;
            if task != self.task {
                return Err(DownloadError::Permission);
            }
            self.state()?.data.sync_all().map_err(StorageError::from)?;
            Ok(())
        })
    }
}

impl CheckpointStore for StorageSession {
    fn commit<'a>(
        &'a self,
        cp: &'a DurableCheckpoint,
        cancel: &'a Cancellation,
    ) -> PortFuture<'a, ()> {
        Box::pin(async move {
            cancel.check()?;
            self.commit_checkpoint(cp)?;
            Ok(())
        })
    }
    fn recover<'a>(
        &'a self,
        task: TaskId,
        cancel: &'a Cancellation,
    ) -> PortFuture<'a, Option<DurableCheckpoint>> {
        Box::pin(async move {
            cancel.check()?;
            if task != self.task {
                return Err(DownloadError::Permission);
            }
            let cp = self.checkpoint()?;
            Ok((cp.generation != 0).then_some(cp))
        })
    }
}

fn check_regular_if_exists(path: &Path) -> Result<(), StorageError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() => Ok(()),
        Ok(_) => Err(StorageError::InvalidPath),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn create_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir(path)
    }
}

fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        File::open(path)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

fn encode_state(state: TaskState) -> i64 {
    match state {
        TaskState::Queued => 0,
        TaskState::Probing => 1,
        TaskState::Downloading => 2,
        TaskState::Verifying => 3,
        TaskState::Finalizing => 4,
        TaskState::Completed => 5,
        TaskState::Pausing => 6,
        TaskState::Paused => 7,
        TaskState::RetryWait => 8,
        TaskState::NeedsAuth => 9,
        TaskState::NeedsSource => 10,
        TaskState::Failed => 11,
        TaskState::Canceled => 12,
        TaskState::Recovering => 13,
    }
}

fn decode_state(value: i64) -> Result<TaskState, StorageError> {
    Ok(match value {
        0 => TaskState::Queued,
        1 => TaskState::Probing,
        2 => TaskState::Downloading,
        3 => TaskState::Verifying,
        4 => TaskState::Finalizing,
        5 => TaskState::Completed,
        6 => TaskState::Pausing,
        7 => TaskState::Paused,
        8 => TaskState::RetryWait,
        9 => TaskState::NeedsAuth,
        10 => TaskState::NeedsSource,
        11 => TaskState::Failed,
        12 => TaskState::Canceled,
        13 => TaskState::Recovering,
        _ => return Err(StorageError::InvalidCheckpoint),
    })
}

#[cfg(test)]
mod publication_fault_tests {
    use super::*;

    struct FullDisk;

    impl Write for FullDisk {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(io::ErrorKind::StorageFull))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn simulated_disk_full_maps_to_recoverable_storage_error() {
        let error = copy_verified(
            &mut &b"data"[..],
            &mut FullDisk,
            4,
            None,
            &Cancellation::default(),
        )
        .unwrap_err();
        assert_eq!(DownloadError::from(error), DownloadError::DiskFull);
    }
}
