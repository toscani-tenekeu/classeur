//! Long work in the background. The interface follows its progress and can cancel it; the request
//! that started it returns at once. Cancelling marks the job cancelled straight away and kills every
//! program it started, so nobody waits for the work to notice.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::error::{ApiError, ApiResult};
use crate::now_ms;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    /// copy, move, delete, compress, extract, fetch or permissions.
    pub kind: &'static str,
    pub title: String,
    /// running, done, failed or cancelled.
    pub state: &'static str,
    /// Bytes or items done so far, out of total; total 0 means unknown.
    pub done: u64,
    pub total: u64,
    /// bytes or items.
    pub unit: &'static str,
    /// The file or step being worked on right now.
    pub now: Option<String>,
    pub message: Option<String>,
    pub errors: Vec<String>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    /// Folders to refresh in the interface when the job ends.
    pub folders: Vec<String>,
}

struct Control {
    job: Arc<Mutex<Job>>,
    token: CancellationToken,
}

static JOBS: Mutex<Option<HashMap<String, Control>>> = Mutex::new(None);

fn jobs() -> MutexGuard<'static, Option<HashMap<String, Control>>> {
    JOBS.lock().unwrap_or_else(|p| p.into_inner())
}

/// What the work gets: its job, to report progress, and the token that says it was cancelled.
#[derive(Clone)]
pub struct Handle {
    job: Arc<Mutex<Job>>,
    pub token: CancellationToken,
}

impl Handle {
    pub fn job(&self) -> MutexGuard<'_, Job> {
        self.job.lock().unwrap_or_else(|p| p.into_inner())
    }
    pub fn cancelled(&self) -> bool {
        self.token.is_cancelled()
    }
    /// Err when the job was cancelled.
    pub fn check(&self) -> ApiResult<()> {
        if self.cancelled() { Err(ApiError::cancelled()) } else { Ok(()) }
    }
    pub fn error(&self, message: impl Into<String>) {
        self.job().errors.push(message.into());
    }
    pub fn add(&self, n: u64) {
        self.job().done += n;
    }
    pub fn set_done(&self, n: u64) {
        self.job().done = n;
    }
    pub fn set_now(&self, now: Option<String>) {
        self.job().now = now;
    }
    pub fn set_total(&self, n: u64) {
        self.job().total = n;
    }
    pub fn done(&self) -> u64 {
        self.job().done
    }
    pub fn error_count(&self) -> usize {
        self.job().errors.len()
    }
    pub fn errors(&self) -> Vec<String> {
        self.job().errors.clone()
    }
}

pub struct Init {
    pub kind: &'static str,
    pub title: String,
    pub unit: &'static str,
    pub folders: Vec<String>,
    pub total: u64,
}

pub fn init(kind: &'static str, title: impl Into<String>, unit: &'static str, folders: Vec<String>) -> Init {
    Init {
        kind,
        title: title.into(),
        unit,
        folders,
        total: 0,
    }
}

/// Starts work in the background and returns the job as it is now.
/// The work returns the job's final message, or an error that fails it.
pub fn start<F, Fut>(init: Init, work: F) -> Job
where
    F: FnOnce(Handle) -> Fut + Send + 'static,
    Fut: Future<Output = ApiResult<Option<String>>> + Send + 'static,
{
    let job = Job {
        id: uuid::Uuid::new_v4().to_string(),
        kind: init.kind,
        title: init.title,
        state: "running",
        done: 0,
        total: init.total,
        unit: init.unit,
        now: None,
        message: None,
        errors: Vec::new(),
        started_at: now_ms(),
        finished_at: None,
        folders: init.folders,
    };
    let snapshot = job.clone();
    let shared = Arc::new(Mutex::new(job));
    let token = CancellationToken::new();
    jobs().get_or_insert_with(HashMap::new).insert(
        snapshot.id.clone(),
        Control {
            job: shared.clone(),
            token: token.clone(),
        },
    );
    let handle = Handle { job: shared, token };
    tokio::spawn(async move {
        let result = work(handle.clone()).await;
        if handle.cancelled() {
            return;
        }
        let mut job = handle.job();
        match result {
            Ok(message) => {
                job.state = if job.errors.is_empty() { "done" } else { "failed" };
                job.message = message;
            }
            Err(e) => {
                job.state = "failed";
                job.message = Some(e.message);
            }
        }
        job.now = None;
        job.finished_at = Some(now_ms());
    });
    snapshot
}

