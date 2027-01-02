use faylink_config::NetworkConfig;
use faylink_contracts::{Cancellation, ProtocolAdapter, SourceRef};
use faylink_domain::{Priority, ResourceId, TaskId, TaskSpec};
use faylink_protocol_http::{HttpAdapter, HttpPolicy};
use faylink_runtime::{BatchScheduler, DownloadJob, RetryPolicy, Runtime, TransferMode};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::Arc,
    time::Duration,
};
use tempfile::tempdir;

struct Fixture {
    child: Child,
    base: String,
}

impl Fixture {
    fn start() -> Self {
        let script =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/http_server.py");
        let child = Command::new("python")
            .arg(script)
            .args(["--port", "0"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("Python 3 is required");
        let mut fixture = Self {
            child,
            base: String::new(),
        };
        let mut reader = BufReader::new(fixture.child.stdout.take().unwrap());
        reader.read_line(&mut fixture.base).unwrap();
        fixture.base = fixture.base.trim().to_owned();
        assert!(fixture.base.starts_with("http://127.0.0.1:"));
        fixture
    }

    fn job(&self, root: &Path, path: &str, id: u128) -> DownloadJob {
        let workspace = root.join("state");
        fs::create_dir_all(&workspace).unwrap();
        DownloadJob {
            spec: TaskSpec {
                id: TaskId::new(id).unwrap(),
                source: ResourceId::new(id).unwrap(),
                destination: ResourceId::new(id).unwrap(),
                priority: Priority::Normal,
                expected_sha256: None,
            },
            source: Arc::new(SourceRef::new(format!("{}{path}", self.base)).unwrap()),
            workspace,
            destination: root.join(format!("{id}.bin")),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn runtime(workers: u32) -> Runtime {
    Runtime::new(
        Arc::new(
            HttpAdapter::new(HttpPolicy {
                connect_timeout: Duration::from_secs(3),
                idle_timeout: Duration::from_secs(3),
            })
            .unwrap(),
        ),
        NetworkConfig::new(workers, workers, 1024, Duration::from_secs(1), 1024).unwrap(),
    )
    .with_retry_policy(RetryPolicy::disabled())
    .with_adaptive(false)
    .with_checkpoint_bytes(1024)
    .unwrap()
}

fn expected() -> Vec<u8> {
    (0..=255).cycle().take(8192).collect()
}

#[tokio::test]
async fn parallel_ranges_publish_exact_bytes_and_digest() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let mut job = f.job(root.path(), "/file", 1);
    let digest: [u8; 32] = Sha256::digest(expected()).into();
    job.spec.expected_sha256 = Some(digest);
    let report = runtime(4)
        .download(&job, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.mode, TransferMode::Ranged);
    assert_eq!(report.bytes, 8192);
    assert_eq!(report.resumed_bytes, 0);
    assert_eq!(report.sha256, digest);
    assert_eq!(fs::read(&job.destination).unwrap(), expected());
}

#[tokio::test]
async fn disconnected_http_transfer_recovers_committed_prefix() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let job = f.job(root.path(), "/interrupt-once", 1);
    assert!(runtime(1)
        .download(&job, &Cancellation::default())
        .await
        .is_err());
    assert!(!job.destination.exists());
    // A different URL with the same ETag is not the same scoped source.
    let other = f.job(root.path(), "/file", 1);
    assert!(runtime(1)
        .download(&other, &Cancellation::default())
        .await
        .is_err());
    // New runtime and new OS file session; only persisted ranges survive.
    let report = runtime(4)
        .download(&job, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.mode, TransferMode::Ranged);
    assert!(report.resumed_bytes >= 1024 && report.resumed_bytes < 8192);
    assert_eq!(fs::read(&job.destination).unwrap(), expected());
}

#[tokio::test]
async fn safe_fallback_handles_no_range_unknown_weak_and_ignored_range() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let mut runtime = runtime(4);
    for (i, path) in [
        "/no-range",
        "/unknown",
        "/weak",
        "/ignore-after-probe",
        "/empty",
    ]
    .iter()
    .enumerate()
    {
        let job = f.job(root.path(), path, i as u128 + 1);
        let report = runtime
            .download(&job, &Cancellation::default())
            .await
            .unwrap();
        let bytes = if *path == "/empty" {
            Vec::new()
        } else {
            expected()
        };
        assert_eq!(report.mode, TransferMode::Sequential);
        assert_eq!(report.resumed_bytes, 0);
        assert_eq!(report.bytes, bytes.len() as u64);
        assert_eq!(fs::read(&job.destination).unwrap(), bytes);
    }
}

#[tokio::test]
async fn rejects_representation_change_and_bad_range() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let mut runtime = runtime(4);
    for (i, path) in ["/change-after-probe", "/bad-after-probe"]
        .iter()
        .enumerate()
    {
        let job = f.job(root.path(), path, i as u128 + 1);
        assert!(runtime
            .download(&job, &Cancellation::default())
            .await
            .is_err());
        assert!(!job.destination.exists());
    }
}

#[tokio::test]
async fn wrong_digest_cancel_and_existing_destination_never_publish() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let mut runtime = runtime(4);
    for (i, path) in ["/file", "/no-range"].iter().enumerate() {
        let mut job = f.job(root.path(), path, i as u128 + 1);
        job.spec.expected_sha256 = Some([0; 32]);
        assert!(runtime
            .download(&job, &Cancellation::default())
            .await
            .is_err());
        assert!(!job.destination.exists());
        fs::write(&job.destination, b"existing").unwrap();
        job.spec.expected_sha256 = None;
        assert!(runtime
            .download(&job, &Cancellation::default())
            .await
            .is_err());
        assert_eq!(fs::read(&job.destination).unwrap(), b"existing");
    }
    let job = f.job(root.path(), "/file", 3);
    let cancel = Cancellation::default();
    cancel.cancel();
    assert!(runtime.download(&job, &cancel).await.is_err());
    assert!(!job.destination.exists());
}

#[test]
fn cli_runs_real_download() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let output = root.path().join("cli.bin");
    let status = Command::new(env!("CARGO_BIN_EXE_faylink"))
        .arg("1")
        .arg(format!("{}/file", f.base))
        .arg(&output)
        .arg(root.path().join("state"))
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(fs::read(output).unwrap(), expected());
}

#[test]
fn cli_resumes_across_processes_after_disconnect() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let output = root.path().join("cli.bin");
    let state = root.path().join("state");
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_faylink"))
            .arg("--no-retry")
            .arg("1")
            .arg(format!("{}/interrupt-large", f.base))
            .arg(&output)
            .arg(&state)
            .output()
            .unwrap()
    };
    let first = run();
    assert!(!first.status.success());
    assert!(!output.exists());
    let second = run();
    assert!(second.status.success());
    let stdout = String::from_utf8(second.stdout).unwrap();
    let resumed: u64 = stdout
        .split(", ")
        .nth(2)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(resumed > 0 && resumed < 2_097_152);
    assert_eq!(fs::read(output).unwrap(), expected().repeat(256));
}

