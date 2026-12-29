//! The transcription queue: meetings and re-transcriptions waiting their turn.
//!
//! They share one speech engine and one GPU, so they run one at a time, in the
//! order they were asked for. The queue is stored in `meetings.db`: closing
//! Handy doesn't lose it, and a job that was cut short starts over.

use std::collections::VecDeque;

use anyhow::{bail, Result};
use log::warn;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::managers::history::HistoryEntry;

/// Error for a recording already queued for the same thing. The frontend
/// matches on this exact string.
pub const ALREADY_QUEUED: &str = "already-queued";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    /// Turn a history entry's recording into a new meeting.
    Meeting,
    /// Redo a saved meeting from its own recording.
    RetranscribeMeeting,
    /// Redo a history entry's plain text.
    Text,
}

/// What to do, and everything needed to do it after a restart.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobSpec {
    pub kind: JobKind,
    /// Set for `Meeting` and `Text`.
    pub history_id: Option<i64>,
    /// Set for `RetranscribeMeeting`.
    pub meeting_id: Option<i64>,
    /// The user's title; empty if there is none.
    pub name: String,
    /// When the recording was made (Unix seconds).
    pub recorded_at: i64,
    /// Handy model id for the text; `None` = the default.
    pub model: Option<String>,
    pub enhance: bool,
    /// `Meeting`: its own copy of the recording, in the recordings folder.
    pub file_name: String,
    /// `Meeting`: the history entry, in case it is deleted meanwhile.
    pub entry: Option<HistoryEntry>,
}

impl JobSpec {
    fn same_job(&self, other: &JobSpec) -> bool {
        self.kind == other.kind
            && self.history_id == other.history_id
            && self.meeting_id == other.meeting_id
    }
}

#[derive(Clone, Debug)]
pub struct QueuedJob {
    pub id: i64,
    /// Times it was started, this one included.
    pub attempts: u32,
    pub spec: JobSpec,
}

/// A queued job as the UI sees it.
#[derive(Clone, Debug, Serialize, Type)]
pub struct QueueItem {
    pub id: i64,
    pub kind: JobKind,
    pub history_id: Option<i64>,
    pub meeting_id: Option<i64>,
    /// The user's title; empty if there is none.
    pub name: String,
    pub recorded_at: i64,
    /// Being processed now; the rest are waiting, in order.
    pub running: bool,
}

pub struct JobQueue {
    conn: Connection,
    /// The running job, if any, is always the first.
    jobs: VecDeque<QueuedJob>,
    running: bool,
}

