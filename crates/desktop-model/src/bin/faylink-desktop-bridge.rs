//! Local presentation bridge. The parent owns private stdin/stdout pipes;
//! never expose this command surface through a network listener.
use faylink_desktop_model::{QueueFilter, QueueModel};
use faylink_domain::{Priority, TaskId};
use faylink_runtime::{
    async_client::{AsyncProcessClient, ProcessDeadlines},
    client::ClientError,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    env,
    io::{self, BufRead, Read, Write},
    path::Path,
    time::Instant,
};

const MAX_COMMAND: u64 = 16 * 1024;
const MAX_RESPONSE: usize = 1024 * 1024;
const PROGRESS_POLL_BUDGET: usize = 16;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    Refresh { task: Option<String> },
    Submit { task: String },
    SubmitSession { task: String, source: String },
    ResumeSession { task: String, source: String },
    Pause { task: String },
    Resume { task: String },
    Cancel { task: String },
    Forget { task: String },
    Reprioritize { task: String, priority: String },
    Shutdown,
}

fn id(value: &str) -> Result<TaskId, &'static str> {
    if value.is_empty() || value.len() > 32 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid_task_id");
    }
    TaskId::new(u128::from_str_radix(value, 16).map_err(|_| "invalid_task_id")?)
        .map_err(|_| "invalid_task_id")
}

fn key(task: TaskId) -> String {
    format!("{:032x}", task.get())
}

fn error(value: ClientError) -> String {
    match value {
        ClientError::Remote(code) => format!("{code:?}"),
        ClientError::Timeout => "timeout".into(),
        ClientError::Closed => "closed".into(),
        ClientError::Protocol => "protocol".into(),
        ClientError::Io(_) => "io".into(),
        ClientError::Random => "random".into(),
    }
}

async fn refresh(
    client: &mut AsyncProcessClient,
    model: &mut QueueModel,
    selected: Option<TaskId>,
) -> Result<(), String> {
    let rows = client.list().await.map_err(error)?;
    model
        .reconcile(rows)
        .map_err(|_| "invalid_queue".to_owned())?;
    model.select(selected);
    if client.protocol_version() == 2 {
        for task in model.poll_targets(selected, PROGRESS_POLL_BUDGET) {
            let mut rows = client.progress(task).await.map_err(error)?;
            if rows.len() != 1 || !model.update_progress(task, rows.remove(0)) {
                model.disconnected();
                return Err("invalid_progress".into());
            }
        }
    }
    Ok(())
}

fn view(model: &mut QueueModel, version: u16, failure: Option<String>) -> Value {
    let now = Instant::now();
    let rows: Vec<_> = model
        .rows(QueueFilter::All)
        .into_iter()
        .map(|row| {
            let actions = model.actions(row.task);
            let progress = row.progress.map(|p| {
                json!({
                    "attempt":p.attempt,"phase":format!("{:?}",p.phase),
                    "mode":p.mode.map(|m| format!("{m:?}")),
                    "bytes":p.bytes.to_string(),
                    "total":p.total.map(|n|n.to_string()),
                    "durable_bytes":p.durable_bytes.map(|n|n.to_string())
                })
            });
            let metrics = row
                .progress
                .and_then(|_| model.transfer_metrics(row.task, now))
                .map(|m| {
                    json!({
                        "bytes_per_second":m.bytes_per_second.to_string(),
                        "remaining_seconds":m.remaining_seconds.map(|n|n.to_string())
                    })
                });
            json!({
                "task":key(row.task),"state":format!("{:?}",row.state),
                "priority":format!("{:?}",row.priority),
                "bytes":row.bytes.map(|n|n.to_string()),"progress":progress,"metrics":metrics,
                "actions":{"pause":actions.pause,"resume":actions.resume,"cancel":actions.cancel,
                            "forget":actions.forget,"reprioritize":actions.reprioritize,
                            "attach_source":actions.attach_source}
            })
        })
        .collect();
    let (notices, dropped) = model.take_notices();
    let notices: Vec<_> = notices
        .into_iter()
        .map(|n| {
            json!({
                "task":key(n.task),"kind":format!("{:?}",n.kind)
            })
        })
        .collect();
    json!({
        "ok":failure.is_none(),"error":failure,"fresh":model.is_fresh(),
        "protocol":version,"rows":rows,"notices":notices,"dropped":dropped
    })
}

