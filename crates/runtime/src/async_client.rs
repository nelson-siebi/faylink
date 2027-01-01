//! Async supervision of the private child process. One bounded I/O worker
//! owns the pipes; the supervisor retains the child handle for cancellation.
use crate::{
    client::{
        build_request, decode_response, process_command, random_token, ClientError, ClientSnapshot,
        RemoteCode,
    },
    control::{CONTROL_VERSION, LEGACY_CONTROL_VERSION, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES},
    inherited_control::{read_bounded, write_bounded},
};
use faylink_domain::{Priority, TaskId};
use serde_json::{json, Value};
use std::{
    io::Write,
    path::Path,
    process::{Child, ExitStatus},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};

#[derive(Clone, Copy, Debug)]
pub struct ProcessDeadlines {
    operation: Duration,
    shutdown: Duration,
}

impl ProcessDeadlines {
    pub fn new(operation: Duration, shutdown: Duration) -> Option<Self> {
        let valid = |d: Duration| !d.is_zero() && d <= Duration::from_secs(300);
        if valid(operation) && valid(shutdown) {
            Some(Self {
                operation,
                shutdown,
            })
        } else {
            None
        }
    }
}

impl Default for ProcessDeadlines {
    fn default() -> Self {
        Self::new(Duration::from_secs(15), Duration::from_secs(30)).unwrap()
    }
}

pub type ClientReply = Result<Vec<ClientSnapshot>, ClientError>;

struct Work {
    id: u32,
    version: u16,
    command: Value,
    reply: oneshot::Sender<ClientReply>,
}

pub struct AsyncProcessClient {
    child: Option<Child>,
    sender: Option<mpsc::Sender<Work>>,
    next_id: u32,
    version: u16,
    deadlines: ProcessDeadlines,
}

impl AsyncProcessClient {
    /// The binary, manifest and queue directory must be trusted local inputs.
    pub async fn spawn(
        executable: &Path,
        manifest: &Path,
        queue_state: Option<&Path>,
        max_tasks: usize,
        deadlines: ProcessDeadlines,
    ) -> Result<Self, ClientError> {
        let token = random_token()?;
        let child = process_command(executable, manifest, queue_state, max_tasks)?.spawn()?;
        Self::start(child, token, deadlines).await
    }

    async fn start(
        child: Child,
        token: [u8; 32],
        deadlines: ProcessDeadlines,
    ) -> Result<Self, ClientError> {
        let mut client = Self {
            child: Some(child),
            sender: None,
            next_id: 1,
            version: CONTROL_VERSION,
            deadlines,
        };
        let child = client.child.as_mut().ok_or(ClientError::Closed)?;
        let (Some(mut input), Some(mut output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(ClientError::Protocol);
        };
        let (sender, mut receiver) = mpsc::channel::<Work>(1);
        // No Tokio worker is occupied by a blocking pipe read. The child
        // belongs to the supervisor, so a deadline can interrupt that read.
        std::thread::Builder::new()
            .name("faylink-control-io".into())
            .spawn(move || {
                if input
                    .write_all(&token)
                    .and_then(|()| input.flush())
                    .is_err()
                {
                    return;
                }
                while let Some(work) = receiver.blocking_recv() {
                    let result = (|| {
                        let data = build_request(&token, work.version, work.id, work.command)?;
                        write_bounded(&mut input, &data, MAX_REQUEST_BYTES)?;
                        let frame = read_bounded(&mut output, MAX_RESPONSE_BYTES)?
                            .ok_or(ClientError::Closed)?;
                        decode_response(&frame, work.version, work.id)
                    })();
                    let fatal = result
                        .as_ref()
                        .is_err_and(|e| !matches!(e, ClientError::Remote(_)));
                    if work.reply.send(result).is_err() || fatal {
                        break;
                    }
                }
            })?;
        client.sender = Some(sender);
        match client.list().await {
            Err(ClientError::Remote(RemoteCode::UnsupportedVersion)) => {
                client.version = LEGACY_CONTROL_VERSION;
                client.list().await?;
            }
            result => {
                result?;
            }
        }
        Ok(client)
    }

    fn abort(&mut self) {
        self.sender.take();
        if let Some(mut child) = self.child.take() {
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = child.kill();
                // Reaping can block; keep it off the async executor.
                let _ = std::thread::Builder::new()
                    .name("faylink-control-reap".into())
                    .spawn(move || {
                        let _ = child.wait();
                    });
            }
        }
    }

    async fn request(&mut self, command: Value) -> ClientReply {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(ClientError::Closed)?;
        let sender = self.sender.as_ref().ok_or(ClientError::Closed)?.clone();
        let limit = self.deadlines.operation;
        let version = self.version;
        let (reply, result) = oneshot::channel();
        let mut pending = Pending {
            client: self,
            finished: false,
        };
        let response = tokio::time::timeout(limit, async {
            sender
                .send(Work {
                    id,
                    version,
                    command,
                    reply,
                })
                .await
                .map_err(|_| ClientError::Closed)?;
            result.await.map_err(|_| ClientError::Closed)?
        })
        .await
        .unwrap_or(Err(ClientError::Timeout));
        // A timeout, protocol/I/O failure or cancelled future invalidates the
        // session; a structured remote error leaves the session usable.
        pending.finished = response.is_ok() || matches!(&response, Err(ClientError::Remote(_)));
        response
    }

    async fn task(&mut self, op: &str, task: TaskId) -> ClientReply {
        self.request(json!({"op": op, "task": format!("{:032x}", task.get())}))
            .await
    }

    pub async fn list(&mut self) -> ClientReply {
        self.request(json!({"op": "list"})).await
    }

