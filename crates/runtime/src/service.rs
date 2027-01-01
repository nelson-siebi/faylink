//! In-process bounded command service. No network listener or IPC.
use crate::{reservations::Reservations, DownloadJob, DownloadReport, Runtime, RuntimeError};
use faylink_contracts::Cancellation;
use faylink_domain::{DownloadError, Priority, TaskId};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
};
use tokio::{
    sync::{mpsc, oneshot},
    task::{Id, JoinHandle, JoinSet},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    Queued,
    Running,
    Cancelling,
    Completed(DownloadReport),
    Cancelled,
    Failed,
}

impl ServiceState {
    fn terminal(self) -> bool {
        matches!(self, Self::Completed(_) | Self::Cancelled | Self::Failed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceSnapshot {
    pub task: TaskId,
    pub priority: Priority,
    pub state: ServiceState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceError {
    Closed,
    Capacity,
    Duplicate,
    NotFound,
    InvalidState,
    InvalidSource,
}

type Response = Result<ServiceSnapshot, ServiceError>;
type Reply = oneshot::Sender<Response>;

enum Command {
    Submit(Box<DownloadJob>, Reply),
    Status(TaskId, Reply),
    Priority(TaskId, Priority, Reply),
    Cancel(TaskId, Reply),
    Forget(TaskId, Reply),
    Shutdown(oneshot::Sender<()>),
}

#[derive(Clone)]
pub struct ServiceHandle {
    commands: mpsc::Sender<Command>,
}

impl ServiceHandle {
    /// Backward-compatible single-task service.
    pub fn start(runtime: Runtime, capacity: usize) -> Option<(Self, JoinHandle<()>)> {
        Self::start_parallel(runtime, capacity, 1)
    }

    /// The capacity includes retained terminal snapshots. All active jobs
    /// share the same global/per-origin worker reservations and payload budget.
    pub fn start_parallel(
        runtime: Runtime,
        capacity: usize,
        max_tasks: u32,
    ) -> Option<(Self, JoinHandle<()>)> {
        if !(1..=1024).contains(&capacity) {
            return None;
        }
        let reservations = Reservations::new(runtime.config, max_tasks)?;
        let (commands, receiver) = mpsc::channel(capacity);
        let task = tokio::runtime::Handle::try_current()
            .ok()?
            .spawn(run(runtime, receiver, capacity, reservations));
        Some((Self { commands }, task))
    }

    async fn request(&self, command: impl FnOnce(Reply) -> Command) -> Response {
        let (reply, result) = oneshot::channel();
        self.commands
            .send(command(reply))
            .await
            .map_err(|_| ServiceError::Closed)?;
        result.await.map_err(|_| ServiceError::Closed)?
    }

    pub async fn submit(&self, job: DownloadJob) -> Response {
        self.request(|reply| Command::Submit(Box::new(job), reply))
            .await
    }

    pub async fn status(&self, task: TaskId) -> Response {
        self.request(|reply| Command::Status(task, reply)).await
    }

    pub async fn reprioritize(&self, task: TaskId, priority: Priority) -> Response {
        self.request(|reply| Command::Priority(task, priority, reply))
            .await
    }

    pub async fn cancel(&self, task: TaskId) -> Response {
        self.request(|reply| Command::Cancel(task, reply)).await
    }

    pub async fn forget(&self, task: TaskId) -> Response {
        self.request(|reply| Command::Forget(task, reply)).await
    }

    /// Reject new commands, cancel queued/running jobs, and wait for worker exit.
    pub async fn shutdown(&self) -> Result<(), ServiceError> {
        let (reply, result) = oneshot::channel();
        self.commands
            .send(Command::Shutdown(reply))
            .await
            .map_err(|_| ServiceError::Closed)?;
        result.await.map_err(|_| ServiceError::Closed)
    }
}

struct Entry {
    job: Option<DownloadJob>,
    destination: PathBuf,
    origin: String,
    snapshot: ServiceSnapshot,
}

fn rank(priority: Priority) -> u8 {
    match priority {
        Priority::High => 0,
        Priority::Normal => 1,
        Priority::Low => 2,
    }
}

struct Active {
    task: TaskId,
    cancellation: Cancellation,
    origin: String,
    workers: u32,
}

async fn run(
    runtime: Runtime,
    mut receiver: mpsc::Receiver<Command>,
    capacity: usize,
    mut reservations: Reservations,
) {
    let mut entries: HashMap<TaskId, Entry> = HashMap::new();
    let mut queue: VecDeque<TaskId> = VecDeque::new();
    let mut workers = JoinSet::new();
    let mut active: HashMap<Id, Active> = HashMap::new();
    let mut closing = false;
    let mut shutdown_reply: Option<oneshot::Sender<()>> = None;
    loop {
        while !closing && !queue.is_empty() {
            let Some(position) = queue
                .iter()
                .enumerate()
                .filter(|(_, id)| {
                    reservations.available(&entries.get(*id).expect("queued entry").origin)
                })
                .min_by_key(|(_, id)| {
                    rank(entries.get(*id).expect("queued entry").snapshot.priority)
                })
                .map(|(index, _)| index)
            else {
                break;
            };
            let id = queue.remove(position).expect("queued id");
            let entry = entries.get_mut(&id).expect("queued entry");
            let mut job = entry.job.take().expect("queued job");
            job.spec.priority = entry.snapshot.priority;
            entry.snapshot.state = ServiceState::Running;
            let cancellation = Cancellation::default();
            let token = cancellation.clone();
            let mut runtime = runtime.clone();
            runtime.config = reservations
                .reserve(&entry.origin)
                .expect("available reservation");
            let reservation = Active {
                task: id,
                cancellation,
                origin: entry.origin.clone(),
                workers: runtime.config.origin_workers(),
            };
            let handle = workers.spawn(async move { runtime.download(&job, &token).await });
            active.insert(handle.id(), reservation);
        }
        if closing && active.is_empty() {
            if let Some(reply) = shutdown_reply.take() {
                let _ = reply.send(());
            }
            break;
        }
        tokio::select! {
            command = receiver.recv(), if !closing => {
                match command {
                    Some(Command::Submit(job, reply)) => {
                        let id = job.spec.id;
                        let result = if entries.contains_key(&id)
                            || entries.values().any(|e| !e.snapshot.state.terminal()
                                && e.destination == job.destination)
                        {
                            Err(ServiceError::Duplicate)
                        } else if entries.len() >= capacity {
                            Err(ServiceError::Capacity)
                        } else if let Ok(origin) = runtime.adapter.origin_key(&job.source) {
                            let snapshot = ServiceSnapshot {
                                task: id, priority: job.spec.priority, state: ServiceState::Queued
                            };
                            entries.insert(id, Entry {
                                destination: job.destination.clone(),
                                origin,
                                job: Some(*job),
                                snapshot,
                            });
                            queue.push_back(id);
                            Ok(snapshot)
                        } else {
                            Err(ServiceError::InvalidSource)
                        };
                        let _ = reply.send(result);
                    }
                    Some(Command::Status(id, reply)) => {
                        let _ = reply.send(entries.get(&id).map(|e| e.snapshot).ok_or(ServiceError::NotFound));
                    }
                    Some(Command::Priority(id, priority, reply)) => {
                        let result = entries.get_mut(&id).ok_or(ServiceError::NotFound).and_then(|entry| {
                            if entry.snapshot.state != ServiceState::Queued {
                                return Err(ServiceError::InvalidState);
                            }
                            entry.snapshot.priority = priority;
                            Ok(entry.snapshot)
                        });
                        let _ = reply.send(result);
                    }
                    Some(Command::Cancel(id, reply)) => {
                        let result = entries.get_mut(&id).ok_or(ServiceError::NotFound).and_then(|entry| {
                            match entry.snapshot.state {
                                ServiceState::Queued => {
                                    queue.retain(|queued| *queued != id);
                                    entry.job = None;
                                    entry.snapshot.state = ServiceState::Cancelled;
                                }
                                ServiceState::Running => {
                                    let reservation = active.values().find(|a| a.task == id).expect("active entry");
                                    reservation.cancellation.cancel();
                                    entry.snapshot.state = ServiceState::Cancelling;
                                }
                                ServiceState::Cancelling => {},
                                _ => return Err(ServiceError::InvalidState),
                            }
                            Ok(entry.snapshot)
                        });
                        let _ = reply.send(result);
                    }
                    Some(Command::Forget(id, reply)) => {
                        let result = match entries.get(&id) {
                            Some(entry) if entry.snapshot.state.terminal() => {
                                Ok(entries.remove(&id).expect("terminal entry").snapshot)
                            }
                            Some(_) => Err(ServiceError::InvalidState),
                            None => Err(ServiceError::NotFound),
                        };
                        let _ = reply.send(result);
                    }
                    Some(Command::Shutdown(reply)) => {
                        shutdown_reply = Some(reply);
                        closing = true;
                    }
                    None => closing = true,
                }
                if closing {
                    receiver.close();
                    for id in queue.drain(..) {
                        let entry = entries.get_mut(&id).expect("queued entry");
                        entry.job = None;
                        entry.snapshot.state = ServiceState::Cancelled;
                    }
                    for reservation in active.values() {
                        reservation.cancellation.cancel();
                        entries.get_mut(&reservation.task).expect("active entry").snapshot.state = ServiceState::Cancelling;
                    }
                }
            }
            result = workers.join_next_with_id(), if !active.is_empty() => {
                let (worker, state) = match result.expect("active worker") {
                    Ok((worker, Ok(report))) => (worker, ServiceState::Completed(report)),
                    Ok((worker, Err(RuntimeError::Transfer(DownloadError::Cancelled)))) => (worker, ServiceState::Cancelled),
                    Ok((worker, Err(_))) => (worker, ServiceState::Failed),
                    Err(error) => (error.id(), ServiceState::Failed),
                };
                let reservation = active.remove(&worker).expect("tracked worker");
                reservations.release(&reservation.origin, reservation.workers);
                entries.get_mut(&reservation.task).expect("active entry").snapshot.state = state;
            }
        }
    }
}