#[tokio::test]
async fn retries_interruption_and_respects_server_backoff() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let mut runtime = runtime(1).with_retry_policy(
        RetryPolicy::new(3, Duration::from_millis(10), Duration::from_secs(2)).unwrap(),
    );
    let job = f.job(root.path(), "/interrupt-once", 1);
    let report = runtime
        .download(&job, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.attempts, 2);
    assert!(report.resumed_bytes > 0);
    assert_eq!(fs::read(&job.destination).unwrap(), expected());
    let changed = f.job(root.path(), "/interrupt-change", 5);
    assert!(matches!(
        runtime.download(&changed, &Cancellation::default()).await,
        Err(faylink_runtime::RuntimeError::Transfer(
            faylink_domain::DownloadError::SourceChanged
        ))
    ));
    assert!(!changed.destination.exists());
    let job = f.job(root.path(), "/retry-after", 2);
    let start = std::time::Instant::now();
    let report = runtime
        .download(&job, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.attempts, 2);
    assert!(start.elapsed() >= Duration::from_secs(1));
    let job = f.job(root.path(), "/retry-deferred", 3);
    assert!(runtime
        .download(&job, &Cancellation::default())
        .await
        .is_err());
    assert!(!job.destination.exists());
    let other = Fixture::start();
    let job = other.job(root.path(), "/unavailable", 4);
    assert!(runtime
        .download(&job, &Cancellation::default())
        .await
        .is_err());
    assert!(!job.destination.exists());
}

#[tokio::test]
async fn cancel_during_backoff_does_not_publish() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let job = f.job(root.path(), "/unavailable", 1);
    let mut runtime = runtime(1).with_retry_policy(
        RetryPolicy::new(4, Duration::from_secs(2), Duration::from_secs(4)).unwrap(),
    );
    let cancel = Cancellation::default();
    let token = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        token.cancel();
    });
    let started = std::time::Instant::now();
    assert!(matches!(
        runtime.download(&job, &cancel).await,
        Err(faylink_runtime::RuntimeError::Transfer(
            faylink_domain::DownloadError::Cancelled
        ))
    ));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(!job.destination.exists());
}

#[tokio::test]
async fn adaptive_waves_finish_exact_bytes_within_worker_budget() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let job = f.job(root.path(), "/paced", 1);
    let mut runtime = Runtime::new(
        Arc::new(HttpAdapter::new(HttpPolicy::default()).unwrap()),
        NetworkConfig::new(4, 4, 1024, Duration::from_millis(1), 1024).unwrap(),
    )
    .with_checkpoint_bytes(4096)
    .unwrap();
    let report = runtime
        .download(&job, &Cancellation::default())
        .await
        .unwrap();
    assert!((2..=4).contains(&report.peak_workers));
    assert_eq!(fs::read(&job.destination).unwrap(), expected().repeat(16));
}

#[tokio::test]
async fn batch_preserves_order_and_isolates_failed_tasks() {
    let first = Fixture::start();
    let second = Fixture::start();
    let root = tempdir().unwrap();
    let runtime = Runtime::new(
        Arc::new(HttpAdapter::new(HttpPolicy::default()).unwrap()),
        NetworkConfig::new(4, 2, 1024, Duration::from_millis(20), 1024).unwrap(),
    )
    .with_retry_policy(RetryPolicy::disabled());
    let mut scheduler = BatchScheduler::new(runtime, 4).unwrap();
    let jobs = vec![
        first.job(root.path(), "/paced", 1),
        first.job(root.path(), "/bad-after-probe", 2),
        second.job(root.path(), "/file", 3),
        first.job(root.path(), "/file", 4),
    ];
    let paths: Vec<_> = jobs.iter().map(|job| job.destination.clone()).collect();
    let results = scheduler.download_all(jobs, &Cancellation::default()).await;
    assert_eq!(results.len(), 4);
    assert_eq!(results[0].as_ref().unwrap().bytes, 131_072);
    assert!(results[1].is_err());
    assert!(!paths[1].exists());
    for i in [2, 3] {
        assert_eq!(results[i].as_ref().unwrap().bytes, 8192);
        assert!(results[i].as_ref().unwrap().peak_workers <= 1);
        assert_eq!(fs::read(&paths[i]).unwrap(), expected());
    }
}

#[test]
fn cli_batch_runs_two_downloads() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let manifest = root.path().join("batch.tsv");
    let state = root.path().join("state");
    let first = root.path().join("first.bin");
    let second = root.path().join("second.bin");
    fs::write(
        &manifest,
        format!(
            "1\t{}/file\t{}\t{}\n2\t{}/no-range\t{}\t{}\n",
            f.base,
            first.display(),
            state.display(),
            f.base,
            second.display(),
            state.display()
        ),
    )
    .unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_faylink"))
        .args(["--max-tasks", "2", "--batch"])
        .arg(manifest)
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(fs::read(first).unwrap(), expected());
    assert_eq!(fs::read(second).unwrap(), expected());
}

#[derive(Default)]
struct ConnectionCount {
    active: std::sync::atomic::AtomicUsize,
    peak: std::sync::atomic::AtomicUsize,
}

struct CountGuard {
    global: Arc<ConnectionCount>,
    origin: Arc<ConnectionCount>,
}

impl CountGuard {
    fn new(global: Arc<ConnectionCount>, origin: Arc<ConnectionCount>) -> Self {
        use std::sync::atomic::Ordering::SeqCst;
        for count in [&global, &origin] {
            let value = count.active.fetch_add(1, SeqCst) + 1;
            count.peak.fetch_max(value, SeqCst);
        }
        Self { global, origin }
    }
}

impl Drop for CountGuard {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering::SeqCst;
        self.global.active.fetch_sub(1, SeqCst);
        self.origin.active.fetch_sub(1, SeqCst);
    }
}

struct TrackedAdapter {
    inner: HttpAdapter,
    global: Arc<ConnectionCount>,
    origins: std::collections::HashMap<String, Arc<ConnectionCount>>,
    probes: Arc<std::sync::Mutex<Vec<String>>>,
}

impl TrackedAdapter {
    fn guard(&self, source: &SourceRef) -> Result<CountGuard, faylink_domain::DownloadError> {
        let key = self.inner.origin_key(source)?;
        Ok(CountGuard::new(
            Arc::clone(&self.global),
            Arc::clone(self.origins.get(&key).unwrap()),
        ))
    }
}

struct TrackedStream {
    stream: Box<dyn faylink_contracts::ByteStream>,
    _guard: CountGuard,
}

