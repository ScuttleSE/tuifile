//! The job list: a window with all jobs of the job queue.
//!
//! The user selects a job. Then the user pauses it, continues it, stops
//! it, moves it in the order or moves it to a different queue. The state
//! keeps the number of the selected job, thus the selection stays on the
//! same job when other jobs end.

use crate::ops::{JobId, JobInfo};

/// An action in the job list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobListAction {
    /// Select the previous job.
    Up,
    /// Select the next job.
    Down,
    /// Select the first job.
    Home,
    /// Select the last job.
    End,
    /// Pause the selected job, or continue it.
    Pause,
    /// Stop the selected job. A job that waits leaves the list.
    Stop,
    /// Move the selected job one place up in the order.
    MoveUp,
    /// Move the selected job one place down in the order.
    MoveDown,
    /// Move the selected job to the next queue.
    NextQueue,
    /// Select the job in this row. A mouse click gives it.
    Select(usize),
    /// Close the job list.
    Close,
}

impl JobListAction {
    /// A short description of the action for the help screen.
    pub fn description(&self) -> &'static str {
        match self {
            Self::Up => "Select the previous job.",
            Self::Down => "Select the next job.",
            Self::Home => "Select the first job.",
            Self::End => "Select the last job.",
            Self::Pause => "Pause the selected job, or continue it.",
            Self::Stop => "Stop the selected job. A job that waits leaves the list.",
            Self::MoveUp => "Move the selected job that waits one place up.",
            Self::MoveDown => "Move the selected job that waits one place down.",
            Self::NextQueue => "Move the selected job that waits to the next queue.",
            Self::Select(_) => "Select a job.",
            Self::Close => "Close the job list.",
        }
    }
}

/// The state of the job list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JobList {
    /// The number of the selected job.
    selected: Option<JobId>,
}

impl JobList {
    /// The index of the selected job in `jobs`. When the selected job
    /// ended, the result is the first job.
    pub fn index(&self, jobs: &[JobInfo]) -> Option<usize> {
        if jobs.is_empty() {
            return None;
        }
        Some(
            self.selected
                .and_then(|id| jobs.iter().position(|j| j.id == id))
                .unwrap_or(0),
        )
    }

    /// The number of the selected job.
    pub fn selected(&self, jobs: &[JobInfo]) -> Option<JobId> {
        self.index(jobs).map(|i| jobs[i].id)
    }

    /// Select the job at `index`. The index stays in the list.
    pub fn select(&mut self, jobs: &[JobInfo], index: usize) {
        self.selected = jobs
            .get(index.min(jobs.len().saturating_sub(1)))
            .map(|j| j.id);
    }

    /// Move the selection for a navigation action. Other actions do not
    /// change the selection.
    pub fn navigate(&mut self, jobs: &[JobInfo], action: JobListAction) {
        let i = self.index(jobs).unwrap_or(0);
        let last = jobs.len().saturating_sub(1);
        let to = match action {
            JobListAction::Up => i.saturating_sub(1),
            JobListAction::Down => (i + 1).min(last),
            JobListAction::Home => 0,
            JobListAction::End => last,
            JobListAction::Select(row) => row,
            _ => return,
        };
        self.select(jobs, to);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::ops::{Job, JobQueue, JobSpec, Placement};
    use std::path::PathBuf;

    fn queue() -> JobQueue {
        let mut q = JobQueue::default();
        for n in ["a", "b", "c"] {
            let job = Job {
                spec: JobSpec::MakeDir {
                    path: PathBuf::from("/nonexistent").join(n),
                },
                source_panel: None,
                select: None,
            };
            q.push_waiting(job, Placement::Queue(1));
        }
        q
    }

    #[test]
    fn navigation_stays_in_the_list() {
        let q = queue();
        let jobs = q.jobs();
        let mut l = JobList::default();
        assert_eq!(l.index(jobs), Some(0));
        l.navigate(jobs, JobListAction::Up);
        assert_eq!(l.index(jobs), Some(0));
        l.navigate(jobs, JobListAction::Down);
        l.navigate(jobs, JobListAction::Down);
        l.navigate(jobs, JobListAction::Down);
        assert_eq!(l.index(jobs), Some(2));
        l.navigate(jobs, JobListAction::Home);
        assert_eq!(l.index(jobs), Some(0));
        l.navigate(jobs, JobListAction::End);
        assert_eq!(l.selected(jobs), Some(jobs[2].id));
        l.navigate(jobs, JobListAction::Select(9));
        assert_eq!(l.index(jobs), Some(2));
        l.navigate(jobs, JobListAction::Pause);
        assert_eq!(l.index(jobs), Some(2));
    }

    #[test]
    fn selection_follows_the_job() {
        let q = queue();
        let jobs = q.jobs();
        let mut l = JobList::default();
        l.select(jobs, 1);
        let id = jobs[1].id;
        // The selection keeps the job number, not the row.
        let rest: Vec<_> = q.jobs().iter().filter(|j| j.id != jobs[0].id).collect();
        assert_eq!(rest[0].id, id);
        assert_eq!(l.selected(jobs), Some(id));
        assert_eq!(l.index(&[]), None);
    }
}