impl JobQueue {
    /// Load the queue left by the last session; nothing is running yet.
    pub fn open(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS transcription_queue (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                attempts INTEGER NOT NULL DEFAULT 0,
                spec_json TEXT NOT NULL
            );",
        )?;
        let rows: Vec<(i64, u32, String)> = conn
            .prepare("SELECT id, attempts, spec_json FROM transcription_queue ORDER BY id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut queue = Self {
            conn,
            jobs: VecDeque::new(),
            running: false,
        };
        for (id, attempts, json) in rows {
            match serde_json::from_str(&json) {
                Ok(spec) => queue.jobs.push_back(QueuedJob { id, attempts, spec }),
                Err(e) => {
                    warn!("Dropping unreadable queued job {id}: {e}");
                    queue.delete_row(id);
                }
            }
        }
        Ok(queue)
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }

    pub fn contains(&self, spec: &JobSpec) -> bool {
        self.jobs.iter().any(|j| j.spec.same_job(spec))
    }

    /// Add a job at the end.
    pub fn push(&mut self, spec: JobSpec) -> Result<i64> {
        if self.contains(&spec) {
            bail!(ALREADY_QUEUED);
        }
        self.conn.execute(
            "INSERT INTO transcription_queue (spec_json) VALUES (?1)",
            params![serde_json::to_string(&spec)?],
        )?;
        let id = self.conn.last_insert_rowid();
        self.jobs.push_back(QueuedJob {
            id,
            attempts: 0,
            spec,
        });
        Ok(id)
    }

    /// Mark the first job as running and return it, unless one already is.
    pub fn start_next(&mut self) -> Option<QueuedJob> {
        if self.running {
            return None;
        }
        let job = self.jobs.front_mut()?;
        job.attempts += 1;
        if let Err(e) = self.conn.execute(
            "UPDATE transcription_queue SET attempts = ?1 WHERE id = ?2",
            params![job.attempts, job.id],
        ) {
            warn!("Could not record the start of queued job {}: {e}", job.id);
        }
        self.running = true;
        Some(job.clone())
    }

    /// Handy is closing in the middle of the running job: don't count it as an
    /// attempt.
    pub fn forget_attempt(&mut self) {
        let Some(job) = self.jobs.front_mut().filter(|_| self.running) else {
            return;
        };
        job.attempts = job.attempts.saturating_sub(1);
        if let Err(e) = self.conn.execute(
            "UPDATE transcription_queue SET attempts = ?1 WHERE id = ?2",
            params![job.attempts, job.id],
        ) {
            warn!("Could not pause queued job {}: {e}", job.id);
        }
    }

    /// The running job ended, however it did.
    pub fn finish(&mut self) {
        if !self.running {
            return;
        }
        self.running = false;
        if let Some(job) = self.jobs.pop_front() {
            self.delete_row(job.id);
        }
    }

    pub fn running_id(&self) -> Option<i64> {
        self.jobs.front().filter(|_| self.running).map(|j| j.id)
    }

    /// Remove and return the waiting jobs that match; never the running one.
    pub fn remove_waiting(&mut self, matches: impl Fn(&QueuedJob) -> bool) -> Vec<QueuedJob> {
        let running = self.running_id();
        let (removed, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.jobs)
            .into_iter()
            .partition(|j| Some(j.id) != running && matches(j));
        self.jobs = kept.into();
        for job in &removed {
            self.delete_row(job.id);
        }
        removed
    }

    /// A history entry got a new title. Returns whether any job has it.
    pub fn rename(&mut self, history_id: i64, name: &str) -> bool {
        let mut renamed = false;
        for job in &mut self.jobs {
            if job.spec.history_id != Some(history_id) {
                continue;
            }
            job.spec.name = name.to_string();
            renamed = true;
            let saved = serde_json::to_string(&job.spec)
                .map_err(anyhow::Error::from)
                .and_then(|json| {
                    Ok(self.conn.execute(
                        "UPDATE transcription_queue SET spec_json = ?1 WHERE id = ?2",
                        params![json, job.id],
                    )?)
                });
            if let Err(e) = saved {
                warn!("Could not rename queued job {}: {e:#}", job.id);
            }
        }
        renamed
    }

    /// History entries with a job, running or waiting.
    pub fn history_ids(&self) -> Vec<i64> {
        self.jobs.iter().filter_map(|j| j.spec.history_id).collect()
    }

    /// Saved meetings with a job, running or waiting.
    pub fn meeting_ids(&self) -> Vec<i64> {
        self.jobs.iter().filter_map(|j| j.spec.meeting_id).collect()
    }

    pub fn items(&self) -> Vec<QueueItem> {
        let running = self.running_id();
        self.jobs
            .iter()
            .map(|j| QueueItem {
                id: j.id,
                kind: j.spec.kind,
                history_id: j.spec.history_id,
                meeting_id: j.spec.meeting_id,
                name: j.spec.name.clone(),
                recorded_at: j.spec.recorded_at,
                running: Some(j.id) == running,
            })
            .collect()
    }

    fn delete_row(&self, id: i64) {
        if let Err(e) = self
            .conn
            .execute("DELETE FROM transcription_queue WHERE id = ?1", params![id])
        {
            warn!("Could not remove queued job {id}: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(kind: JobKind, id: i64) -> JobSpec {
        let meeting = kind == JobKind::RetranscribeMeeting;
        JobSpec {
            kind,
            history_id: (!meeting).then_some(id),
            meeting_id: meeting.then_some(id),
            name: String::new(),
            recorded_at: 0,
            model: None,
            enhance: true,
            file_name: String::new(),
            entry: None,
        }
    }

    fn queue() -> JobQueue {
        JobQueue::open(Connection::open_in_memory().unwrap()).unwrap()
    }

    #[test]
    fn runs_one_at_a_time_in_order() {
        let mut q = queue();
        let a = q.push(spec(JobKind::Meeting, 1)).unwrap();
        let b = q.push(spec(JobKind::Text, 2)).unwrap();
        assert_eq!(q.start_next().unwrap().id, a);
        assert!(q.start_next().is_none());
        let running: Vec<bool> = q.items().iter().map(|i| i.running).collect();
        assert_eq!(running, [true, false]);
        q.finish();
        assert_eq!(q.start_next().unwrap().id, b);
        q.finish();
        assert!(q.is_empty());
        assert!(q.start_next().is_none());
    }

    #[test]
    fn the_same_job_is_queued_once() {
        let mut q = queue();
        q.push(spec(JobKind::Meeting, 1)).unwrap();
        let again = q.push(spec(JobKind::Meeting, 1)).unwrap_err();
        assert_eq!(again.to_string(), ALREADY_QUEUED);
        // Also while it runs, but not once it is done.
        q.start_next().unwrap();
        assert!(q.push(spec(JobKind::Meeting, 1)).is_err());
        q.finish();
        q.push(spec(JobKind::Meeting, 1)).unwrap();
        // Another kind of job, or a meeting with the same id, is not the same.
        q.push(spec(JobKind::Text, 1)).unwrap();
        q.push(spec(JobKind::RetranscribeMeeting, 1)).unwrap();
        assert_eq!(q.items().len(), 3);
    }

    #[test]
    fn a_restart_keeps_the_queue_and_counts_attempts() {
        let dir = tempfile::tempdir().unwrap();
        let open = || JobQueue::open(Connection::open(dir.path().join("q.db")).unwrap()).unwrap();
        let mut q = open();
        q.push(spec(JobKind::Meeting, 1)).unwrap();
        q.push(spec(JobKind::Meeting, 2)).unwrap();
        assert_eq!(q.start_next().unwrap().attempts, 1);
        drop(q);

        let mut q = open();
        assert_eq!(q.running_id(), None);
        assert_eq!(q.history_ids(), [1, 2]);
        let first = q.start_next().unwrap();
        assert_eq!((first.spec.history_id, first.attempts), (Some(1), 2));
        q.finish();
        drop(q);

        assert_eq!(open().history_ids(), [2]);
    }

    #[test]
    fn closing_handy_is_not_an_attempt() {
        let dir = tempfile::tempdir().unwrap();
        let open = || JobQueue::open(Connection::open(dir.path().join("q.db")).unwrap()).unwrap();
        let mut q = open();
        q.push(spec(JobKind::Meeting, 1)).unwrap();
        // Nothing running: nothing to forget.
        q.forget_attempt();
        q.start_next().unwrap();
        q.forget_attempt();
        drop(q);
        assert_eq!(open().start_next().unwrap().attempts, 1);
    }

    #[test]
    fn only_waiting_jobs_are_removed() {
        let mut q = queue();
        q.push(spec(JobKind::Meeting, 1)).unwrap();
        q.push(spec(JobKind::Meeting, 2)).unwrap();
        q.push(spec(JobKind::RetranscribeMeeting, 3)).unwrap();
        let running = q.start_next().unwrap().id;
        let removed = q.remove_waiting(|j| j.spec.history_id.is_some());
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].spec.history_id, Some(2));
        assert_eq!(q.running_id(), Some(running));
        assert_eq!(q.meeting_ids(), [3]);
    }

    #[test]
    fn a_new_title_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let open = || JobQueue::open(Connection::open(dir.path().join("q.db")).unwrap()).unwrap();
        let mut q = open();
        q.push(spec(JobKind::Meeting, 1)).unwrap();
        assert!(q.rename(1, "Comité"));
        assert!(!q.rename(9, "Otra"));
        drop(q);
        assert_eq!(open().items()[0].name, "Comité");
    }
}