    pub async fn submit(&mut self, task: TaskId) -> ClientReply {
        self.task("submit", task).await
    }

    pub async fn submit_session(&mut self, task: TaskId, source: String) -> ClientReply {
        self.session("submit_session", task, source).await
    }

    pub async fn resume_session(&mut self, task: TaskId, source: String) -> ClientReply {
        self.session("resume_session", task, source).await
    }

    async fn session(&mut self, op: &str, task: TaskId, source: String) -> ClientReply {
        if self.version != CONTROL_VERSION {
            return Err(ClientError::Remote(RemoteCode::UnsupportedVersion));
        }
        self.request(json!({"op":op,"task":format!("{:032x}",task.get()),"source":source}))
            .await
    }

    pub async fn status(&mut self, task: TaskId) -> ClientReply {
        self.task("status", task).await
    }

    pub fn protocol_version(&self) -> u16 {
        self.version
    }

    pub async fn pause(&mut self, task: TaskId) -> ClientReply {
        if self.version != CONTROL_VERSION {
            return Err(ClientError::Remote(RemoteCode::UnsupportedVersion));
        }
        self.task("pause", task).await
    }

    pub async fn resume(&mut self, task: TaskId) -> ClientReply {
        if self.version != CONTROL_VERSION {
            return Err(ClientError::Remote(RemoteCode::UnsupportedVersion));
        }
        self.task("resume", task).await
    }

    pub async fn progress(&mut self, task: TaskId) -> ClientReply {
        if self.version != CONTROL_VERSION {
            return Err(ClientError::Remote(RemoteCode::UnsupportedVersion));
        }
        self.task("progress", task).await
    }

    pub async fn cancel(&mut self, task: TaskId) -> ClientReply {
        self.task("cancel", task).await
    }

    pub async fn forget(&mut self, task: TaskId) -> ClientReply {
        self.task("forget", task).await
    }

    pub async fn reprioritize(&mut self, task: TaskId, priority: Priority) -> ClientReply {
        let priority = match priority {
            Priority::Low => "low",
            Priority::Normal => "normal",
            Priority::High => "high",
        };
        self.request(
            json!({"op":"reprioritize","task":format!("{:032x}", task.get()),"priority":priority}),
        )
        .await
    }

    /// Close the pipes and wait for an orderly shutdown with a deadline.
    pub async fn shutdown(mut self) -> Result<ExitStatus, ClientError> {
        self.sender.take();
        let limit = self.deadlines.shutdown;
        tokio::time::timeout(limit, async {
            loop {
                let child = self.child.as_mut().ok_or(ClientError::Closed)?;
                if let Some(status) = child.try_wait()? {
                    self.child.take();
                    return Ok(status);
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or(Err(ClientError::Timeout))
    }
}

// Cancellation after a request has started is ambiguous: do not reuse the
// connection or replay a mutation. Reopen persistent state and reconcile.
struct Pending<'a> {
    client: &'a mut AsyncProcessClient,
    finished: bool,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.client.abort();
        }
    }
}

impl Drop for AsyncProcessClient {
    fn drop(&mut self) {
        self.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    fn fake(script: &str) -> Child {
        Command::new("python")
            .args(["-c", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    #[tokio::test]
    async fn startup_timeout_kills_unresponsive_child() {
        let deadlines =
            ProcessDeadlines::new(Duration::from_millis(100), Duration::from_secs(2)).unwrap();
        let child = fake("import time; time.sleep(60)");
        let result = AsyncProcessClient::start(child, [1; 32], deadlines).await;
        assert!(matches!(result, Err(ClientError::Timeout)));
    }

    #[tokio::test]
    async fn cancelled_request_invalidates_session() {
        let script = r#"
import sys, struct, json, time
r, w = sys.stdin.buffer, sys.stdout.buffer
r.read(32)
n = struct.unpack('>I', r.read(4))[0]
q = json.loads(r.read(n))
a = json.dumps(dict(version=q['version'],request_id=q['request_id'],status='ok',tasks=[])).encode()
w.write(struct.pack('>I',len(a))+a)
w.flush()
time.sleep(60)
"#;
        let deadlines =
            ProcessDeadlines::new(Duration::from_secs(5), Duration::from_secs(2)).unwrap();
        let mut client = AsyncProcessClient::start(fake(script), [1; 32], deadlines)
            .await
            .unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(100), client.list())
                .await
                .is_err()
        );
        assert!(matches!(client.list().await, Err(ClientError::Closed)));
    }
    #[tokio::test]
    async fn v1_fallback_disables_new_operations() {
        let script = r#"
import sys, struct, json
r, w = sys.stdin.buffer, sys.stdout.buffer
r.read(32)
while True:
    header = r.read(4)
    if not header:
        break
    n = struct.unpack('>I', header)[0]
    q = json.loads(r.read(n))
    if q['version'] == 2:
        a = dict(version=1,request_id=q['request_id'],status='error',code='unsupported_version')
    else:
        a = dict(version=1,request_id=q['request_id'],status='ok',tasks=[])
    a = json.dumps(a).encode()
    w.write(struct.pack('>I',len(a))+a)
    w.flush()
"#;
        let mut client =
            AsyncProcessClient::start(fake(script), [1; 32], ProcessDeadlines::default())
                .await
                .unwrap();
        assert_eq!(client.protocol_version(), 1);
        assert!(matches!(
            client.pause(TaskId::new(1).unwrap()).await,
            Err(ClientError::Remote(RemoteCode::UnsupportedVersion))
        ));
        assert!(client.list().await.unwrap().is_empty());
        assert!(client.shutdown().await.unwrap().success());
    }
}