impl faylink_contracts::ByteStream for TrackedStream {
    fn read<'a>(
        &'a mut self,
        buffer: &'a mut [u8],
        cancel: &'a Cancellation,
    ) -> faylink_contracts::PortFuture<'a, usize> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            self.stream.read(buffer, cancel).await
        })
    }
}

impl faylink_contracts::ProtocolAdapter for TrackedAdapter {
    fn origin_key(&self, source: &SourceRef) -> Result<String, faylink_domain::DownloadError> {
        self.inner.origin_key(source)
    }

    fn probe<'a>(
        &'a self,
        source: &'a SourceRef,
        cancel: &'a Cancellation,
    ) -> faylink_contracts::PortFuture<'a, faylink_contracts::SourceMetadata> {
        Box::pin(async move {
            let _guard = self.guard(source)?;
            self.probes
                .lock()
                .unwrap()
                .push(source.expose_to_adapter().to_owned());
            self.inner.probe(source, cancel).await
        })
    }

    fn open<'a>(
        &'a self,
        request: faylink_contracts::TransferRequest<'a>,
        cancel: &'a Cancellation,
    ) -> faylink_contracts::PortFuture<'a, Box<dyn faylink_contracts::ByteStream>> {
        Box::pin(async move {
            let guard = self.guard(request.source)?;
            let stream = self.inner.open(request, cancel).await?;
            Ok(Box::new(TrackedStream {
                stream,
                _guard: guard,
            }) as Box<dyn faylink_contracts::ByteStream>)
        })
    }
}

#[tokio::test]
async fn batch_limits_measured_live_connections_per_origin_and_globally() {
    use std::sync::atomic::Ordering::SeqCst;
    let first = Fixture::start();
    let second = Fixture::start();
    let root = tempdir().unwrap();
    let global = Arc::new(ConnectionCount::default());
    let a = Arc::new(ConnectionCount::default());
    let b = Arc::new(ConnectionCount::default());
    let adapter = TrackedAdapter {
        inner: HttpAdapter::new(HttpPolicy::default()).unwrap(),
        global: Arc::clone(&global),
        probes: Arc::default(),
        origins: [
            (first.base.clone(), Arc::clone(&a)),
            (second.base.clone(), Arc::clone(&b)),
        ]
        .into_iter()
        .collect(),
    };
    let runtime = Runtime::new(
        Arc::new(adapter),
        NetworkConfig::new(4, 2, 1024, Duration::from_secs(1), 1024).unwrap(),
    )
    .with_adaptive(false);
    let mut scheduler = BatchScheduler::new(runtime, 4).unwrap();
    let jobs = (1..=6)
        .map(|i| {
            let fixture = if i <= 4 { &first } else { &second };
            fixture.job(root.path(), "/file", i)
        })
        .collect();
    let reports = scheduler.download_all(jobs, &Cancellation::default()).await;
    assert!(reports.iter().all(Result::is_ok));
    assert!((2..=4).contains(&global.peak.load(SeqCst)));
    assert!(a.peak.load(SeqCst) <= 2);
    assert!(b.peak.load(SeqCst) <= 2);
    assert_eq!(global.active.load(SeqCst), 0);
}

#[tokio::test]
async fn shared_rate_limit_applies_to_ranged_and_sequential_jobs() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let runtime = runtime(2).with_bandwidth_limit(Some(8192)).unwrap();
    let mut batch = BatchScheduler::new(runtime, 2).unwrap();
    let jobs = vec![
        f.job(root.path(), "/file", 1),
        f.job(root.path(), "/no-range", 2),
    ];
    let started = std::time::Instant::now();
    let outcomes = batch.download_all(jobs, &Cancellation::default()).await;
    assert!(outcomes.iter().all(Result::is_ok));
    // 16 KiB total at 8 KiB/s, less the initial ~0.1 s burst.
    assert!(started.elapsed() >= Duration::from_millis(1700));
}

#[test]
fn cli_persistent_queue_skips_completed_and_refuses_changed_manifest() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let manifest = root.path().join("batch.tsv");
    let queue = root.path().join("queue");
    let state = root.path().join("state");
    let first = root.path().join("first.bin");
    let second = root.path().join("second.bin");
    let contents = format!(
        "1\t{}/file\t{}\t{}\t\tlow\n2\t{}/no-range\t{}\t{}\t\thigh\n",
        f.base,
        first.display(),
        state.display(),
        f.base,
        second.display(),
        state.display()
    );
    fs::write(&manifest, &contents).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_faylink"))
            .arg("--queue-state")
            .arg(&queue)
            .arg("--max-tasks")
            .arg("1")
            .arg("--batch")
            .arg(&manifest)
            .output()
            .unwrap()
    };
    assert!(run().status.success());
    assert_eq!(fs::read(&first).unwrap(), expected());
    assert_eq!(fs::read(&second).unwrap(), expected());
    let again = run();
    assert!(again.status.success());
    assert_eq!(
        String::from_utf8_lossy(&again.stdout)
            .matches("Already completed")
            .count(),
        2
    );
    fs::write(&manifest, contents.replace("low", "normal")).unwrap();
    assert!(!run().status.success());
}

#[tokio::test]
async fn persistent_queue_marks_unrecorded_output_for_review() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let journal = root.path().join("queue");
    fs::create_dir(&journal).unwrap();
    let job = f.job(root.path(), "/file", 1);
    fs::write(&job.destination, b"external").unwrap();
    let mut scheduler = BatchScheduler::new(runtime(1), 1).unwrap();
    let result = scheduler
        .download_persistent(vec![job], journal.clone(), false, &Cancellation::default())
        .await
        .unwrap();
    assert!(matches!(
        &result[0],
        faylink_runtime::QueueOutcome::Finished(Err(_))
    ));
    let job = f.job(root.path(), "/file", 1);
    let result = scheduler
        .download_persistent(vec![job], journal, false, &Cancellation::default())
        .await
        .unwrap();
    assert!(matches!(
        &result[0],
        faylink_runtime::QueueOutcome::Skipped(faylink_runtime::QueueStatus::NeedsReview)
    ));
}