pub fn list() -> Vec<Job> {
    let now = now_ms();
    let mut guard = jobs();
    let map = guard.get_or_insert_with(HashMap::new);
    // Finished jobs stay visible for an hour.
    map.retain(|_, c| {
        c.job
            .lock()
            .map(|j| j.finished_at.is_none_or(|f| now - f <= 3_600_000))
            .unwrap_or(true)
    });
    let mut all: Vec<Job> = map
        .values()
        .map(|c| c.job.lock().unwrap_or_else(|p| p.into_inner()).clone())
        .collect();
    all.sort_by_key(|j| std::cmp::Reverse(j.started_at));
    all
}

pub fn get(id: &str) -> Option<Job> {
    jobs()
        .as_ref()?
        .get(id)
        .map(|c| c.job.lock().unwrap_or_else(|p| p.into_inner()).clone())
}

pub fn cancel(id: &str) -> bool {
    let guard = jobs();
    let Some(control) = guard.as_ref().and_then(|m| m.get(id)) else {
        return false;
    };
    {
        let mut job = control.job.lock().unwrap_or_else(|p| p.into_inner());
        if job.state != "running" {
            return false;
        }
        job.state = "cancelled";
        job.message = Some("Cancelled.".into());
        job.now = None;
        job.finished_at = Some(now_ms());
    }
    control.token.cancel();
    true
}

pub fn clear_finished() {
    if let Some(map) = jobs().as_mut() {
        map.retain(|_, c| c.job.lock().map(|j| j.state == "running").unwrap_or(false));
    }
}

/// A handle that belongs to no listed job, for tests of the work functions.
#[doc(hidden)]
pub fn test_handle() -> Handle {
    let job = Job {
        id: String::new(),
        kind: "copy",
        title: String::new(),
        state: "running",
        done: 0,
        total: 0,
        unit: "bytes",
        now: None,
        message: None,
        errors: Vec::new(),
        started_at: 0,
        finished_at: None,
        folders: Vec::new(),
    };
    Handle {
        job: Arc::new(Mutex::new(job)),
        token: CancellationToken::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn runs_reports_and_cancels() {
        let job = start(init("copy", "Copying", "items", vec!["/tmp".into()]), |h| async move {
            h.add(2);
            Ok(Some("2 items copied.".into()))
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        let done = get(&job.id).unwrap();
        assert_eq!(done.state, "done");
        assert_eq!(done.done, 2);
        assert_eq!(done.message.as_deref(), Some("2 items copied."));

        let slow = start(init("delete", "Deleting", "items", vec![]), |h| async move {
            h.token.cancelled().await;
            Err(ApiError::cancelled())
        });
        assert!(cancel(&slow.id));
        assert!(!cancel(&slow.id));
        tokio::time::sleep(Duration::from_millis(50)).await;
        let cancelled = get(&slow.id).unwrap();
        assert_eq!(cancelled.state, "cancelled");
        assert_eq!(cancelled.message.as_deref(), Some("Cancelled."));

        let failed = start(init("fetch", "x", "bytes", vec![]), |h| async move {
            h.error("one thing failed");
            Ok(None)
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(get(&failed.id).unwrap().state, "failed");
        let json = serde_json::to_value(get(&failed.id).unwrap()).unwrap();
        assert!(json.get("startedAt").is_some() && json.get("finishedAt").is_some());
    }
}
