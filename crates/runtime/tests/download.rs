use faylink_config::NetworkConfig;
use faylink_contracts::{Cancellation, SourceRef};
use faylink_domain::{Priority, ResourceId, TaskId, TaskSpec};
use faylink_protocol_http::{HttpAdapter, HttpPolicy};
use faylink_runtime::{DownloadJob, Runtime, TransferMode};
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
    assert!(resumed > 0 && resumed < 262_144);
    assert_eq!(fs::read(output).unwrap(), expected().repeat(32));
}