#[tokio::test]
async fn batch_priorities_are_stable_with_results_in_manifest_order() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let probes = Arc::new(std::sync::Mutex::new(Vec::new()));
    let adapter = TrackedAdapter {
        inner: HttpAdapter::new(HttpPolicy::default()).unwrap(),
        global: Arc::default(),
        origins: [(f.base.clone(), Arc::default())].into_iter().collect(),
        probes: Arc::clone(&probes),
    };
    let runtime = Runtime::new(
        Arc::new(adapter),
        NetworkConfig::new(1, 1, 1024, Duration::from_secs(1), 1024).unwrap(),
    )
    .with_adaptive(false)
    .with_retry_policy(RetryPolicy::disabled());
    let mut scheduler = BatchScheduler::new(runtime, 1).unwrap();
    let jobs = [
        ("/no-range?low", Priority::Low),
        ("/empty?high-first", Priority::High),
        ("/file?normal", Priority::Normal),
        ("/file?high-second", Priority::High),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (path, priority))| {
        let mut job = f.job(root.path(), path, i as u128 + 1);
        job.spec.priority = priority;
        job
    })
    .collect();
    let reports = scheduler.download_all(jobs, &Cancellation::default()).await;
    assert_eq!(
        reports
            .into_iter()
            .map(|r| r.unwrap().bytes)
            .collect::<Vec<_>>(),
        vec![8192, 0, 8192, 8192]
    );
    let ordered = [
        "/empty?high-first",
        "/file?high-second",
        "/file?normal",
        "/no-range?low",
    ]
    .map(|path| format!("{}{path}", f.base));
    assert_eq!(probes.lock().unwrap().as_slice(), ordered.as_slice());
}

#[tokio::test]
async fn progress_distinguishes_durable_ranges_and_sequential_bytes() {
    use faylink_runtime::{ProgressBus, ProgressPhase};
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let bus = ProgressBus::new(64).unwrap();
    let mut receiver = bus.subscribe();
    let mut runtime = runtime(2).with_progress(bus);
    for (id, path, mode) in [
        (1, "/file", TransferMode::Ranged),
        (2, "/unknown", TransferMode::Sequential),
    ] {
        let job = f.job(root.path(), path, id);
        let report = runtime
            .download(&job, &Cancellation::default())
            .await
            .unwrap();
        let mut events = Vec::new();
        while let Ok(event) = receiver.try_recv() {
            events.push(event);
        }
        assert!(events
            .iter()
            .all(|e| e.task == job.spec.id && e.attempt == 1));
        assert_eq!(events[0].phase, ProgressPhase::Probing);
        let verifying = events
            .iter()
            .find(|e| e.phase == ProgressPhase::Verifying)
            .unwrap();
        assert_eq!(verifying.mode, Some(mode));
        assert_eq!(verifying.bytes, report.bytes);
        if mode == TransferMode::Ranged {
            assert_eq!(verifying.durable_bytes, Some(report.bytes));
        } else {
            assert_eq!(verifying.durable_bytes, None);
            assert_eq!(verifying.total, None);
        }
        let terminal = events.last().unwrap();
        assert_eq!(terminal.phase, ProgressPhase::Completed);
        assert_eq!(terminal.total, Some(report.bytes));
        assert_eq!(terminal.durable_bytes, Some(report.bytes));
    }
}

#[tokio::test]
async fn progress_reports_retry_and_cancel_without_blocking() {
    use faylink_runtime::{ProgressBus, ProgressPhase};
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let bus = ProgressBus::new(64).unwrap();
    let mut receiver = bus.subscribe();
    let job = f.job(root.path(), "/retry-once", 1);
    let mut runtime = runtime(1)
        .with_retry_policy(RetryPolicy::default())
        .with_progress(bus);
    assert!(runtime
        .download(&job, &Cancellation::default())
        .await
        .is_ok());
    let mut events = Vec::new();
    while let Ok(event) = receiver.try_recv() {
        events.push(event);
    }
    assert!(events
        .iter()
        .any(|e| e.phase == ProgressPhase::RetryWaiting && e.attempt == 1));
    assert!(events
        .iter()
        .any(|e| e.phase == ProgressPhase::Probing && e.attempt == 2));
    assert_eq!(events.last().unwrap().phase, ProgressPhase::Completed);
    let cancel = Cancellation::default();
    cancel.cancel();
    let job = f.job(root.path(), "/file", 2);
    assert!(runtime.download(&job, &cancel).await.is_err());
    assert_eq!(receiver.try_recv().unwrap().phase, ProgressPhase::Probing);
    assert_eq!(receiver.try_recv().unwrap().phase, ProgressPhase::Cancelled);
}

#[tokio::test]
async fn server_cooldown_is_shared_by_clones_but_not_other_origins() {
    let a = Fixture::start();
    let b = Fixture::start();
    let root = tempdir().unwrap();
    let mut first = runtime(1);
    let mut second = first.clone();
    let limited = a.job(root.path(), "/retry-deferred", 1);
    assert!(matches!(
        first.download(&limited, &Cancellation::default()).await,
        Err(faylink_runtime::RuntimeError::Transfer(
            faylink_domain::DownloadError::RetryAfter(_)
        ))
    ));
    let same = a.job(root.path(), "/file", 2);
    assert!(matches!(
        second.download(&same, &Cancellation::default()).await,
        Err(faylink_runtime::RuntimeError::Transfer(
            faylink_domain::DownloadError::RetryDeferred
        ))
    ));
    let other = b.job(root.path(), "/file", 3);
    assert!(second
        .download(&other, &Cancellation::default())
        .await
        .is_ok());
}

#[tokio::test]
async fn dynamic_service_reprioritizes_cancels_and_bounds_queue() {
    use faylink_runtime::{ProgressBus, ProgressPhase, ServiceError, ServiceHandle, ServiceState};
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let bus = ProgressBus::new(64).unwrap();
    let mut events = bus.subscribe();
    let runtime = runtime(1)
        .with_bandwidth_limit(Some(4096))
        .unwrap()
        .with_progress(bus);
    let (service, worker) = ServiceHandle::start(runtime, 4).unwrap();
    let first = f.job(root.path(), "/file", 1);
    let first_id = first.spec.id;
    service.submit(first).await.unwrap();
    let started = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(started.task, first_id);
    assert_eq!(started.phase, ProgressPhase::Probing);
    for id in 2..=4 {
        service
            .submit(f.job(root.path(), "/file", id))
            .await
            .unwrap();
    }
    assert_eq!(
        service.submit(f.job(root.path(), "/file", 5)).await,
        Err(ServiceError::Capacity)
    );
    let high = TaskId::new(3).unwrap();
    service.reprioritize(high, Priority::High).await.unwrap();
    let cancelled = TaskId::new(4).unwrap();
    assert_eq!(
        service.cancel(cancelled).await.unwrap().state,
        ServiceState::Cancelled
    );
    service.forget(cancelled).await.unwrap();
    assert_eq!(service.status(cancelled).await, Err(ServiceError::NotFound));
    service.cancel(first_id).await.unwrap();
    let observation = async {
        loop {
            let event = events.recv().await.unwrap();
            if event.task != first_id && event.phase == ProgressPhase::Probing {
                return event.task;
            }
        }
    };
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), observation)
            .await
            .unwrap(),
        high
    );
    service.shutdown().await.unwrap();
    worker.await.unwrap();
    assert_eq!(service.status(high).await, Err(ServiceError::Closed));
}