async fn mutate(
    client: &mut AsyncProcessClient,
    model: &QueueModel,
    command: Command,
) -> Result<TaskId, String> {
    if !model.is_fresh() {
        return Err("stale_queue".into());
    }
    let task = match &command {
        Command::Submit { task }
        | Command::SubmitSession { task, .. }
        | Command::ResumeSession { task, .. }
        | Command::Pause { task }
        | Command::Resume { task }
        | Command::Cancel { task }
        | Command::Forget { task }
        | Command::Reprioritize { task, .. } => id(task).map_err(str::to_owned)?,
        _ => return Err("invalid_operation".into()),
    };
    let action = model.actions(task);
    let result = match command {
        Command::Submit { .. } => client.submit(task).await,
        Command::SubmitSession { source, .. } => client.submit_session(task, source).await,
        Command::ResumeSession { source, .. } if action.resume => {
            client.resume_session(task, source).await
        }
        Command::Pause { .. } if action.pause => client.pause(task).await,
        Command::Resume { .. } if action.resume => client.resume(task).await,
        Command::Cancel { .. } if action.cancel => client.cancel(task).await,
        Command::Forget { .. } if action.forget => client.forget(task).await,
        Command::Reprioritize { priority, .. } if action.reprioritize => {
            let priority = match priority.as_str() {
                "low" => Priority::Low,
                "normal" => Priority::Normal,
                "high" => Priority::High,
                _ => return Err("invalid_priority".into()),
            };
            client.reprioritize(task, priority).await
        }
        _ => return Err("action_unavailable".into()),
    };
    result.map_err(error)?;
    Ok(task)
}

fn output(writer: &mut impl Write, value: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    if bytes.len() > MAX_RESPONSE {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    writer.write_all(&bytes)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

async fn run() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.len() != 3 && args.len() != 4 {
        return Err("usage: faylink-desktop-bridge ENGINE MANIFEST QUEUE_STATE [MAX_TASKS]".into());
    }
    let max_tasks = args
        .get(3)
        .map(|v| v.parse::<usize>())
        .transpose()
        .map_err(|_| "invalid_task_limit".to_owned())?
        .unwrap_or(4);
    let mut client = AsyncProcessClient::spawn(
        Path::new(&args[0]),
        Path::new(&args[1]),
        Some(Path::new(&args[2])),
        max_tasks,
        ProcessDeadlines::default(),
    )
    .await
    .map_err(error)?;
    let mut model = QueueModel::default();
    let version = client.protocol_version();
    model.set_protocol_version(version);
    let mut input = io::stdin().lock();
    let mut writer = io::stdout().lock();
    loop {
        let mut line = Vec::new();
        let count = (&mut input)
            .take(MAX_COMMAND + 1)
            .read_until(b'\n', &mut line)
            .map_err(|_| "input".to_owned())?;
        if count == 0 {
            break;
        }
        if count as u64 > MAX_COMMAND || line.last() != Some(&b'\n') {
            return Err("oversized_command".into());
        }
        let command: Command = match serde_json::from_slice(&line) {
            Ok(command) => command,
            Err(_) => {
                output(
                    &mut writer,
                    &view(&mut model, version, Some("invalid_command".into())),
                )
                .map_err(|_| "output".to_owned())?;
                continue;
            }
        };
        if matches!(command, Command::Shutdown) {
            break;
        }
        let result = match command {
            Command::Refresh { task } => match task.as_deref().map(id).transpose() {
                Ok(selected) => refresh(&mut client, &mut model, selected).await,
                Err(reason) => Err(reason.to_owned()),
            },
            command => match mutate(&mut client, &model, command).await {
                Ok(task) => refresh(&mut client, &mut model, Some(task)).await,
                Err(reason) => {
                    // Reconcile after any rejected or ambiguous mutation;
                    // never assume that an error rolled the operation back.
                    let _ = refresh(&mut client, &mut model, None).await;
                    Err(reason)
                }
            },
        };
        if result.is_err() {
            model.disconnected();
        }
        output(&mut writer, &view(&mut model, version, result.err()))
            .map_err(|_| "output".to_owned())?;
    }
    let status = client.shutdown().await.map_err(error)?;
    if !status.success() {
        return Err("child_exit".into());
    }
    Ok(())
}

#[tokio::main]
async fn main() {
    if let Err(reason) = run().await {
        eprintln!("{reason}");
        std::process::exit(1);
    }
}
