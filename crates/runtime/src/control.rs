//! Transport-independent authenticated local control protocol, version 1.
//! No listening socket; caller supplies a trusted resolver and local transport.
use crate::{
    DownloadJob, ProgressEvent, ProgressPhase, ServiceError, ServiceHandle, ServiceSnapshot,
    ServiceState, TransferMode,
};
use faylink_contracts::PortFuture;
use faylink_domain::{Priority, TaskId};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;

pub const LEGACY_CONTROL_VERSION: u16 = 1;
pub const CONTROL_VERSION: u16 = 2;
pub const MAX_REQUEST_BYTES: usize = 16 * 1024;
pub const MAX_RESPONSE_BYTES: usize = 256 * 1024;

/// Resolve only explicitly authorized task identifiers to trusted local jobs.
/// Never accept a destination path from the wire. Session URLs require a
/// separate explicit resolver authorization, disabled by default.
pub trait JobResolver: Send + Sync {
    fn resolve(&self, task: TaskId) -> PortFuture<'_, DownloadJob>;

    /// Optional, explicit session-source binding. Default resolvers cannot
    /// accept a URL from the wire; only a trusted authorization catalog can.
    fn resolve_session(&self, _task: TaskId, _source: String) -> PortFuture<'_, DownloadJob> {
        Box::pin(async { Err(faylink_domain::DownloadError::SourceUnavailable) })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u16,
    request_id: u32,
    token: String,
    command: Operation,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Operation {
    List,
    Submit {
        task: String,
    },
    SubmitSession {
        task: String,
        source: String,
    },
    ResumeSession {
        task: String,
        source: String,
    },
    Status {
        task: String,
    },
    Progress {
        task: String,
    },
    Cancel {
        task: String,
    },
    Pause {
        task: String,
    },
    Resume {
        task: String,
    },
    Reprioritize {
        task: String,
        priority: WirePriority,
    },
    Forget {
        task: String,
    },
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum WirePriority {
    Low,
    Normal,
    High,
}

impl From<WirePriority> for Priority {
    fn from(value: WirePriority) -> Self {
        match value {
            WirePriority::Low => Self::Low,
            WirePriority::Normal => Self::Normal,
            WirePriority::High => Self::High,
        }
    }
}

impl From<Priority> for WirePriority {
    fn from(value: Priority) -> Self {
        match value {
            Priority::Low => Self::Low,
            Priority::Normal => Self::Normal,
            Priority::High => Self::High,
        }
    }
}

#[derive(Serialize)]
struct ProgressView {
    attempt: u32,
    phase: &'static str,
    mode: Option<&'static str>,
    bytes: String,
    total: Option<String>,
    durable_bytes: Option<String>,
}

impl From<ProgressEvent> for ProgressView {
    fn from(value: ProgressEvent) -> Self {
        Self {
            attempt: value.attempt,
            phase: match value.phase {
                ProgressPhase::Probing => "probing",
                ProgressPhase::Transferring => "transferring",
                ProgressPhase::Verifying => "verifying",
                ProgressPhase::RetryWaiting => "retry_waiting",
                ProgressPhase::OriginWaiting => "origin_waiting",
                ProgressPhase::Completed => "completed",
                ProgressPhase::Failed => "failed",
                ProgressPhase::Cancelled => "cancelled",
            },
            mode: value.mode.map(|mode| match mode {
                TransferMode::Ranged => "ranged",
                TransferMode::Sequential => "sequential",
            }),
            bytes: value.bytes.to_string(),
            total: value.total.map(|bytes| bytes.to_string()),
            durable_bytes: value.durable_bytes.map(|bytes| bytes.to_string()),
        }
    }
}

#[derive(Serialize)]
struct TaskView {
    task: String,
    priority: WirePriority,
    state: &'static str,
    bytes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    progress: Option<ProgressView>,
}

impl TaskView {
    fn from_snapshot(snapshot: ServiceSnapshot, version: u16) -> Result<Self, Code> {
        let (state, bytes) = match snapshot.state {
            ServiceState::AwaitingSource => ("awaiting_source", None),
            ServiceState::Queued => ("queued", None),
            ServiceState::Running => ("running", None),
            ServiceState::Cancelling => ("cancelling", None),
            ServiceState::Pausing if version == CONTROL_VERSION => ("pausing", None),
            ServiceState::Paused if version == CONTROL_VERSION => ("paused", None),
            ServiceState::Pausing | ServiceState::Paused => return Err(Code::UnsupportedVersion),
            ServiceState::Completed(report) => ("completed", Some(report.bytes.to_string())),
            ServiceState::CompletedPreviously => ("completed_previously", None),
            ServiceState::NeedsReview => ("needs_review", None),
            ServiceState::Cancelled => ("cancelled", None),
            ServiceState::Failed => ("failed", None),
        };
        Ok(Self {
            task: format!("{:032x}", snapshot.task.get()),
            priority: snapshot.priority.into(),
            state,
            bytes,
            progress: None,
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Code {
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

impl From<ServiceError> for Code {
    fn from(error: ServiceError) -> Self {
        match error {
            ServiceError::Closed => Self::Closed,
            ServiceError::Capacity => Self::Capacity,
            ServiceError::Duplicate => Self::Duplicate,
            ServiceError::NotFound => Self::NotFound,
            ServiceError::InvalidState => Self::InvalidState,
            ServiceError::InvalidSource => Self::InvalidSource,
            ServiceError::InvalidConfig => Self::InvalidConfig,
            ServiceError::BindingMismatch => Self::BindingMismatch,
            ServiceError::Storage => Self::Storage,
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Body {
    Ok { tasks: Vec<TaskView> },
    Error { code: Code },
}

#[derive(Serialize)]
struct Response {
    version: u16,
    request_id: Option<u32>,
    #[serde(flatten)]
    body: Body,
}

fn encode(version: u16, request_id: Option<u32>, body: Body) -> Vec<u8> {
    let output = serde_json::to_vec(&Response {
        version,
        request_id,
        body,
    })
    .expect("fixed response schema");
    if output.len() <= MAX_RESPONSE_BYTES {
        return output;
    }
    serde_json::to_vec(&Response {
        version,
        request_id,
        body: Body::Error {
            code: Code::ResponseTooLarge,
        },
    })
    .expect("fixed error schema")
}

fn task_id(value: &str) -> Result<TaskId, Code> {
    if value.len() != 32 || !value.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(Code::InvalidId);
    }
    let id = u128::from_str_radix(value, 16).map_err(|_| Code::InvalidId)?;
    TaskId::new(id).map_err(|_| Code::InvalidId)
}

fn token_bytes(value: &str) -> Option<[u8; 32]> {
    if value.len() != 64 || !value.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let mut result = [0; 32];
    for (i, byte) in result.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(result)
}

pub struct LocalControl {
    service: ServiceHandle,
    resolver: Option<Arc<dyn JobResolver>>,
    token: [u8; 32],
    in_flight: Semaphore,
}

impl LocalControl {
    /// Supply a fresh cryptographically random capability from the OS at
    /// composition time. The token grants full control of this service.
    pub fn new(
        service: ServiceHandle,
        resolver: Option<Arc<dyn JobResolver>>,
        token: [u8; 32],
        max_in_flight: usize,
    ) -> Option<Self> {
        if token == [0; 32] || !(1..=64).contains(&max_in_flight) {
            return None;
        }
        Some(Self {
            service,
            resolver,
            token,
            in_flight: Semaphore::new(max_in_flight),
        })
    }

    /// One complete JSON frame. The transport must enforce length before
    /// allocating it, enforce deadlines and never expose this to the network.
    pub async fn handle_frame(&self, frame: &[u8]) -> Vec<u8> {
        if frame.len() > MAX_REQUEST_BYTES {
            return encode(
                LEGACY_CONTROL_VERSION,
                None,
                Body::Error {
                    code: Code::InvalidFrame,
                },
            );
        }
        let Ok(_permit) = self.in_flight.try_acquire() else {
            return encode(
                LEGACY_CONTROL_VERSION,
                None,
                Body::Error { code: Code::Busy },
            );
        };
        let request: Request = match serde_json::from_slice(frame) {
            Ok(request) => request,
            Err(_) => {
                return encode(
                    LEGACY_CONTROL_VERSION,
                    None,
                    Body::Error {
                        code: Code::InvalidFrame,
                    },
                )
            }
        };
        let authenticated =
            token_bytes(&request.token).is_some_and(|token| bool::from(self.token.ct_eq(&token)));
        if !authenticated {
            return encode(
                LEGACY_CONTROL_VERSION,
                None,
                Body::Error {
                    code: Code::Unauthorized,
                },
            );
        }
        let id = Some(request.request_id);
        if !matches!(request.version, LEGACY_CONTROL_VERSION | CONTROL_VERSION) {
            return encode(
                LEGACY_CONTROL_VERSION,
                id,
                Body::Error {
                    code: Code::UnsupportedVersion,
                },
            );
        }
        let body = match self.dispatch(request.command, request.version).await {
            Ok(tasks) => Body::Ok { tasks },
            Err(code) => Body::Error { code },
        };
        encode(request.version, id, body)
    }

    async fn dispatch(&self, command: Operation, version: u16) -> Result<Vec<TaskView>, Code> {
        let snapshot = match command {
            Operation::List => {
                return self
                    .service
                    .list()
                    .await?
                    .into_iter()
                    .map(|snapshot| TaskView::from_snapshot(snapshot, version))
                    .collect()
            }
            Operation::Progress { task } => {
                let value = self.service.progress(task_id(&task)?).await?;
                let mut view = TaskView::from_snapshot(value.snapshot, version)?;
                view.progress = value.progress.map(ProgressView::from);
                return Ok(vec![view]);
            }
            Operation::Submit { task } => {
                let id = task_id(&task)?;
                let resolver = self.resolver.as_ref().ok_or(Code::ResolverUnavailable)?;
                let job = resolver
                    .resolve(id)
                    .await
                    .map_err(|_| Code::SourceRejected)?;
                if job.spec.id != id {
                    return Err(Code::SourceRejected);
                }
                self.service.submit(job).await?
            }
            Operation::SubmitSession { task, source } => {
                if version != CONTROL_VERSION {
                    return Err(Code::UnsupportedVersion);
                }
                let id = task_id(&task)?;
                let resolver = self.resolver.as_ref().ok_or(Code::ResolverUnavailable)?;
                let job = resolver
                    .resolve_session(id, source)
                    .await
                    .map_err(|_| Code::SourceRejected)?;
                if job.spec.id != id {
                    return Err(Code::SourceRejected);
                }
                self.service.submit(job).await?
            }
            Operation::ResumeSession { task, source } => {
                if version != CONTROL_VERSION {
                    return Err(Code::UnsupportedVersion);
                }
                let id = task_id(&task)?;
                let resolver = self.resolver.as_ref().ok_or(Code::ResolverUnavailable)?;
                let job = resolver
                    .resolve_session(id, source)
                    .await
                    .map_err(|_| Code::SourceRejected)?;
                if job.spec.id != id {
                    return Err(Code::SourceRejected);
                }
                self.service.resume(job).await?
            }
            Operation::Pause { task } => {
                if version != CONTROL_VERSION {
                    return Err(Code::UnsupportedVersion);
                }
                self.service.pause(task_id(&task)?).await?
            }
            Operation::Resume { task } => {
                if version != CONTROL_VERSION {
                    return Err(Code::UnsupportedVersion);
                }
                let id = task_id(&task)?;
                let resolver = self.resolver.as_ref().ok_or(Code::ResolverUnavailable)?;
                let job = resolver
                    .resolve(id)
                    .await
                    .map_err(|_| Code::SourceRejected)?;
                if job.spec.id != id {
                    return Err(Code::SourceRejected);
                }
                self.service.resume(job).await?
            }
            Operation::Status { task } => self.service.status(task_id(&task)?).await?,
            Operation::Cancel { task } => {
                let id = task_id(&task)?;
                TaskView::from_snapshot(self.service.status(id).await?, version)?;
                self.service.cancel(id).await?
            }
            Operation::Reprioritize { task, priority } => {
                let id = task_id(&task)?;
                TaskView::from_snapshot(self.service.status(id).await?, version)?;
                self.service.reprioritize(id, priority.into()).await?
            }
            Operation::Forget { task } => self.service.forget(task_id(&task)?).await?,
        };
        Ok(vec![TaskView::from_snapshot(snapshot, version)?])
    }
}