#[tokio::test]
async fn parallel_service_shares_global_and_origin_reservations() {
    use faylink_runtime::{ServiceHandle, ServiceState};
    use std::sync::atomic::Ordering::SeqCst;
    let first = Fixture::start();
    let second = Fixture::start();
    let root = tempdir().unwrap();
    let global = Arc::new(ConnectionCount::default());
    let a = Arc::new(ConnectionCount::default());
    let b = Arc::new(ConnectionCount::default());
    let adapter = TrackedAdapter {
        inner: HttpAdapter::new(HttpPolicy::default()).unwrap(),
        global: Arc::clone(&global),
        probes: Arc::default(),
        origins: [
            (first.base.clone(), Arc::clone(&a)),
            (second.base.clone(), Arc::clone(&b)),
        ]
        .into_iter()
        .collect(),
    };
    let runtime = Runtime::new(
        Arc::new(adapter),
        NetworkConfig::new(4, 2, 1024, Duration::from_secs(1), 1024).unwrap(),
    )
    .with_adaptive(false);
    let (service, worker) = ServiceHandle::start_parallel(runtime, 6, 2).unwrap();
    for id in 1..=6 {
        let fixture = if id <= 3 { &first } else { &second };
        service
            .submit(fixture.job(root.path(), "/file", id))
            .await
            .unwrap();
    }
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let mut completed = 0;
            for id in 1..=6 {
                match service
                    .status(TaskId::new(id).unwrap())
                    .await
                    .unwrap()
                    .state
                {
                    ServiceState::Completed(report) => {
                        assert_eq!(report.bytes, 8192);
                        completed += 1;
                    }
                    ServiceState::Queued | ServiceState::Running => {}
                    state => panic!("unexpected state: {state:?}"),
                }
            }
            if completed == 6 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    service.shutdown().await.unwrap();
    worker.await.unwrap();
    assert!((3..=4).contains(&global.peak.load(SeqCst)));
    assert!(a.peak.load(SeqCst) <= 2);
    assert!(b.peak.load(SeqCst) <= 2);
    assert_eq!(global.active.load(SeqCst), 0);
}

#[tokio::test]
async fn persistent_dynamic_service_rebinds_after_shutdown_and_checks_output() {
    use faylink_runtime::{ServiceError, ServiceHandle, ServiceState};
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let journal = root.path().join("journal");
    fs::create_dir(&journal).unwrap();
    let slow = runtime(1).with_bandwidth_limit(Some(1024)).unwrap();
    let (service, worker) = ServiceHandle::start_persistent(slow, 4, 1, journal.clone())
        .await
        .unwrap();
    let first = f.job(root.path(), "/file?secret=test-secret-token", 1);
    let first_id = first.spec.id;
    service.submit(first).await.unwrap();
    for id in 2..=3 {
        service
            .submit(f.job(root.path(), "/file", id))
            .await
            .unwrap();
    }
    let second = TaskId::new(2).unwrap();
    let third = TaskId::new(3).unwrap();
    service.reprioritize(second, Priority::High).await.unwrap();
    service.cancel(third).await.unwrap();
    service.shutdown().await.unwrap();
    worker.await.unwrap();
    let contents = fs::read(journal.join("dynamic.sqlite3")).unwrap();
    assert!(!contents
        .windows(b"test-secret-token".len())
        .any(|w| w == b"test-secret-token"));

    let (service, worker) = ServiceHandle::start_persistent(runtime(2), 4, 2, journal.clone())
        .await
        .unwrap();
    assert_eq!(service.list().await.unwrap().len(), 3);
    assert_eq!(
        service.status(first_id).await.unwrap().state,
        ServiceState::AwaitingSource
    );
    assert_eq!(
        service.status(second).await.unwrap().priority,
        Priority::High
    );
    assert_eq!(
        service.status(third).await.unwrap().state,
        ServiceState::Cancelled
    );
    assert_eq!(
        service.submit(f.job(root.path(), "/file?wrong", 1)).await,
        Err(ServiceError::BindingMismatch)
    );
    let ambiguous = f.job(root.path(), "/file", 2);
    fs::write(&ambiguous.destination, b"existing").unwrap();
    service.submit(ambiguous).await.unwrap();
    service
        .submit(f.job(root.path(), "/file?secret=test-secret-token", 1))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let state = service.status(first_id).await.unwrap().state;
            if matches!(state, ServiceState::Completed(_)) {
                break;
            }
            assert!(matches!(
                state,
                ServiceState::Queued | ServiceState::Running
            ));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        service.status(second).await.unwrap().state,
        ServiceState::NeedsReview
    );
    assert_eq!(
        fs::read(f.job(root.path(), "/file", 2).destination).unwrap(),
        b"existing"
    );
    service.shutdown().await.unwrap();
    worker.await.unwrap();

    let (service, worker) = ServiceHandle::start_persistent(runtime(1), 4, 1, journal)
        .await
        .unwrap();
    assert_eq!(
        service.status(first_id).await.unwrap().state,
        ServiceState::CompletedPreviously
    );
    service.forget(third).await.unwrap();
    assert_eq!(service.status(third).await, Err(ServiceError::NotFound));
    service.shutdown().await.unwrap();
    worker.await.unwrap();
}

#[tokio::test]
async fn control_protocol_authenticates_and_rejects_untrusted_inputs() {
    use faylink_runtime::control::{JobResolver, LocalControl, MAX_REQUEST_BYTES};
    use faylink_runtime::ServiceHandle;
    use serde_json::{json, Value};
    struct Resolver(std::sync::Mutex<Option<DownloadJob>>);
    impl JobResolver for Resolver {
        fn resolve(&self, task: TaskId) -> faylink_contracts::PortFuture<'_, DownloadJob> {
            Box::pin(async move {
                let mut job = self.0.lock().unwrap();
                if job.as_ref().is_some_and(|job| job.spec.id == task) {
                    return Ok(job.take().unwrap());
                }
                Err(faylink_domain::DownloadError::SourceUnavailable)
            })
        }
    }
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let (service, worker) = ServiceHandle::start(runtime(1), 4).unwrap();
    let job = f.job(root.path(), "/file?secret=hidden", 1);
    let resolver = Arc::new(Resolver(std::sync::Mutex::new(Some(job))));
    let control = LocalControl::new(service.clone(), Some(resolver), [7; 32], 2).unwrap();
    let token = "07".repeat(32);
    let task = format!("{:032x}", 1);
    let request = |version, token: &str, command: Value| {
        serde_json::to_vec(&json!({
            "version": version, "request_id": 42, "token": token, "command": command
        }))
        .unwrap()
    };
    let control = &control;
    let send = |frame: Vec<u8>| async move {
        let bytes = control.handle_frame(&frame).await;
        serde_json::from_slice::<Value>(&bytes).unwrap()
    };
    let denied = send(request(
        1,
        &"08".repeat(32),
        json!({"op":"submit","task":task}),
    ))
    .await;
    assert_eq!(denied["code"], "unauthorized");
    assert!(service.list().await.unwrap().is_empty());
    assert_eq!(
        send(request(3, &token, json!({"op":"list"}))).await["code"],
        "unsupported_version"
    );
    assert_eq!(
        send(request(1, &token, json!({"op":"status","task":"invalid"}))).await["code"],
        "invalid_id"
    );
    assert_eq!(
        send(request(
            1,
            &token,
            json!({"op":"submit","task":task,"url":"http://example.test"})
        ))
        .await["code"],
        "invalid_frame"
    );
    assert_eq!(
        send(vec![0; MAX_REQUEST_BYTES + 1]).await["code"],
        "invalid_frame"
    );
    let accepted = send(request(1, &token, json!({"op":"submit","task":task}))).await;
    assert_eq!(accepted["status"], "ok");
    let listed = send(request(1, &token, json!({"op":"list"}))).await;
    assert_eq!(listed["tasks"][0]["task"], task);
    assert!(!listed.to_string().contains("hidden"));
    service.shutdown().await.unwrap();
    worker.await.unwrap();
}

