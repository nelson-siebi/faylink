//! In-process bounded command service. No network listener or IPC.
use crate::{
    blocking,
    progress::ProgressSlot,
    reservations::Reservations,
    service_journal::{binding, persist, Journal},
    DownloadJob, DownloadReport, ProgressEvent, Runtime, RuntimeError,
};
use faylink_contracts::Cancellation;
use faylink_domain::{DownloadError, Priority, TaskId};
use faylink_storage::dynamic_queue::{DynamicJournal, DynamicRecord, DynamicStatus as DS};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::Arc,
};
use tokio::{
    sync::{mpsc, oneshot},
    task::{Id, JoinHandle, JoinSet},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    AwaitingSource,
    Queued,
    Running,
    Cancelling,
    Pausing,
    Paused,
    Completed(DownloadReport),
    CompletedPreviously,
    NeedsReview,
    Cancelled,
    Failed,
}

impl ServiceState {
    fn terminal(self) -> bool {
        matches!(
            self,
            Self::Completed(_)
                | Self::CompletedPreviously
                | Self::Cancelled
                | Self::Failed
                | Self::NeedsReview
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceSnapshot {
    pub task: TaskId,
    pub priority: Priority,
    pub state: ServiceState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceProgress {
    pub snapshot: ServiceSnapshot,
    pub progress: Option<ProgressEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceError {
    Closed,
    Capacity,
    Duplicate,
    NotFound,
    InvalidState,
    InvalidSource,
    InvalidConfig,
    BindingMismatch,
    Storage,
}

type Response = Result<ServiceSnapshot, ServiceError>;
type Reply = oneshot::Sender<Response>;

enum Command {
    Submit(Box<DownloadJob>, Reply),
    Status(TaskId, Reply),
    Progress(
        TaskId,
        oneshot::Sender<Result<ServiceProgress, ServiceError>>,
    ),
    List(oneshot::Sender<Vec<ServiceSnapshot>>),
    Priority(TaskId, Priority, Reply),
    Cancel(TaskId, Reply),
    Pause(TaskId, Reply),
    Resume(Box<DownloadJob>, Reply),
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
        let task = tokio::runtime::Handle::try_current().ok()?.spawn(run(
            runtime,
            receiver,
            capacity,
            reservations,
            None,
            HashMap::new(),
        ));
        Some((Self { commands }, task))
    }

    /// Reopen bounded metadata. Pending records await the same authorized
    /// job binding; no URL or path is stored in the journal.
    pub async fn start_persistent(
        runtime: Runtime,
        capacity: usize,
        max_tasks: u32,
        root: PathBuf,
    ) -> Result<(Self, JoinHandle<()>), ServiceError> {
        if !(1..=1024).contains(&capacity) {
            return Err(ServiceError::InvalidConfig);
        }
        let reservations =
            Reservations::new(runtime.config, max_tasks).ok_or(ServiceError::InvalidConfig)?;
        let (journal, records) = blocking(move || {
            let journal = Arc::new(DynamicJournal::open(&root, capacity)?);
            let records = journal.records()?;
            Ok((journal, records))
        })
        .await
        .map_err(|_| ServiceError::Storage)?;
        let entries = records
            .into_iter()
            .map(|record| (record.task, Entry::recovered(record)))
            .collect();
        let (commands, receiver) = mpsc::channel(capacity);
        let task = tokio::spawn(run(
            runtime,
            receiver,
            capacity,
            reservations,
            Some(journal),
            entries,
        ));
        Ok((Self { commands }, task))
    }

    pub async fn list(&self) -> Result<Vec<ServiceSnapshot>, ServiceError> {
        let (reply, result) = oneshot::channel();
        self.commands
            .send(Command::List(reply))
            .await
            .map_err(|_| ServiceError::Closed)?;
        result.await.map_err(|_| ServiceError::Closed)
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

    /// One authoritative task snapshot with best-effort attempt progress.
    pub async fn progress(&self, task: TaskId) -> Result<ServiceProgress, ServiceError> {
        let (reply, result) = oneshot::channel();
        self.commands
            .send(Command::Progress(task, reply))
            .await
            .map_err(|_| ServiceError::Closed)?;
        result.await.map_err(|_| ServiceError::Closed)?
    }

    pub async fn reprioritize(&self, task: TaskId, priority: Priority) -> Response {
        self.request(|reply| Command::Priority(task, priority, reply))
            .await
    }

    pub async fn cancel(&self, task: TaskId) -> Response {
        self.request(|reply| Command::Cancel(task, reply)).await
    }

    /// Request a pause; Running becomes Pausing until its worker joins.
    pub async fn pause(&self, task: TaskId) -> Response {
        self.request(|reply| Command::Pause(task, reply)).await
    }

    /// Resume only an explicitly authorized matching job. Recovered pauses
    /// require the trusted caller to re-resolve the original binding.
    pub async fn resume(&self, job: DownloadJob) -> Response {
        self.request(|reply| Command::Resume(Box::new(job), reply))
            .await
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
    destination: Option<PathBuf>,
    fingerprint: Option<[u8; 32]>,
    origin: String,
    snapshot: ServiceSnapshot,
    progress: ProgressSlot,
}

impl Entry {
    fn recovered(record: DynamicRecord) -> Self {
        let state = match record.status {
            DS::Pending => ServiceState::AwaitingSource,
            DS::Completed => ServiceState::CompletedPreviously,
            DS::Cancelled => ServiceState::Cancelled,
            DS::Failed => ServiceState::Failed,
            DS::Paused => ServiceState::Paused,
            _ => ServiceState::NeedsReview,
        };
        Self {
            job: None,
            destination: None,
            fingerprint: Some(record.fingerprint),
            origin: String::new(),
            progress: ProgressSlot::default(),
            snapshot: ServiceSnapshot {
                task: record.task,
                priority: record.priority,
                state,
            },
        }
    }
}

fn terminal_status(state: ServiceState) -> Option<DS> {
    match state {
        ServiceState::Completed(_) | ServiceState::CompletedPreviously => Some(DS::Completed),
        ServiceState::Cancelled => Some(DS::Cancelled),
        ServiceState::Failed => Some(DS::Failed),
        ServiceState::NeedsReview => Some(DS::NeedsReview),
        _ => None,
    }
}

async fn destination_exists(destination: PathBuf) -> Result<bool, ServiceError> {
    blocking(move || match std::fs::symlink_metadata(destination) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(DownloadError::Permission.into()),
    })
    .await
    .map_err(|_| ServiceError::Storage)
}

async fn submit_job(
    runtime: &Runtime,
    entries: &mut HashMap<TaskId, Entry>,
    queue: &mut VecDeque<TaskId>,
    capacity: usize,
    journal: &Journal,
    job: DownloadJob,
) -> Response {
    let id = job.spec.id;
    let existing = entries.get(&id);
    if existing.is_some_and(|entry| entry.snapshot.state != ServiceState::AwaitingSource)
        || entries.values().any(|entry| {
            !entry.snapshot.state.terminal() && entry.destination.as_ref() == Some(&job.destination)
        })
    {
        return Err(ServiceError::Duplicate);
    }
    if existing.is_none() && entries.len() >= capacity {
        return Err(ServiceError::Capacity);
    }
    let origin = runtime
        .adapter
        .origin_key(&job.source)
        .map_err(|_| ServiceError::InvalidSource)?;
    let fingerprint = if journal.is_some() {
        Some(binding(&job)?)
    } else {
        None
    };
    let priority = if let Some(entry) = existing {
        if entry.fingerprint != fingerprint {
            return Err(ServiceError::BindingMismatch);
        }
        entry.snapshot.priority
    } else {
        if let Some(digest) = fingerprint {
            let priority = job.spec.priority;
            persist(journal, move |j| j.insert(id, digest, priority)).await?;
        }
        job.spec.priority
    };
    let snapshot = ServiceSnapshot {
        task: id,
        priority,
        state: ServiceState::Queued,
    };
    entries.insert(
        id,
        Entry {
            destination: Some(job.destination.clone()),
            fingerprint,
            origin,
            job: Some(job),
            snapshot,
            progress: ProgressSlot::default(),
        },
    );
    queue.push_back(id);
    Ok(snapshot)
}

async fn resume_job(
    runtime: &Runtime,
    entries: &mut HashMap<TaskId, Entry>,
    queue: &mut VecDeque<TaskId>,
    journal: &Journal,
    job: DownloadJob,
) -> Response {
    let id = job.spec.id;
    let entry = entries.get(&id).ok_or(ServiceError::NotFound)?;
    if entry.snapshot.state != ServiceState::Paused {
        return Err(ServiceError::InvalidState);
    }
    let previous = match entry.fingerprint {
        Some(fingerprint) => fingerprint,
        None => binding(entry.job.as_ref().ok_or(ServiceError::BindingMismatch)?)?,
    };
    if binding(&job)? != previous {
        return Err(ServiceError::BindingMismatch);
    }
    if entries.iter().any(|(other, entry)| {
        *other != id
            && !entry.snapshot.state.terminal()
            && entry.destination.as_ref() == Some(&job.destination)
    }) {
        return Err(ServiceError::Duplicate);
    }
    let origin = runtime
        .adapter
        .origin_key(&job.source)
        .map_err(|_| ServiceError::InvalidSource)?;
    let entry = entries.get_mut(&id).expect("paused entry");
    if !matches!(destination_exists(job.destination.clone()).await, Ok(false)) {
        persist(journal, move |j| {
            j.transition(id, DS::Paused, DS::NeedsReview)
        })
        .await?;
        entry.snapshot.state = ServiceState::NeedsReview;
        entry.job = None;
        return Ok(entry.snapshot);
    }
    persist(journal, move |j| j.transition(id, DS::Paused, DS::Pending)).await?;
    entry.destination = Some(job.destination.clone());
    entry.origin = origin;
    entry.job = Some(job);
    entry.progress = ProgressSlot::default();
    entry.snapshot.state = ServiceState::Queued;
    queue.push_back(id);
    Ok(entry.snapshot)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StopIntent {
    None,
    Cancel,
    Pause,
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
    intent: StopIntent,
}

async fn run(
    runtime: Runtime,
    mut receiver: mpsc::Receiver<Command>,
    capacity: usize,
    mut reservations: Reservations,
    journal: Journal,
    mut entries: HashMap<TaskId, Entry>,
) {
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
            if journal.is_some() {
                match destination_exists(job.destination.clone()).await {
                    Ok(false) => {}
                    _ => {
                        let _ = persist(&journal, move |j| {
                            j.transition(id, DS::Pending, DS::NeedsReview)
                        })
                        .await;
                        entry.snapshot.state = ServiceState::NeedsReview;
                        continue;
                    }
                }
                if persist(&journal, move |j| {
                    j.transition(id, DS::Pending, DS::Running)
                })
                .await
                .is_err()
                {
                    entry.snapshot.state = ServiceState::NeedsReview;
                    continue;
                }
            }
            job.spec.priority = entry.snapshot.priority;
            entry.job = Some(job.clone());
            entry.snapshot.state = ServiceState::Running;
            let cancellation = Cancellation::default();
            let token = cancellation.clone();
            let mut runtime = runtime.clone();
            runtime.progress_slot = Some(entry.progress.clone());
            runtime.config = reservations
                .reserve(&entry.origin)
                .expect("available reservation");
            let reservation = Active {
                task: id,
                cancellation,
                origin: entry.origin.clone(),
                workers: runtime.config.origin_workers(),
                intent: StopIntent::None,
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
                        let result = submit_job(&runtime, &mut entries, &mut queue, capacity, &journal, *job).await;
                        let _ = reply.send(result);
                    }
                    Some(Command::Status(id, reply)) => {
                        let _ = reply.send(entries.get(&id).map(|e| e.snapshot).ok_or(ServiceError::NotFound));
                    }
                    Some(Command::Progress(id, reply)) => {
                        let value = entries.get(&id).map(|entry| ServiceProgress {
                            snapshot: entry.snapshot,
                            progress: entry.progress.latest(),
                        }).ok_or(ServiceError::NotFound);
                        let _ = reply.send(value);
                    }
                    Some(Command::List(reply)) => {
                        let mut snapshots: Vec<_> = entries.values().map(|entry| entry.snapshot).collect();
                        snapshots.sort_by_key(|snapshot| snapshot.task.get());
                        let _ = reply.send(snapshots);
                    }
                    Some(Command::Priority(id, priority, reply)) => {
                        let result = match entries.get_mut(&id) {
                            Some(entry) if matches!(entry.snapshot.state, ServiceState::Queued | ServiceState::AwaitingSource | ServiceState::Paused) => {
                                match persist(&journal, move |j| j.reprioritize(id, priority)).await {
                                    Ok(()) => {
                                        entry.snapshot.priority = priority;
                                        Ok(entry.snapshot)
                                    }
                                    Err(error) => Err(error),
                                }
                            }
                            Some(_) => Err(ServiceError::InvalidState),
                            None => Err(ServiceError::NotFound),
                        };
                        let _ = reply.send(result);
                    }
                    Some(Command::Pause(id, reply)) => {
                        let result = match entries.get_mut(&id) {
                            Some(entry) => match entry.snapshot.state {
                                ServiceState::Queued | ServiceState::AwaitingSource => {
                                    match persist(&journal, move |j| j.transition(id, DS::Pending, DS::Paused)).await {
                                        Ok(()) => {
                                            queue.retain(|queued| *queued != id);
                                            entry.snapshot.state = ServiceState::Paused;
                                            Ok(entry.snapshot)
                                        }
                                        Err(error) => Err(error),
                                    }
                                }
                                ServiceState::Running => {
                                    match persist(&journal, move |j| j.transition(id, DS::Running, DS::Pausing)).await {
                                        Ok(()) => {
                                            let reservation = active.values_mut().find(|a| a.task == id).expect("active entry");
                                            reservation.intent = StopIntent::Pause;
                                            reservation.cancellation.cancel();
                                            entry.snapshot.state = ServiceState::Pausing;
                                            Ok(entry.snapshot)
                                        }
                                        Err(error) => Err(error),
                                    }
                                }
                                ServiceState::Pausing | ServiceState::Paused => Ok(entry.snapshot),
                                _ => Err(ServiceError::InvalidState),
                            },
                            None => Err(ServiceError::NotFound),
                        };
                        let _ = reply.send(result);
                    }
                    Some(Command::Resume(job, reply)) => {
                        let result = resume_job(&runtime, &mut entries, &mut queue, &journal, *job).await;
                        let _ = reply.send(result);
                    }
                    Some(Command::Cancel(id, reply)) => {
                        let result = match entries.get_mut(&id) {
                            Some(entry) => match entry.snapshot.state {
                                ServiceState::Queued | ServiceState::AwaitingSource => {
                                    match persist(&journal, move |j| j.transition(id, DS::Pending, DS::Cancelled)).await {
                                        Ok(()) => {
                                            queue.retain(|queued| *queued != id);
                                            entry.job = None;
                                            entry.snapshot.state = ServiceState::Cancelled;
                                            Ok(entry.snapshot)
                                        }
                                        Err(error) => Err(error),
                                    }
                                }
                                ServiceState::Paused => {
                                    match persist(&journal, move |j| j.transition(id, DS::Paused, DS::Cancelled)).await {
                                        Ok(()) => {
                                            entry.job = None;
                                            entry.snapshot.state = ServiceState::Cancelled;
                                            Ok(entry.snapshot)
                                        }
                                        Err(error) => Err(error),
                                    }
                                }
                                ServiceState::Running => {
                                    match persist(&journal, move |j| j.transition(id, DS::Running, DS::Cancelling)).await {
                                        Ok(()) => {
                                            let reservation = active.values_mut().find(|a| a.task == id).expect("active entry");
                                            reservation.intent = StopIntent::Cancel;
                                            reservation.cancellation.cancel();
                                            entry.snapshot.state = ServiceState::Cancelling;
                                            Ok(entry.snapshot)
                                        }
                                        Err(error) => Err(error),
                                    }
                                }
                                ServiceState::Cancelling => Ok(entry.snapshot),
                                _ => Err(ServiceError::InvalidState),
                            },
                            None => Err(ServiceError::NotFound),
                        };
                        let _ = reply.send(result);
                    }
                    Some(Command::Forget(id, reply)) => {
                        let result = match entries.get(&id) {
                            Some(entry) => match terminal_status(entry.snapshot.state) {
                                Some(status) => match persist(&journal, move |j| j.forget(id, status)).await {
                                    Ok(()) => Ok(entries.remove(&id).expect("terminal entry").snapshot),
                                    Err(error) => Err(error),
                                },
                                None => Err(ServiceError::InvalidState),
                            },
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
                        if reservation.intent != StopIntent::Pause {
                            entries.get_mut(&reservation.task).expect("active entry").snapshot.state = ServiceState::Cancelling;
                        }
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
                let entry = entries.get_mut(&reservation.task).expect("active entry");
                let id = reservation.task;
                let mut state = state;
                // The worker has joined: only now can a pause be confirmed.
                // A successfully verified completion always wins the race.
                if (journal.is_some() || reservation.intent == StopIntent::Pause)
                    && !matches!(state, ServiceState::Completed(_))
                {
                    if let Some(destination) = entry.destination.clone() {
                        if !matches!(destination_exists(destination).await, Ok(false)) {
                            state = ServiceState::NeedsReview;
                        }
                    }
                }
                if reservation.intent == StopIntent::Pause && state == ServiceState::Cancelled {
                    state = ServiceState::Paused;
                }
                if journal.is_some() {
                    let old = match reservation.intent {
                        StopIntent::None => DS::Running,
                        StopIntent::Cancel => DS::Cancelling,
                        StopIntent::Pause => DS::Pausing,
                    };
                    if closing && reservation.intent == StopIntent::None && state == ServiceState::Cancelled {
                        state = ServiceState::AwaitingSource;
                    }
                    let next = if state == ServiceState::Paused {
                        DS::Paused
                    } else {
                        terminal_status(state).unwrap_or(DS::Pending)
                    };
                    if persist(&journal, move |j| j.transition(id, old, next)).await.is_err() {
                        state = ServiceState::NeedsReview;
                    }
                }
                if state != ServiceState::Paused {
                    entry.job = None;
                }
                entry.snapshot.state = state;
            }
        }
    }
}
