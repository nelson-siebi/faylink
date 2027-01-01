use faylink_contracts::{Cancellation, CheckpointStore, DurableCheckpoint, StorageBackend};
use faylink_domain::{DownloadError, SegmentRange, TaskId, TaskState};
use faylink_storage::{StorageError, StorageSession};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command, sync::Arc};
use tempfile::tempdir;

const VALIDATOR: &str = "scoped-strong-source-token";
fn task() -> TaskId {
    TaskId::new(1).unwrap()
}
fn range(a: u64, b: u64) -> SegmentRange {
    SegmentRange::new(a, b).unwrap()
}
fn session(root: &Path, total: u64) -> StorageSession {
    StorageSession::open(root, task(), total, VALIDATOR).unwrap()
}
fn cp(epoch: u64, revision: u64, state: TaskState, ranges: Vec<SegmentRange>) -> DurableCheckpoint {
    DurableCheckpoint {
        task: task(),
        generation: epoch,
        revision,
        state,
        durable_ranges: ranges,
        strong_validator: Some(VALIDATOR.into()),
    }
}

#[test]
fn concurrent_positional_writes_and_publish_exact_bytes() {
    let root = tempdir().unwrap();
    let s = Arc::new(session(root.path(), 8));
    let e = s.epoch().unwrap();
    s.claim(e, 1, range(0, 4)).unwrap();
    s.claim(e, 2, range(4, 8)).unwrap();
    std::thread::scope(|scope| {
        let a = s.clone();
        scope.spawn(move || a.write_at(e, 1, range(0, 4), b"abcd").unwrap());
        let b = s.clone();
        scope.spawn(move || b.write_at(e, 2, range(4, 8), b"efgh").unwrap());
    });
    s.commit_checkpoint(&cp(
        e,
        2,
        TaskState::Downloading,
        vec![range(4, 8), range(0, 4)],
    ))
    .unwrap();
    s.release(e, 1).unwrap();
    s.release(e, 2).unwrap();
    s.commit_checkpoint(&cp(e, 3, TaskState::Verifying, vec![range(0, 8)]))
        .unwrap();
    let dest = root.path().join("result.bin");
    let hash: [u8; 32] = Sha256::digest(b"abcdefgh").into();
    assert_eq!(s.publish(&dest, Some(hash)).unwrap(), hash);
    assert_eq!(fs::read(&dest).unwrap(), b"abcdefgh");
    assert!(matches!(s.publish(&dest, None), Err(StorageError::Exists)));
    assert_eq!(fs::read(&dest).unwrap(), b"abcdefgh");
}

#[test]
fn rejects_overlapping_stale_and_outside_lease_writes() {
    let root = tempdir().unwrap();
    let s = session(root.path(), 10);
    let e = s.epoch().unwrap();
    s.claim(e, 1, range(0, 5)).unwrap();
    assert!(matches!(
        s.claim(e, 2, range(4, 8)),
        Err(StorageError::InvalidRange)
    ));
    assert!(matches!(
        s.claim(e, 2, range(9, 11)),
        Err(StorageError::InvalidRange)
    ));
    assert!(matches!(
        s.write_at(e, 1, range(1, 3), b"xx"),
        Err(StorageError::InvalidRange)
    ));
    assert!(matches!(
        s.write_at(e, 1, range(0, 6), b"xxxxxx"),
        Err(StorageError::InvalidRange)
    ));
    assert!(matches!(
        s.write_at(e, 1, range(0, 2), b"x"),
        Err(StorageError::InvalidRange)
    ));
    s.write_at(e, 1, range(0, 2), b"ab").unwrap();
    s.release(e, 1).unwrap();
    assert!(matches!(
        s.write_at(e, 1, range(2, 4), b"cd"),
        Err(StorageError::StaleLease)
    ));
    assert!(matches!(
        s.claim(e, 1, range(0, 5)),
        Err(StorageError::StaleLease)
    ));
}