#[tokio::test]
async fn private_framed_control_roundtrip_and_oversize_rejection() {
    use faylink_runtime::{
        control::{LocalControl, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES},
        framing::{serve_private_stream, FramePolicy},
        ServiceHandle,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (service, worker) = ServiceHandle::start(runtime(1), 4).unwrap();
    let control = Arc::new(LocalControl::new(service.clone(), None, [9; 32], 2).unwrap());
    let (mut client, mut server) = tokio::io::duplex(4096);
    let server_control = Arc::clone(&control);
    let server_task = tokio::spawn(async move {
        serve_private_stream(&server_control, &mut server, FramePolicy::default()).await
    });
    let frame = serde_json::to_vec(&serde_json::json!({
        "version":1,"request_id":1,"token":"09".repeat(32),"command":{"op":"list"}
    }))
    .unwrap();
    client
        .write_all(&(frame.len() as u32).to_be_bytes())
        .await
        .unwrap();
    client.write_all(&frame).await.unwrap();
    let size = client.read_u32().await.unwrap() as usize;
    assert!((1..=MAX_RESPONSE_BYTES).contains(&size));
    let mut response = vec![0; size];
    client.read_exact(&mut response).await.unwrap();
    let value: serde_json::Value = serde_json::from_slice(&response).unwrap();
    assert_eq!(value["status"], "ok");
    assert_eq!(value["tasks"], serde_json::json!([]));
    client
        .write_all(&((MAX_REQUEST_BYTES + 1) as u32).to_be_bytes())
        .await
        .unwrap();
    let error = server_task.await.unwrap().unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    service.shutdown().await.unwrap();
    worker.await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn unix_private_socket_checks_permissions_and_serves_real_peer() {
    use faylink_runtime::{
        control::LocalControl, framing::FramePolicy, unix_control::PrivateUnixControl,
        ServiceHandle,
    };
    use std::os::unix::fs::PermissionsExt;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::UnixStream,
    };
    let root = tempdir().unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(PrivateUnixControl::bind(root.path()).is_err());
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let endpoint = PrivateUnixControl::bind(root.path()).unwrap();
    let path = endpoint.path().to_owned();
    assert!(PrivateUnixControl::bind(root.path()).is_err());
    assert_eq!(
        fs::symlink_metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let (service, worker) = ServiceHandle::start(runtime(1), 4).unwrap();
    let control = LocalControl::new(service.clone(), None, [11; 32], 2).unwrap();
    let server =
        tokio::spawn(async move { endpoint.serve_one(&control, FramePolicy::default()).await });
    let mut client = UnixStream::connect(&path).await.unwrap();
    let frame = serde_json::to_vec(&serde_json::json!({
        "version":1,"request_id":1,"token":"0b".repeat(32),"command":{"op":"list"}
    }))
    .unwrap();
    client.write_u32(frame.len() as u32).await.unwrap();
    client.write_all(&frame).await.unwrap();
    let size = client.read_u32().await.unwrap() as usize;
    assert!(size <= faylink_runtime::control::MAX_RESPONSE_BYTES);
    let mut response = vec![0; size];
    client.read_exact(&mut response).await.unwrap();
    let value: serde_json::Value = serde_json::from_slice(&response).unwrap();
    assert_eq!(value["status"], "ok");
    client.shutdown().await.unwrap();
    server.await.unwrap().unwrap();
    assert!(!path.exists());
    service.shutdown().await.unwrap();
    worker.await.unwrap();
}

#[test]
fn executable_inherited_control_downloads_and_closes_on_eof() {
    use std::io::{Read, Write};
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let job = f.job(root.path(), "/file", 1);
    let manifest = root.path().join("authorized.tsv");
    fs::write(
        &manifest,
        format!(
            "1\t{}/file\t{}\t{}\n",
            f.base,
            job.destination.display(),
            job.workspace.display()
        ),
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_faylink"))
        .arg("--max-tasks")
        .arg("1")
        .arg("--control-stdio")
        .arg(&manifest)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    input.write_all(&[17; 32]).unwrap();
    input.flush().unwrap();
    let mut exchange = |command: serde_json::Value| {
        let request = serde_json::to_vec(&serde_json::json!({
            "version":1,"request_id":1,"token":"11".repeat(32),"command":command
        }))
        .unwrap();
        input
            .write_all(&(request.len() as u32).to_be_bytes())
            .unwrap();
        input.write_all(&request).unwrap();
        input.flush().unwrap();
        let mut header = [0; 4];
        output.read_exact(&mut header).unwrap();
        let size = u32::from_be_bytes(header) as usize;
        assert!(size <= faylink_runtime::control::MAX_RESPONSE_BYTES);
        let mut data = vec![0; size];
        output.read_exact(&mut data).unwrap();
        serde_json::from_slice::<serde_json::Value>(&data).unwrap()
    };
    let id = format!("{:032x}", 1);
    let accepted = exchange(serde_json::json!({"op":"submit","task":id}));
    assert_eq!(accepted["status"], "ok");
    let start = std::time::Instant::now();
    loop {
        let state = exchange(serde_json::json!({"op":"status","task":id}));
        assert_eq!(state["status"], "ok");
        if state["tasks"][0]["state"] == "completed" {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    }
    let legacy = exchange(serde_json::json!({"op":"status","task":id}));
    assert!(legacy["tasks"][0].get("progress").is_none());
    let observed = exchange(serde_json::json!({"op":"progress","task":id}));
    assert_eq!(observed["tasks"][0]["progress"]["phase"], "completed");
    drop(input);
    assert!(child.wait().unwrap().success());
    assert_eq!(fs::read(job.destination).unwrap(), expected());
}

#[test]
fn typed_process_client_recovers_completed_task() {
    use faylink_runtime::client::{ClientError, ClientState, ProcessClient, RemoteCode};
    let f = Fixture::start();
    let root = tempdir().unwrap();
    let job = f.job(root.path(), "/file", 1);
    let manifest = root.path().join("authorized.tsv");
    let queue = root.path().join("queue");
    fs::write(
        &manifest,
        format!(
            "1\t{}/file\t{}\t{}\n",
            f.base,
            job.destination.display(),
            job.workspace.display()
        ),
    )
    .unwrap();
    let exe = std::path::Path::new(env!("CARGO_BIN_EXE_faylink"));
    let task = job.spec.id;
    let mut client = ProcessClient::spawn(exe, &manifest, Some(&queue), 1).unwrap();
    assert!(client.list().unwrap().is_empty());
    assert!(matches!(
        client.submit(TaskId::new(999).unwrap()),
        Err(ClientError::Remote(RemoteCode::SourceRejected))
    ));
    assert!(matches!(
        client.status(task),
        Err(ClientError::Remote(RemoteCode::NotFound))
    ));
    client.submit(task).unwrap();
    let start = std::time::Instant::now();
    loop {
        let snapshot = client.status(task).unwrap().remove(0);
        assert_eq!(snapshot.task, task);
        if snapshot.state == ClientState::Completed {
            assert_eq!(snapshot.bytes, Some(expected().len() as u64));
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(client.shutdown().unwrap().success());
    assert_eq!(fs::read(&job.destination).unwrap(), expected());
    let mut client = ProcessClient::spawn(exe, &manifest, Some(&queue), 1).unwrap();
    assert_eq!(
        client.status(task).unwrap()[0].state,
        ClientState::CompletedPreviously
    );
    assert!(client.shutdown().unwrap().success());
}

#[tokio::test]
async fn async_client_completes_and_shuts_down() {
    use faylink_runtime::async_client::{AsyncProcessClient, ProcessDeadlines};
    use faylink_runtime::client::{ClientError, ClientPhase, ClientState, RemoteCode};
    let fixture = Fixture::start();
    let root = tempdir().unwrap();
    let job = fixture.job(root.path(), "/file", 1);
    let manifest = root.path().join("authorized.tsv");
    fs::write(
        &manifest,
        format!(
            "1\t{}/file\t{}\t{}\n",
            fixture.base,
            job.destination.display(),
            job.workspace.display()
        ),
    )
    .unwrap();
    let mut client = AsyncProcessClient::spawn(
        Path::new(env!("CARGO_BIN_EXE_faylink")),
        &manifest,
        None,
        1,
        ProcessDeadlines::default(),
    )
    .await
    .unwrap();
    assert!(matches!(
        client.submit(TaskId::new(999).unwrap()).await,
        Err(ClientError::Remote(RemoteCode::SourceRejected))
    ));
    client.submit(job.spec.id).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let state = client.progress(job.spec.id).await.unwrap().remove(0);
            if state.state == ClientState::Completed {
                assert_eq!(state.bytes, Some(expected().len() as u64));
                let progress = state.progress.unwrap();
                assert_eq!(progress.phase, ClientPhase::Completed);
                assert_eq!(progress.durable_bytes, state.bytes);
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(client.shutdown().await.unwrap().success());
    assert_eq!(fs::read(job.destination).unwrap(), expected());
}

#[tokio::test]
async fn service_progress_reports_real_checkpoint_bytes_before_completion() {
    use faylink_runtime::{ProgressPhase, ServiceHandle, ServiceState};
    let fixture = Fixture::start();
    let root = tempdir().unwrap();
    let job = fixture.job(root.path(), "/file", 1);
    let task = job.spec.id;
    let runtime = runtime(1).with_bandwidth_limit(Some(4096)).unwrap();
    let (service, worker) = ServiceHandle::start(runtime, 4).unwrap();
    service.submit(job).await.unwrap();
    let mut saw_partial = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let view = service.progress(task).await.unwrap();
            if let Some(progress) = view.progress {
                assert_eq!(progress.task, task);
                if progress.phase == ProgressPhase::Transferring
                    && progress.bytes > 0
                    && progress.bytes < expected().len() as u64
                {
                    assert_eq!(progress.durable_bytes, Some(progress.bytes));
                    saw_partial = true;
                }
            }
            if matches!(view.snapshot.state, ServiceState::Completed(_)) {
                let progress = view.progress.unwrap();
                assert_eq!(progress.phase, ProgressPhase::Completed);
                assert_eq!(progress.bytes, expected().len() as u64);
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    assert!(saw_partial);
    service.shutdown().await.unwrap();
    worker.await.unwrap();
}

#[tokio::test]
async fn durable_pause_reopens_and_resumes_matching_ranged_job() {
    use faylink_runtime::{ServiceError, ServiceHandle, ServiceState};
    let fixture = Fixture::start();
    let root = tempdir().unwrap();
    let journal = root.path().join("queue");
    fs::create_dir(&journal).unwrap();
    let job = fixture.job(root.path(), "/file", 1);
    let task = job.spec.id;
    let slow = runtime(1).with_bandwidth_limit(Some(4096)).unwrap();
    let (service, worker) = ServiceHandle::start_persistent(slow, 4, 1, journal.clone())
        .await
        .unwrap();
    service.submit(job.clone()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let view = service.progress(task).await.unwrap();
            if view.progress.and_then(|p| p.durable_bytes).unwrap_or(0) >= 1024 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        service.pause(task).await.unwrap().state,
        ServiceState::Pausing
    );
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let state = service.status(task).await.unwrap().state;
            if state == ServiceState::Paused {
                break;
            }
            assert_eq!(state, ServiceState::Pausing);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(!job.destination.exists());
    service.reprioritize(task, Priority::High).await.unwrap();
    service.shutdown().await.unwrap();
    worker.await.unwrap();

    let (service, worker) = ServiceHandle::start_persistent(runtime(1), 4, 1, journal)
        .await
        .unwrap();
    assert_eq!(
        service.status(task).await.unwrap().state,
        ServiceState::Paused
    );
    assert_eq!(service.status(task).await.unwrap().priority, Priority::High);
    assert!(matches!(
        service.submit(job.clone()).await,
        Err(ServiceError::Duplicate)
    ));
    let mut wrong = job.clone();
    wrong.destination = root.path().join("wrong");
    assert!(matches!(
        service.resume(wrong).await,
        Err(ServiceError::BindingMismatch)
    ));
    service.resume(job.clone()).await.unwrap();
    let report = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match service.status(task).await.unwrap().state {
                ServiceState::Completed(report) => break report,
                ServiceState::Queued | ServiceState::Running => {}
                other => panic!("unexpected resumed state: {other:?}"),
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(report.resumed_bytes >= 1024);
    assert_eq!(fs::read(job.destination).unwrap(), expected());
    service.shutdown().await.unwrap();
    worker.await.unwrap();
}

#[tokio::test]
async fn queued_pause_and_cancel_are_distinct() {
    use faylink_runtime::{ServiceError, ServiceHandle, ServiceState};
    let fixture = Fixture::start();
    let root = tempdir().unwrap();
    let slow = runtime(1).with_bandwidth_limit(Some(1024)).unwrap();
    let (service, worker) = ServiceHandle::start(slow, 4).unwrap();
    service
        .submit(fixture.job(root.path(), "/file", 1))
        .await
        .unwrap();
    let job = fixture.job(root.path(), "/file", 2);
    let task = job.spec.id;
    service.submit(job.clone()).await.unwrap();
    assert_eq!(
        service.pause(task).await.unwrap().state,
        ServiceState::Paused
    );
    assert_eq!(
        service.pause(task).await.unwrap().state,
        ServiceState::Paused
    );
    assert_eq!(
        service.cancel(task).await.unwrap().state,
        ServiceState::Cancelled
    );
    assert!(matches!(
        service.resume(job).await,
        Err(ServiceError::InvalidState)
    ));
    service.shutdown().await.unwrap();
    worker.await.unwrap();
}

#[tokio::test]
async fn v2_control_pause_and_resume_require_authorized_binding() {
    use faylink_contracts::PortFuture;
    use faylink_domain::DownloadError;
    use faylink_runtime::{
        control::{JobResolver, LocalControl},
        ServiceHandle,
    };
    use serde_json::{json, Value};
    struct Resolver(DownloadJob);
    impl JobResolver for Resolver {
        fn resolve(&self, task: TaskId) -> PortFuture<'_, DownloadJob> {
            Box::pin(async move {
                if self.0.spec.id == task {
                    Ok(self.0.clone())
                } else {
                    Err(DownloadError::SourceUnavailable)
                }
            })
        }
    }
    let fixture = Fixture::start();
    let root = tempdir().unwrap();
    let job = fixture.job(root.path(), "/file", 1);
    let task = format!("{:032x}", job.spec.id.get());
    let slow = runtime(1).with_bandwidth_limit(Some(4096)).unwrap();
    let (service, worker) = ServiceHandle::start(slow, 4).unwrap();
    let control = LocalControl::new(
        service.clone(),
        Some(Arc::new(Resolver(job.clone()))),
        [7; 32],
        2,
    )
    .unwrap();
    let control = &control;
    let call = |version, op: &str| {
        let data = serde_json::to_vec(&json!({
            "version":version,"request_id":1,"token":"07".repeat(32),
            "command":{"op":op,"task":task}
        }))
        .unwrap();
        async move { serde_json::from_slice::<Value>(&control.handle_frame(&data).await).unwrap() }
    };
    assert_eq!(call(2, "submit").await["status"], "ok");
    assert_eq!(call(1, "pause").await["code"], "unsupported_version");
    assert_eq!(call(2, "pause").await["status"], "ok");
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let response = call(2, "status").await;
            if response["tasks"][0]["state"] == "paused" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(call(1, "status").await["code"], "unsupported_version");
    assert_eq!(call(1, "resume").await["code"], "unsupported_version");
    assert_eq!(call(2, "resume").await["status"], "ok");
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if call(2, "status").await["tasks"][0]["state"] == "completed" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(fs::read(job.destination).unwrap(), expected());
    service.shutdown().await.unwrap();
    worker.await.unwrap();
}

#[tokio::test]
async fn paused_sequential_transfer_restarts_without_false_resume() {
    use faylink_runtime::{ProgressPhase, ServiceHandle, ServiceState};
    let fixture = Fixture::start();
    let root = tempdir().unwrap();
    let job = fixture.job(root.path(), "/no-range", 1);
    let task = job.spec.id;
    let slow = runtime(1).with_bandwidth_limit(Some(4096)).unwrap();
    let (service, worker) = ServiceHandle::start(slow, 4).unwrap();
    service.submit(job.clone()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let view = service.progress(task).await.unwrap();
            if let Some(p) = view.progress {
                if p.phase == ProgressPhase::Transferring && p.bytes > 0 {
                    assert_eq!(p.durable_bytes, None);
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    service.pause(task).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let state = service.status(task).await.unwrap().state;
            if state == ServiceState::Paused {
                break;
            }
            assert_eq!(state, ServiceState::Pausing);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    service.resume(job.clone()).await.unwrap();
    let report = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match service.status(task).await.unwrap().state {
                ServiceState::Completed(report) => break report,
                ServiceState::Queued | ServiceState::Running => {}
                other => panic!("unexpected sequential state {other:?}"),
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(report.resumed_bytes, 0);
    assert_eq!(fs::read(job.destination).unwrap(), expected());
    service.shutdown().await.unwrap();
    worker.await.unwrap();
}

#[tokio::test]
async fn paused_resume_refuses_existing_output() {
    use faylink_runtime::{ServiceHandle, ServiceState};
    let fixture = Fixture::start();
    let root = tempdir().unwrap();
    let job = fixture.job(root.path(), "/file", 2);
    let task = job.spec.id;
    let slow = runtime(1).with_bandwidth_limit(Some(1024)).unwrap();
    let (service, worker) = ServiceHandle::start(slow, 4).unwrap();
    service
        .submit(fixture.job(root.path(), "/file", 1))
        .await
        .unwrap();
    service.submit(job.clone()).await.unwrap();
    assert_eq!(
        service.pause(task).await.unwrap().state,
        ServiceState::Paused
    );
    fs::write(&job.destination, b"existing output").unwrap();
    assert_eq!(
        service.resume(job.clone()).await.unwrap().state,
        ServiceState::NeedsReview
    );
    assert_eq!(fs::read(job.destination).unwrap(), b"existing output");
    service.shutdown().await.unwrap();
    worker.await.unwrap();
}

#[test]
fn cli_resource_limit_refuses_oversized_and_unknown_outputs() {
    let f = Fixture::start();
    let root = tempdir().unwrap();
    for (id, path, limit, success) in [
        ("1", "/file", "4096", false),
        ("2", "/unknown", "8192", false),
        ("3", "/file", "8192", true),
    ] {
        let output = root.path().join(format!("{id}.bin"));
        let status = Command::new(env!("CARGO_BIN_EXE_faylink"))
            .args(["--max-resource-bytes", limit, id])
            .arg(format!("{}{path}", f.base))
            .arg(&output)
            .arg(root.path().join(id))
            .status()
            .unwrap();
        assert_eq!(status.success(), success);
        if success {
            assert_eq!(fs::read(output).unwrap(), expected());
        } else {
            assert!(!output.exists());
        }
    }
}
