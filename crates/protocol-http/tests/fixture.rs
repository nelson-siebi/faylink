use faylink_contracts::{ByteStream, Cancellation, ProtocolAdapter, SourceRef, TransferRequest};
use faylink_domain::{DownloadError, SegmentRange};
use faylink_protocol_http::{HttpAdapter, HttpPolicy};
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};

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
            .arg("--port")
            .arg("0")
            .stdout(Stdio::piped())
            .spawn()
            .expect("Python 3 is required for HTTP integration tests");
        let mut fixture = Self {
            base: String::new(),
            child,
        };
        let mut reader = BufReader::new(fixture.child.stdout.take().unwrap());
        reader.read_line(&mut fixture.base).unwrap();
        fixture.base = fixture.base.trim().to_owned();
        assert!(fixture.base.starts_with("http://127.0.0.1:"));
        fixture
    }

    fn source(&self, path: &str) -> SourceRef {
        SourceRef::new(format!("{}{path}", self.base)).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn adapter() -> HttpAdapter {
    HttpAdapter::new(HttpPolicy {
        connect_timeout: Duration::from_secs(2),
        idle_timeout: Duration::from_secs(2),
    })
    .unwrap()
}

fn expected() -> Vec<u8> {
    (0..=255).cycle().take(8192).collect()
}

async fn read_all(
    mut stream: Box<dyn ByteStream>,
    cancel: &Cancellation,
) -> Result<Vec<u8>, DownloadError> {
    let mut result = Vec::new();
    let mut buf = [0; 73];
    loop {
        let n = stream.read(&mut buf, cancel).await?;
        if n == 0 {
            return Ok(result);
        }
        result.extend_from_slice(&buf[..n]);
        assert!(result.len() <= 8192, "fixture unexpectedly exceeded size");
    }
}

fn open_error(result: Result<Box<dyn ByteStream>, DownloadError>) -> DownloadError {
    match result {
        Ok(_) => panic!("expected rejection before body delivery"),
        Err(error) => error,
    }
}

#[tokio::test]
async fn reconstructs_real_http_ranges_concurrently() {
    let f = Fixture::start();
    let a = adapter();
    let s = f.source("/file");
    let c = Cancellation::default();
    let m = a.probe(&s, &c).await.unwrap();
    assert_eq!(m.byte_len, Some(8192));
    assert!(m.range_supported);
    let tag = m.strong_validator.as_deref().unwrap();
    let fetch = async |start, end| {
        let stream = a
            .open(
                TransferRequest {
                    source: &s,
                    range: Some(SegmentRange::new(start, end).unwrap()),
                    expected_validator: Some(tag),
                },
                &c,
            )
            .await
            .unwrap();
        read_all(stream, &c).await.unwrap()
    };
    let (left, right) = tokio::join!(fetch(0, 4096), fetch(4096, 8192));
    assert_eq!([left, right].concat(), expected());
}

#[tokio::test]
async fn sequential_known_unknown_and_empty_sources() {
    let f = Fixture::start();
    let a = adapter();
    let c = Cancellation::default();
    for (path, length) in [
        ("/no-range", Some(8192)),
        ("/unknown", None),
        ("/empty", Some(0)),
    ] {
        let s = f.source(path);
        let m = a.probe(&s, &c).await.unwrap();
        assert!(!m.range_supported);
        assert_eq!(m.byte_len, length);
        let stream = a
            .open(
                TransferRequest {
                    source: &s,
                    range: None,
                    expected_validator: m.strong_validator.as_deref(),
                },
                &c,
            )
            .await
            .unwrap();
        let bytes = read_all(stream, &c).await.unwrap();
        assert_eq!(
            bytes,
            if length == Some(0) {
                vec![]
            } else {
                expected()
            }
        );
    }
}

#[tokio::test]
async fn rejects_changed_or_ignored_or_malformed_range_before_body() {
    let f = Fixture::start();
    let a = adapter();
    let c = Cancellation::default();
    for (path, error) in [
        ("/ignore-after-probe", DownloadError::RangeUnsupported),
        ("/change-after-probe", DownloadError::SourceChanged),
        ("/bad-after-probe", DownloadError::InvalidResponse),
    ] {
        let s = f.source(path);
        let m = a.probe(&s, &c).await.unwrap();
        let result = a
            .open(
                TransferRequest {
                    source: &s,
                    range: Some(SegmentRange::new(10, 20).unwrap()),
                    expected_validator: m.strong_validator.as_deref(),
                },
                &c,
            )
            .await;
        assert_eq!(open_error(result), error);
    }
}

#[tokio::test]
async fn weak_validator_cannot_be_used_for_ranged_transfer() {
    let f = Fixture::start();
    let a = adapter();
    let c = Cancellation::default();
    let s = f.source("/weak");
    let m = a.probe(&s, &c).await.unwrap();
    assert!(m.range_supported);
    assert!(m.strong_validator.is_none());
    let result = a
        .open(
            TransferRequest {
                source: &s,
                range: Some(SegmentRange::new(1, 2).unwrap()),
                expected_validator: None,
            },
            &c,
        )
        .await;
    assert_eq!(open_error(result), DownloadError::SourceChanged);
}

#[tokio::test]
async fn truncated_stream_errors_and_never_signals_successful_eof() {
    let f = Fixture::start();
    let a = adapter();
    let c = Cancellation::default();
    let s = f.source("/truncate");
    let stream = a
        .open(
            TransferRequest {
                source: &s,
                range: None,
                expected_validator: None,
            },
            &c,
        )
        .await
        .unwrap();
    assert!(read_all(stream, &c).await.is_err());
}

#[tokio::test]
async fn rejects_redirect_and_wrong_resource_validator() {
    let f = Fixture::start();
    let a = adapter();
    let c = Cancellation::default();
    assert!(matches!(
        a.probe(&f.source("/redirect"), &c).await,
        Err(DownloadError::RedirectUnsupported)
    ));
    let m = a.probe(&f.source("/file"), &c).await.unwrap();
    let s = f.source("/changed");
    let result = a
        .open(
            TransferRequest {
                source: &s,
                range: None,
                expected_validator: m.strong_validator.as_deref(),
            },
            &c,
        )
        .await;
    assert_eq!(open_error(result), DownloadError::SourceChanged);
}

#[tokio::test]
async fn cancellation_and_idle_timeout_are_errors() {
    let f = Fixture::start();
    let a = HttpAdapter::new(HttpPolicy {
        connect_timeout: Duration::from_secs(1),
        idle_timeout: Duration::from_millis(100),
    })
    .unwrap();
    let c = Cancellation::default();
    assert!(matches!(
        a.probe(&f.source("/slow"), &c).await,
        Err(DownloadError::TransientNetwork)
    ));
    let a = adapter();
    let mut stream = a
        .open(
            TransferRequest {
                source: &f.source("/file"),
                range: None,
                expected_validator: None,
            },
            &c,
        )
        .await
        .unwrap();
    c.cancel();
    assert_eq!(
        stream.read(&mut [0; 10], &c).await,
        Err(DownloadError::Cancelled)
    );
    assert!(matches!(
        a.probe(&f.source("/file"), &c).await,
        Err(DownloadError::Cancelled)
    ));
}

#[tokio::test]
async fn representation_limit_checks_probe_and_open_for_known_and_unknown_sizes() {
    let fixture = Fixture::start();
    let cancel = Cancellation::default();
    let limited = adapter().with_representation_limit(4096).unwrap();
    for path in ["/file", "/no-range", "/unknown"] {
        let source = fixture.source(path);
        assert!(matches!(
            limited.probe(&source, &cancel).await,
            Err(DownloadError::InvalidResponse)
        ));
    }
    for path in ["/no-range", "/unknown"] {
        let source = fixture.source(path);
        let request = TransferRequest {
            source: &source,
            range: None,
            expected_validator: None,
        };
        assert_eq!(
            open_error(limited.open(request, &cancel).await),
            DownloadError::InvalidResponse
        );
    }
    let source = fixture.source("/file");
    let full = adapter().probe(&source, &cancel).await.unwrap();
    let request = TransferRequest {
        source: &source,
        range: Some(SegmentRange::new(0, 1024).unwrap()),
        expected_validator: full.strong_validator.as_deref(),
    };
    assert_eq!(
        open_error(limited.open(request, &cancel).await),
        DownloadError::InvalidResponse
    );
    let accepted = adapter().with_representation_limit(8192).unwrap();
    assert_eq!(
        accepted.probe(&source, &cancel).await.unwrap().byte_len,
        Some(8192)
    );
    assert!(adapter().with_representation_limit(0).is_err());
}