#[test]
fn checkpoint_cannot_invent_or_lose_durable_ranges() {
    let root = tempdir().unwrap();
    let s = session(root.path(), 10);
    let e = s.epoch().unwrap();
    s.claim(e, 1, range(0, 10)).unwrap();
    s.write_at(e, 1, range(0, 4), b"abcd").unwrap();
    assert!(matches!(
        s.commit_checkpoint(&cp(e, 1, TaskState::Downloading, vec![range(0, 5)])),
        Err(StorageError::InvalidCheckpoint)
    ));
    assert!(matches!(
        s.commit_checkpoint(&cp(
            e,
            1,
            TaskState::Downloading,
            vec![range(0, 3), range(2, 4)]
        )),
        Err(StorageError::InvalidRange)
    ));
    s.commit_checkpoint(&cp(e, 1, TaskState::Downloading, vec![range(0, 4)]))
        .unwrap();
    assert!(matches!(
        s.commit_checkpoint(&cp(e, 2, TaskState::Downloading, vec![])),
        Err(StorageError::InvalidCheckpoint)
    ));
    assert!(matches!(
        s.commit_checkpoint(&cp(e, 2, TaskState::Paused, vec![range(0, 4)])),
        Err(StorageError::InvalidCheckpoint)
    ));
    s.release(e, 1).unwrap();
    assert!(matches!(
        s.commit_checkpoint(&cp(e, 2, TaskState::Verifying, vec![range(0, 4)])),
        Err(StorageError::InvalidCheckpoint)
    ));
    assert!(matches!(
        s.publish(&root.path().join("incomplete.bin"), None),
        Err(StorageError::InvalidCheckpoint)
    ));
}

#[test]
fn reopen_preserves_only_committed_ranges_and_advances_epoch() {
    let root = tempdir().unwrap();
    let old;
    {
        let s = session(root.path(), 10);
        old = s.epoch().unwrap();
        s.claim(old, 1, range(0, 10)).unwrap();
        s.write_at(old, 1, range(0, 4), b"abcd").unwrap();
        s.commit_checkpoint(&cp(old, 2, TaskState::Downloading, vec![range(0, 4)]))
            .unwrap();
        s.write_at(old, 1, range(4, 6), b"XX").unwrap();
    }
    let s = session(root.path(), 10);
    let e = s.epoch().unwrap();
    assert!(e > old);
    assert_eq!(s.checkpoint().unwrap().durable_ranges, vec![range(0, 4)]);
    assert!(matches!(
        s.claim(old, 2, range(4, 10)),
        Err(StorageError::StaleLease)
    ));
    assert!(matches!(
        s.claim(e, 1, range(0, 6)),
        Err(StorageError::InvalidRange)
    ));
    s.claim(e, 1, range(4, 10)).unwrap();
    assert!(matches!(
        s.write_at(old, 1, range(4, 10), b"efghij"),
        Err(StorageError::StaleLease)
    ));
    s.write_at(e, 1, range(4, 10), b"efghij").unwrap();
    s.commit_checkpoint(&cp(e, 3, TaskState::Downloading, vec![range(0, 10)]))
        .unwrap();
    s.release(e, 1).unwrap();
    let dest = root.path().join("restored.bin");
    s.publish(&dest, None).unwrap();
    assert_eq!(fs::read(dest).unwrap(), b"abcdefghij");
}

#[test]
fn exclusive_lock_and_source_identity() {
    let root = tempdir().unwrap();
    let s = session(root.path(), 5);
    assert!(matches!(
        StorageSession::open(root.path(), task(), 5, VALIDATOR),
        Err(StorageError::Busy)
    ));
    drop(s);
    assert!(matches!(
        StorageSession::open(root.path(), task(), 5, "other"),
        Err(StorageError::SourceChanged)
    ));
    // Length mismatch must not truncate or reopen the partial file.
    assert!(StorageSession::open(root.path(), task(), 6, VALIDATOR).is_err());
    assert!(StorageSession::open(root.path(), task(), 5, VALIDATOR).is_ok());
}

#[test]
fn hash_mismatch_never_publishes_destination() {
    let root = tempdir().unwrap();
    let s = session(root.path(), 3);
    let e = s.epoch().unwrap();
    s.claim(e, 1, range(0, 3)).unwrap();
    s.write_at(e, 1, range(0, 3), b"abc").unwrap();
    s.commit_checkpoint(&cp(e, 1, TaskState::Downloading, vec![range(0, 3)]))
        .unwrap();
    s.release(e, 1).unwrap();
    let dest = root.path().join("wrong.bin");
    assert!(matches!(
        s.publish(&dest, Some([0; 32])),
        Err(StorageError::Integrity)
    ));
    assert!(!dest.exists());
}

#[test]
fn empty_file_can_publish() {
    let root = tempdir().unwrap();
    let s = session(root.path(), 0);
    let dest = root.path().join("empty.bin");
    s.publish(&dest, Some(Sha256::digest(b"").into())).unwrap();
    assert_eq!(fs::metadata(dest).unwrap().len(), 0);
}

