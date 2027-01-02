use faylink_config::{NetworkConfig, Settings};
use faylink_contracts::{Cancellation, PortFuture, SourceRef};
use faylink_domain::{DownloadError, Priority, ResourceId, TaskId, TaskSpec};
use faylink_protocol_http::{validate_session_url, HttpAdapter, HttpPolicy};
use faylink_runtime::{
    control::JobResolver, inherited_control::serve_inherited, BatchScheduler, DownloadJob,
    DownloadReport, QueueOutcome, QueueStatus, RetryPolicy, Runtime, ServiceHandle,
};
use std::{collections::HashMap, env, fs, io::Read, path::PathBuf, process::ExitCode, sync::Arc};

const USAGE: &str =
    "Usage: faylink [--no-retry] [--fixed-workers] [--config FILE] [--checkpoint-bytes N] [--rate-limit BYTES_PER_SEC] [--max-resource-bytes N] <task-id-hex> <url> <destination> <workspace> [expected-sha256]\n\
     Batch: faylink [options] [--max-tasks N] [--queue-state DIR] [--retry-failed] --batch <TSV-file>\n\
     Control child: faylink [options] [--max-tasks N] [--queue-state DIR] --control-stdio <TSV-file>\n\
     TSV: task-id, URL, destination, workspace, optional SHA-256 and optional priority (low/normal/high), separated by tabs.\n\
     Reuse the same task ID, URL and workspace to resume a validated ranged download.\n\
     Only use authorized URLs and trusted local directories.";

fn digest(value: &str) -> Option<[u8; 32]> {
    if value.len() != 64 || !value.is_ascii() {
        return None;
    }
    let mut result = [0; 32];
    for (i, byte) in result.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(result)
}

fn parse_job(args: &[String]) -> Result<DownloadJob, &'static str> {
    if !(4..=6).contains(&args.len()) {
        return Err(USAGE);
    }
    let id = u128::from_str_radix(&args[0], 16).map_err(|_| "Invalid task ID")?;
    let task = TaskId::new(id).map_err(|_| "Invalid task ID")?;
    let resource = ResourceId::new(id).map_err(|_| "Invalid task ID")?;
    let expected_sha256 = match args.get(4) {
        Some(value) if !value.is_empty() => Some(digest(value).ok_or("Invalid SHA-256")?),
        _ => None,
    };
    let priority = match args.get(5).map(String::as_str) {
        None | Some("normal") => Priority::Normal,
        Some("low") => Priority::Low,
        Some("high") => Priority::High,
        _ => return Err("Invalid priority"),
    };
    let cwd = env::current_dir().map_err(|_| "Cannot determine current directory")?;
    let absolute = |value: &str| cwd.join(PathBuf::from(value));
    let workspace = absolute(&args[3]);
    fs::create_dir_all(&workspace).map_err(|_| "Cannot create workspace")?;
    Ok(DownloadJob {
        spec: TaskSpec {
            id: task,
            // Temporary local identifiers; there is no source registry yet.
            source: resource,
            destination: resource,
            priority,
            expected_sha256,
        },
        source: Arc::new(SourceRef::new(args[1].clone()).map_err(|_| "Invalid source")?),
        workspace,
        destination: absolute(&args[2]),
    })
}

struct Options {
    config: NetworkConfig,
    retry: RetryPolicy,
    adaptive: bool,
    checkpoint: usize,
    max_tasks: Option<u32>,
    rate: Option<u64>,
    max_resource_bytes: Option<u64>,
    queue_state: Option<PathBuf>,
    retry_failed: bool,
}

fn options(args: &mut Vec<String>) -> Result<Options, &'static str> {
    let mut result = Options {
        config: NetworkConfig::default(),
        retry: RetryPolicy::default(),
        adaptive: true,
        checkpoint: 256 * 1024,
        max_tasks: None,
        rate: None,
        max_resource_bytes: None,
        queue_state: None,
        retry_failed: false,
    };
    loop {
        match args.first().map(String::as_str) {
            Some("--no-retry") => {
                result.retry = RetryPolicy::disabled();
                args.remove(0);
            }
            Some("--fixed-workers") => {
                result.adaptive = false;
                args.remove(0);
            }
            Some("--retry-failed") => {
                result.retry_failed = true;
                args.remove(0);
            }
            Some(
                "--config"
                | "--checkpoint-bytes"
                | "--max-tasks"
                | "--rate-limit"
                | "--queue-state"
                | "--max-resource-bytes",
            ) => {
                let key = args.remove(0);
                if args.is_empty() {
                    return Err("Missing option value");
                }
                let value = args.remove(0);
                match key.as_str() {
                    "--config" => {
                        result.config = Settings::load(&PathBuf::from(value))
                            .map_err(|_| "Invalid configuration file")?
                            .network();
                    }
                    "--checkpoint-bytes" => {
                        result.checkpoint = value.parse().map_err(|_| "Invalid checkpoint size")?;
                    }
                    "--rate-limit" => {
                        result.rate = Some(value.parse().map_err(|_| "Invalid rate limit")?);
                    }
                    "--max-resource-bytes" => {
                        result.max_resource_bytes =
                            Some(value.parse().map_err(|_| "Invalid resource limit")?);
                    }
                    "--queue-state" => {
                        result.queue_state = Some(PathBuf::from(value));
                    }
                    _ => {
                        result.max_tasks = Some(value.parse().map_err(|_| "Invalid task limit")?);
                    }
                }
            }
            _ => break,
        }
    }
    Ok(result)
}

