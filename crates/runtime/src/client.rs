//! Typed synchronous SDK for a trusted, parent-owned Faylink executable.
//! Call from a dedicated thread, not an async executor or UI thread.
use crate::{
    control::{CONTROL_VERSION, LEGACY_CONTROL_VERSION, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES},
    inherited_control::{read_bounded, write_bounded},
};
use faylink_domain::{Priority, TaskId};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io::{self, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio},
};

#[derive(Debug)]
pub enum ClientError {
    Io(io::Error),
    Random,
    Protocol,
    Closed,
    Timeout,
    Remote(RemoteCode),
}

impl From<io::Error> for ClientError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RemoteCode {
    Unauthorized,
    InvalidFrame,
    UnsupportedVersion,
    InvalidId,
    Busy,
    ResolverUnavailable,
    SourceRejected,
    Closed,
    Capacity,
    Duplicate,
    NotFound,
    InvalidState,
    InvalidSource,
    InvalidConfig,
    BindingMismatch,
    Storage,
    ResponseTooLarge,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClientState {
    AwaitingSource,
    Queued,
    Running,
    Cancelling,
    Pausing,
    Paused,
    Completed,
    CompletedPreviously,
    NeedsReview,
    Cancelled,
    Failed,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClientPhase {
    Probing,
    Transferring,
    Verifying,
    RetryWaiting,
    OriginWaiting,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClientTransferMode {
    Ranged,
    Sequential,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientProgress {
    pub attempt: u32,
    pub phase: ClientPhase,
    pub mode: Option<ClientTransferMode>,
    pub bytes: u64,
    pub total: Option<u64>,
    pub durable_bytes: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireProgress {
    attempt: u32,
    phase: ClientPhase,
    mode: Option<ClientTransferMode>,
    bytes: String,
    total: Option<String>,
    durable_bytes: Option<String>,
}

fn parse_count(value: &str) -> Result<u64, ClientError> {
    if value.is_empty() || !value.bytes().all(|c| c.is_ascii_digit()) {
        return Err(ClientError::Protocol);
    }
    value.parse().map_err(|_| ClientError::Protocol)
}

impl TryFrom<WireProgress> for ClientProgress {
    type Error = ClientError;

    fn try_from(value: WireProgress) -> Result<Self, Self::Error> {
        let bytes = parse_count(&value.bytes)?;
        let total = value.total.as_deref().map(parse_count).transpose()?;
        let durable_bytes = value
            .durable_bytes
            .as_deref()
            .map(parse_count)
            .transpose()?;
        if value.attempt == 0 || durable_bytes.is_some_and(|durable| durable > bytes) {
            return Err(ClientError::Protocol);
        }
        Ok(Self {
            attempt: value.attempt,
            phase: value.phase,
            mode: value.mode,
            bytes,
            total,
            durable_bytes,
        })
    }
}

#[derive(Clone, Debug)]
pub struct ClientSnapshot {
    pub task: TaskId,
    pub priority: Priority,
    pub state: ClientState,
    pub bytes: Option<u64>,
    pub progress: Option<ClientProgress>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum WirePriority {
    Low,
    Normal,
    High,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireSnapshot {
    task: String,
    priority: WirePriority,
    state: ClientState,
    bytes: Option<String>,
    progress: Option<WireProgress>,
}

impl TryFrom<WireSnapshot> for ClientSnapshot {
    type Error = ClientError;

    fn try_from(value: WireSnapshot) -> Result<Self, Self::Error> {
        if value.task.len() != 32 || !value.task.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(ClientError::Protocol);
        }
        let task = u128::from_str_radix(&value.task, 16).map_err(|_| ClientError::Protocol)?;
        let bytes = value
            .bytes
            .map(|s| s.parse::<u64>())
            .transpose()
            .map_err(|_| ClientError::Protocol)?;
        if (value.state == ClientState::Completed) != bytes.is_some() {
            return Err(ClientError::Protocol);
        }
        Ok(Self {
            task: TaskId::new(task).map_err(|_| ClientError::Protocol)?,
            priority: match value.priority {
                WirePriority::Low => Priority::Low,
                WirePriority::Normal => Priority::Normal,
                WirePriority::High => Priority::High,
            },
            state: value.state,
            bytes,
            progress: value.progress.map(ClientProgress::try_from).transpose()?,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    version: u16,
    request_id: Option<u32>,
    status: String,
    tasks: Option<Vec<WireSnapshot>>,
    code: Option<RemoteCode>,
}

pub(crate) fn build_request(
    token: &[u8; 32],
    version: u16,
    id: u32,
    command: Value,
) -> Result<Vec<u8>, ClientError> {
    let token: String = token.iter().map(|b| format!("{b:02x}")).collect();
    serde_json::to_vec(&json!({
        "version": version, "request_id": id, "token": token, "command": command
    }))
    .map_err(|_| ClientError::Protocol)
}

pub(crate) fn decode_response(
    frame: &[u8],
    version: u16,
    id: u32,
) -> Result<Vec<ClientSnapshot>, ClientError> {
    let response: Response = serde_json::from_slice(frame).map_err(|_| ClientError::Protocol)?;
    if response.request_id != Some(id) {
        return Err(ClientError::Protocol);
    }
    // A v1 engine answers a v2 list probe with its own version and an
    // explicit unsupported-version error. No mutations precede negotiation.
    if response.version != version
        && !(version == CONTROL_VERSION
            && response.version == LEGACY_CONTROL_VERSION
            && response.status == "error"
            && response.tasks.is_none()
            && response.code == Some(RemoteCode::UnsupportedVersion))
    {
        return Err(ClientError::Protocol);
    }
    match (response.status.as_str(), response.tasks, response.code) {
        ("ok", Some(tasks), None) => {
            let tasks = tasks
                .into_iter()
                .map(ClientSnapshot::try_from)
                .collect::<Result<Vec<_>, _>>()?;
            if version == LEGACY_CONTROL_VERSION
                && tasks
                    .iter()
                    .any(|task| matches!(task.state, ClientState::Pausing | ClientState::Paused))
            {
                return Err(ClientError::Protocol);
            }
            Ok(tasks)
        }
        ("error", None, Some(code)) => Err(ClientError::Remote(code)),
        _ => Err(ClientError::Protocol),
    }
}

pub(crate) fn random_token() -> Result<[u8; 32], ClientError> {
    let mut token = [0; 32];
    getrandom::fill(&mut token).map_err(|_| ClientError::Random)?;
    if token == [0; 32] {
        return Err(ClientError::Random);
    }
    Ok(token)
}

pub(crate) fn process_command(
    executable: &Path,
    manifest: &Path,
    queue_state: Option<&Path>,
    max_tasks: usize,
) -> Result<Command, ClientError> {
    if max_tasks == 0
        || manifest.to_str().is_none()
        || queue_state.is_some_and(|p| p.to_str().is_none())
    {
        return Err(ClientError::Protocol);
    }
    let mut command = Command::new(executable);
    command.arg("--max-tasks").arg(max_tasks.to_string());
    if let Some(path) = queue_state {
        command.arg("--queue-state").arg(path);
    }
    command
        .arg("--control-stdio")
        .arg(manifest)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    Ok(command)
}

/// The executable and manifest must be trusted by the local caller. The
/// capability is generated by the OS and sent only through inherited stdin.
/// Requests are sequential and blocking; no per-call deadline is provided.
pub struct ProcessClient {
    child: Child,
    input: Option<ChildStdin>,
    output: ChildStdout,
    token: [u8; 32],
    next_id: u32,
    version: u16,
}

impl ProcessClient {
    pub fn spawn(
        executable: &Path,
        manifest: &Path,
        queue_state: Option<&Path>,
        max_tasks: usize,
    ) -> Result<Self, ClientError> {
        let token = random_token()?;
        let mut child = process_command(executable, manifest, queue_state, max_tasks)?.spawn()?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ClientError::Protocol);
        };
        let mut client = Self {
            child,
            input: Some(input),
            output,
            token,
            next_id: 1,
            version: CONTROL_VERSION,
        };
        let input = client.input.as_mut().ok_or(ClientError::Closed)?;
        input.write_all(&token)?;
        input.flush()?;
        // Verify that the child accepted its manifest and opened the queue.
        match client.list() {
            Err(ClientError::Remote(RemoteCode::UnsupportedVersion)) => {
                client.version = LEGACY_CONTROL_VERSION;
                client.list()?;
            }
            result => {
                result?;
            }
        }
        Ok(client)
    }

    fn request(&mut self, command: Value) -> Result<Vec<ClientSnapshot>, ClientError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(ClientError::Closed)?;
        let data = build_request(&self.token, self.version, id, command)?;
        let input = self.input.as_mut().ok_or(ClientError::Closed)?;
        let result = (|| {
            write_bounded(input, &data, MAX_REQUEST_BYTES)?;
            let frame =
                read_bounded(&mut self.output, MAX_RESPONSE_BYTES)?.ok_or(ClientError::Closed)?;
            decode_response(&frame, self.version, id)
        })();
        if result
            .as_ref()
            .is_err_and(|e| !matches!(e, ClientError::Remote(_)))
        {
            // A corrupted or truncated session cannot safely be reused.
            self.input.take();
            let _ = self.child.kill();
        }
        result
    }

    fn task(&mut self, op: &str, task: TaskId) -> Result<Vec<ClientSnapshot>, ClientError> {
        self.request(json!({"op": op, "task": format!("{:032x}", task.get())}))
    }

    pub fn list(&mut self) -> Result<Vec<ClientSnapshot>, ClientError> {
        self.request(json!({"op": "list"}))
    }

    pub fn submit(&mut self, task: TaskId) -> Result<Vec<ClientSnapshot>, ClientError> {
        self.task("submit", task)
    }

    pub fn status(&mut self, task: TaskId) -> Result<Vec<ClientSnapshot>, ClientError> {
        self.task("status", task)
    }

    pub fn protocol_version(&self) -> u16 {
        self.version
    }

    pub fn pause(&mut self, task: TaskId) -> Result<Vec<ClientSnapshot>, ClientError> {
        if self.version != CONTROL_VERSION {
            return Err(ClientError::Remote(RemoteCode::UnsupportedVersion));
        }
        self.task("pause", task)
    }

    pub fn resume(&mut self, task: TaskId) -> Result<Vec<ClientSnapshot>, ClientError> {
        if self.version != CONTROL_VERSION {
            return Err(ClientError::Remote(RemoteCode::UnsupportedVersion));
        }
        self.task("resume", task)
    }

    pub fn progress(&mut self, task: TaskId) -> Result<Vec<ClientSnapshot>, ClientError> {
        if self.version != CONTROL_VERSION {
            return Err(ClientError::Remote(RemoteCode::UnsupportedVersion));
        }
        self.task("progress", task)
    }

    pub fn cancel(&mut self, task: TaskId) -> Result<Vec<ClientSnapshot>, ClientError> {
        self.task("cancel", task)
    }

    pub fn forget(&mut self, task: TaskId) -> Result<Vec<ClientSnapshot>, ClientError> {
        self.task("forget", task)
    }

    pub fn reprioritize(
        &mut self,
        task: TaskId,
        priority: Priority,
    ) -> Result<Vec<ClientSnapshot>, ClientError> {
        let priority = match priority {
            Priority::Low => "low",
            Priority::Normal => "normal",
            Priority::High => "high",
        };
        self.request(
            json!({"op": "reprioritize", "task": format!("{:032x}", task.get()), "priority": priority}),
        )
    }

    /// Close stdin and wait for orderly service shutdown.
    pub fn shutdown(mut self) -> Result<ExitStatus, ClientError> {
        self.input.take();
        Ok(self.child.wait()?)
    }
}

impl Drop for ProcessClient {
    fn drop(&mut self) {
        self.input.take();
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(progress: Option<Value>) -> Vec<u8> {
        let mut row = json!({
            "task": format!("{:032x}", 1),
            "priority": "normal",
            "state": "running",
            "bytes": null
        });
        if let Some(progress) = progress {
            row["progress"] = progress;
        }
        serde_json::to_vec(&json!({
            "version": CONTROL_VERSION,
            "request_id": 1,
            "status": "ok",
            "tasks": [row]
        }))
        .unwrap()
    }

    fn observation(bytes: &str, durable: Value) -> Value {
        json!({
            "attempt": 1,
            "phase": "transferring",
            "mode": "ranged",
            "bytes": bytes,
            "total": null,
            "durable_bytes": durable
        })
    }

    #[test]
    fn progress_accepts_legacy_and_unknown_totals() {
        let legacy = decode_response(&response(None), CONTROL_VERSION, 1).unwrap();
        assert!(legacy[0].progress.is_none());
        let current = response(Some(observation("42", json!("32"))));
        let progress = decode_response(&current, CONTROL_VERSION, 1).unwrap()[0]
            .progress
            .unwrap();
        assert_eq!(progress.bytes, 42);
        assert_eq!(progress.durable_bytes, Some(32));
        assert_eq!(progress.total, None);
    }

    #[test]
    fn progress_rejects_malformed_or_inconsistent_counts() {
        for invalid in [
            observation("10", json!("11")),
            observation("18446744073709551616", Value::Null),
            observation("+1", Value::Null),
        ] {
            assert!(matches!(
                decode_response(&response(Some(invalid)), CONTROL_VERSION, 1),
                Err(ClientError::Protocol)
            ));
        }
    }
}