#[test]
fn crash_child() {
    let Ok(root) = std::env::var("FAYLINK_STORAGE_CRASH_ROOT") else {
        return;
    };
    let s = session(Path::new(&root), 8);
    let e = s.epoch().unwrap();
    s.claim(e, 1, range(0, 8)).unwrap();
    s.write_at(e, 1, range(0, 4), b"abcd").unwrap();
    s.commit_checkpoint(&cp(e, 1, TaskState::Downloading, vec![range(0, 4)]))
        .unwrap();
    s.write_at(e, 1, range(4, 8), b"XXXX").unwrap();
    // Exit the process without running destructors or committing the last write.
    std::process::exit(73);
}

#[test]
fn abrupt_process_exit_releases_lock_and_recovers_checkpoint() {
    let root = tempdir().unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash_child", "--nocapture"])
        .env("FAYLINK_STORAGE_CRASH_ROOT", root.path())
        .status()
        .unwrap();
    assert_eq!(child.code(), Some(73));
    let s = session(root.path(), 8);
    assert_eq!(s.checkpoint().unwrap().durable_ranges, vec![range(0, 4)]);
    assert_eq!(s.epoch().unwrap(), 2);
    let e = s.epoch().unwrap();
    s.claim(e, 1, range(4, 8)).unwrap();
    s.write_at(e, 1, range(4, 8), b"efgh").unwrap();
    s.commit_checkpoint(&cp(e, 2, TaskState::Downloading, vec![range(0, 8)]))
        .unwrap();
    s.release(e, 1).unwrap();
    let dest = root.path().join("recovered.bin");
    s.publish(&dest, Some(Sha256::digest(b"abcdefgh").into()))
        .unwrap();
    assert_eq!(fs::read(dest).unwrap(), b"abcdefgh");
}

#[tokio::test]
async fn port_requires_correct_epoch_and_task() {
    let root = tempdir().unwrap();
    let s = session(root.path(), 2);
    let e = s.epoch().unwrap();
    let c = Cancellation::default();
    s.claim(e, 1, range(0, 2)).unwrap();
    assert_eq!(
        s.write(task(), e - 1, 1, range(0, 2), b"ab", &c).await,
        Err(DownloadError::IllegalTransition)
    );
    s.write(task(), e, 1, range(0, 2), b"ab", &c).await.unwrap();
    s.commit(&cp(e, 1, TaskState::Downloading, vec![range(0, 2)]), &c)
        .await
        .unwrap();
    assert_eq!(
        s.recover(task(), &c).await.unwrap().unwrap().durable_ranges,
        vec![range(0, 2)]
    );
    c.cancel();
    assert_eq!(s.sync(task(), &c).await, Err(DownloadError::Cancelled));
}

#[cfg(unix)]
#[test]
fn rejects_symlink_task_directory() {
    let root = tempdir().unwrap();
    let outside = tempdir().unwrap();
    std::os::unix::fs::symlink(
        outside.path(),
        root.path().join(format!("{:032x}", task().get())),
    )
    .unwrap();
    assert!(matches!(
        StorageSession::open(root.path(), task(), 1, VALIDATOR),
        Err(StorageError::InvalidPath)
    ));
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn cancelled_finalization_keeps_checkpoint_available_for_republication() {
    let root = tempdir().unwrap();
    let s = session(root.path(), 8);
    let e = s.epoch().unwrap();
    s.claim(e, 1, range(0, 8)).unwrap();
    s.write_at(e, 1, range(0, 8), b"abcdefgh").unwrap();
    s.commit_checkpoint(&cp(e, 2, TaskState::Downloading, vec![range(0, 8)]))
        .unwrap();
    s.release(e, 1).unwrap();
    s.commit_checkpoint(&cp(e, 3, TaskState::Verifying, vec![range(0, 8)]))
        .unwrap();
    let dest = root.path().join("recover.bin");
    let cancel = Cancellation::default();
    cancel.cancel();
    assert!(matches!(
        s.publish_cancelable(&dest, None, &cancel),
        Err(StorageError::Cancelled)
    ));
    assert!(!dest.exists());
    drop(s);
    let s = session(root.path(), 8);
    assert_eq!(s.checkpoint().unwrap().durable_ranges, vec![range(0, 8)]);
    s.publish(&dest, Some(Sha256::digest(b"abcdefgh").into()))
        .unwrap();
    assert_eq!(fs::read(dest).unwrap(), b"abcdefgh");
}