fn read_jobs(path: &str, allow_empty: bool) -> Result<Vec<DownloadJob>, &'static str> {
    let mut contents = String::new();
    fs::File::open(path)
        .map_err(|_| "Cannot open batch file")?
        .take(1024 * 1024 + 1)
        .read_to_string(&mut contents)
        .map_err(|_| "Invalid batch file")?;
    if contents.len() > 1024 * 1024 {
        return Err("Batch file too large");
    }
    let mut jobs = Vec::new();
    for line in contents.lines().filter(|line| !line.trim().is_empty()) {
        if jobs.len() >= 1024 {
            return Err("Too many batch tasks");
        }
        let fields: Vec<_> = line.split('\t').map(str::to_owned).collect();
        jobs.push(parse_job(&fields)?);
    }
    if jobs.is_empty() && !allow_empty {
        return Err("Empty batch");
    }
    Ok(jobs)
}

fn batch(path: &str) -> Result<Vec<DownloadJob>, &'static str> {
    read_jobs(path, false)
}

fn authorized_catalog(path: &str) -> Result<HashMap<TaskId, DownloadJob>, &'static str> {
    let mut catalog = HashMap::new();
    for job in read_jobs(path, true)? {
        if catalog.insert(job.spec.id, job).is_some() {
            return Err("Duplicate task ID in authorized manifest");
        }
    }
    Ok(catalog)
}

/// The parent may atomically replace this trusted local file. Each submission
/// revalidates the complete catalog; durable bindings still protect resumes.
struct ManifestResolver(String);

const SESSION_MARKER: &str = "faylink-session-source";

impl JobResolver for ManifestResolver {
    fn resolve(&self, task: TaskId) -> PortFuture<'_, DownloadJob> {
        let path = self.0.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                authorized_catalog(&path)
                    .ok()
                    .and_then(|mut catalog| catalog.remove(&task))
                    .filter(|job| job.source.expose_to_adapter() != SESSION_MARKER)
                    .ok_or(DownloadError::SourceUnavailable)
            })
            .await
            .map_err(|_| DownloadError::SourceUnavailable)?
        })
    }

    fn resolve_session(&self, task: TaskId, source: String) -> PortFuture<'_, DownloadJob> {
        let path = self.0.clone();
        Box::pin(async move {
            validate_session_url(&source)?;
            tokio::task::spawn_blocking(move || {
                let mut job = authorized_catalog(&path)
                    .ok()
                    .and_then(|mut catalog| catalog.remove(&task))
                    .filter(|job| job.source.expose_to_adapter() == SESSION_MARKER)
                    .ok_or(DownloadError::SourceUnavailable)?;
                job.source = Arc::new(SourceRef::new(source)?);
                Ok(job)
            })
            .await
            .map_err(|_| DownloadError::SourceUnavailable)?
        })
    }
}

async fn control_stdio(runtime: Runtime, options: Options, path: &str) -> Result<(), &'static str> {
    if options.retry_failed {
        return Err("--retry-failed is only available for batch mode");
    }
    authorized_catalog(path)?;
    let resolver: Arc<dyn JobResolver> = Arc::new(ManifestResolver(path.to_owned()));
    let limit = options
        .max_tasks
        .unwrap_or(4.min(options.config.global_workers()));
    let (service, worker) = if let Some(root) = options.queue_state {
        fs::create_dir_all(&root).map_err(|_| "Cannot create queue directory")?;
        ServiceHandle::start_persistent(runtime, 1024, limit, root)
            .await
            .map_err(|_| "Cannot open persistent service")?
    } else {
        ServiceHandle::start_parallel(runtime, 1024, limit).ok_or("Invalid service policy")?
    };
    let handle = tokio::runtime::Handle::current();
    let service_clone = service.clone();
    let served = tokio::task::spawn_blocking(move || {
        let mut input = std::io::stdin().lock();
        let mut output = std::io::stdout().lock();
        serve_inherited(
            &handle,
            service_clone,
            Some(resolver),
            &mut input,
            &mut output,
        )
    })
    .await;
    let shutdown = service.shutdown().await;
    let joined = worker.await;
    if !matches!(served, Ok(Ok(()))) || shutdown.is_err() || joined.is_err() {
        return Err("Control session failed");
    }
    Ok(())
}

