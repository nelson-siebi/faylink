use faylink_config::NetworkConfig;
use faylink_contracts::{Cancellation, SourceRef};
use faylink_domain::{Priority, ResourceId, TaskId, TaskSpec};
use faylink_protocol_http::{HttpAdapter, HttpPolicy};
use faylink_runtime::{DownloadJob, Runtime};
use std::{env, fs, path::PathBuf, process::ExitCode, sync::Arc};

const USAGE: &str =
    "Usage: faylink <task-id-hex> <url> <destination> <workspace> [expected-sha256]\n\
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
    if !(4..=5).contains(&args.len()) {
        return Err(USAGE);
    }
    let id = u128::from_str_radix(&args[0], 16).map_err(|_| "Invalid task ID")?;
    let task = TaskId::new(id).map_err(|_| "Invalid task ID")?;
    let resource = ResourceId::new(id).map_err(|_| "Invalid task ID")?;
    let expected_sha256 = match args.get(4) {
        Some(value) => Some(digest(value).ok_or("Invalid SHA-256")?),
        None => None,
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
            priority: Priority::Normal,
            expected_sha256,
        },
        source: Arc::new(SourceRef::new(args[1].clone()).map_err(|_| "Invalid source")?),
        workspace,
        destination: absolute(&args[2]),
    })
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.len() == 1 && matches!(args[0].as_str(), "--help" | "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let job = match parse_job(&args) {
        Ok(job) => job,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };
    let adapter = match HttpAdapter::new(HttpPolicy::default()) {
        Ok(adapter) => adapter,
        Err(error) => {
            eprintln!("HTTP initialization failed: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut runtime = Runtime::new(Arc::new(adapter), NetworkConfig::default());
    match runtime.download(&job, &Cancellation::default()).await {
        Ok(report) => {
            print!(
                "Completed: {:?}, {} bytes, {} resumed, SHA-256 ",
                report.mode, report.bytes, report.resumed_bytes
            );
            for byte in report.sha256 {
                print!("{byte:02x}");
            }
            println!();
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Download failed: {error:?}");
            ExitCode::FAILURE
        }
    }
}