fn print_report(report: DownloadReport) {
    print!(
        "Completed: {:?}, {} bytes, {} resumed, SHA-256 ",
        report.mode, report.bytes, report.resumed_bytes
    );
    for byte in report.sha256 {
        print!("{byte:02x}");
    }
    println!(
        ", attempts {}, peak workers {}",
        report.attempts, report.peak_workers
    );
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PrivateBearerJob {
    url: String,
    token: String,
    destination: String,
}

async fn private_bearer_stdio() -> Result<(), &'static str> {
    let mut input = String::new();
    std::io::stdin()
        .lock()
        .take(16 * 1024 + 1)
        .read_to_string(&mut input)
        .map_err(|_| "Private request refused")?;
    if input.len() > 16 * 1024 {
        return Err("Private request refused");
    }
    let request: PrivateBearerJob =
        serde_json::from_str(&input).map_err(|_| "Private request refused")?;
    drop(input);
    let source = SourceRef::new(request.url.clone()).map_err(|_| "Private request refused")?;
    let adapter = HttpAdapter::new(HttpPolicy::default())
        .and_then(|adapter| adapter.with_bearer(&source, &request.token))
        .map_err(|_| "Private request refused")?;
    drop(request.token);
    let destination = env::current_dir()
        .map_err(|_| "Invalid destination")?
        .join(&request.destination);
    if destination.exists() || destination.is_symlink() {
        return Err("Destination already exists");
    }
    let parent = destination.parent().ok_or("Invalid destination")?;
    let scratch = tempfile::Builder::new()
        .prefix(".faylink-auth-")
        .tempdir_in(parent)
        .map_err(|_| "Private workspace unavailable")?;
    let job = parse_job(&[
        "1".to_owned(),
        request.url,
        request.destination,
        scratch
            .path()
            .to_str()
            .ok_or("Invalid workspace")?
            .to_owned(),
    ])?;
    let mut runtime = Runtime::new(Arc::new(adapter), NetworkConfig::default());
    let report = runtime
        .download(&job, &Cancellation::default())
        .await
        .map_err(|_| "Private transfer failed")?;
    print_report(report);
    Ok(())
}

async fn run() -> Result<(), &'static str> {
    let mut args: Vec<_> = env::args().skip(1).collect();
    if args.len() == 1 && matches!(args[0].as_str(), "--help" | "-h") {
        println!("{USAGE}");
        return Ok(());
    }
    if args.len() == 1 && args[0] == "--private-bearer-stdio" {
        return private_bearer_stdio().await;
    }
    let options = options(&mut args)?;
    let mut adapter =
        HttpAdapter::new(HttpPolicy::default()).map_err(|_| "HTTP initialization failed")?;
    if let Some(limit) = options.max_resource_bytes {
        adapter = adapter
            .with_representation_limit(limit)
            .map_err(|_| "Invalid resource limit")?;
    }
    let mut runtime = Runtime::new(Arc::new(adapter), options.config)
        .with_retry_policy(options.retry)
        .with_adaptive(options.adaptive)
        .with_checkpoint_bytes(options.checkpoint)
        .ok_or("Invalid checkpoint size (1024 to 1048576)")?
        .with_bandwidth_limit(options.rate)
        .ok_or("Invalid rate limit (1 to 1073741824 bytes/s)")?;
    if args.first().is_some_and(|arg| arg == "--control-stdio") {
        if args.len() != 2 {
            return Err(USAGE);
        }
        return control_stdio(runtime, options, &args[1]).await;
    }
    let cancel = Cancellation::default();
    if args.first().is_some_and(|arg| arg == "--batch") {
        if args.len() != 2 {
            return Err(USAGE);
        }
        let jobs = batch(&args[1])?;
        let limit = options
            .max_tasks
            .unwrap_or(4.min(options.config.global_workers()));
        let mut scheduler = BatchScheduler::new(runtime, limit).ok_or("Invalid task limit")?;
        let mut failed = false;
        let outcomes = if let Some(root) = options.queue_state {
            fs::create_dir_all(&root).map_err(|_| "Cannot create queue directory")?;
            scheduler
                .download_persistent(jobs, root, options.retry_failed, &cancel)
                .await
                .map_err(|_| "Queue journal error (manifest, lock or storage)")?
        } else {
            if options.retry_failed {
                return Err("--retry-failed requires --queue-state");
            }
            scheduler
                .download_all(jobs, &cancel)
                .await
                .into_iter()
                .map(QueueOutcome::Finished)
                .collect()
        };
        for (index, outcome) in outcomes.into_iter().enumerate() {
            print!("Task {}: ", index + 1);
            match outcome {
                QueueOutcome::Finished(Ok(report)) => print_report(report),
                QueueOutcome::Skipped(QueueStatus::Completed) => println!("Already completed"),
                QueueOutcome::Skipped(status) => {
                    eprintln!("Requires attention: {status:?}");
                    failed = true;
                }
                QueueOutcome::Finished(Err(error)) => {
                    eprintln!("Download failed: {error:?}");
                    failed = true;
                }
            }
        }
        if failed {
            return Err("Some batch downloads failed");
        }
    } else {
        if options.queue_state.is_some() || options.retry_failed {
            return Err("Queue options require --batch");
        }
        let job = parse_job(&args)?;
        match runtime.download(&job, &cancel).await {
            Ok(report) => print_report(report),
            Err(error) => {
                eprintln!("Download failed: {error:?}");
                return Err("Download failed");
            }
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
