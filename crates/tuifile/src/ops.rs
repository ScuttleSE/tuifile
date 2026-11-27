//! The job queue. It runs the file operations in the background.
//!
//! The queue runs one job at a time. The other jobs wait in a list. A
//! job runs in a blocking task. It sends [`JobEvent`] messages to the
//! event loop. When the job needs a decision, it sends a question and
//! waits for the answer.

use std::{
    collections::VecDeque,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use tokio::sync::{mpsc, oneshot};
use tuifile_core::Location;
use tuifile_core::entry::{Entry, EntryKind};
use tuifile_core::ops::{
    ConflictChoice, Control, CopyOptions, ErrorChoice, Handler, Mode, OpError, Options, PackFormat,
    Progress, Report, move_to_trash, run_combine, run_compare, run_delete, run_download,
    run_multi_rename, run_pack, run_secure_delete, run_split, run_transfer, run_upload,
    run_vfs_delete,
};
use tuifile_core::vfs::VfsError;

use crate::{app::AppEvent, panel::PanelId};

/// The time between two progress messages.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(50);

/// The time after which the progress dialog shows.
pub const PROGRESS_DELAY: Duration = Duration::from_millis(200);

/// The number of a job.
pub type JobId = u64;

/// The work of a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobSpec {
    /// Copy or move entries into a directory.
    Transfer {
        /// Copy or move.
        mode: Mode,
        /// The entries.
        sources: Vec<PathBuf>,
        /// The target directory.
        dest: PathBuf,
        /// Compare the BLAKE3 hashes after the copy.
        check_content: bool,
        /// The options of the copy dialog.
        copy: CopyOptions,
    },
    /// Copy entries from a VFS, for example an archive, into a local
    /// directory. A move removes the sources after the copy.
    Extract {
        /// Copy or move.
        mode: Mode,
        /// The entries.
        sources: Vec<Location>,
        /// The target directory.
        dest: PathBuf,
    },
    /// Copy or move entries from a VFS into a directory of a writable
    /// VFS, for example a server.
    Upload {
        /// Copy or move.
        mode: Mode,
        /// The entries.
        sources: Vec<Location>,
        /// The target directory.
        dest: Location,
    },
    /// Delete entries permanently in a writable VFS.
    VfsDelete {
        /// The entries.
        targets: Vec<Location>,
    },
    /// Make a directory in a writable VFS.
    VfsMakeDir {
        /// The new directory.
        path: Location,
    },
    /// Rename an entry in a writable VFS. The rename does not replace
    /// an entry.
    VfsRename {
        /// The entry.
        from: Location,
        /// The new path in the same VFS.
        to: PathBuf,
    },
    /// Pack entries into a new archive.
    Pack {
        /// The entries.
        sources: Vec<PathBuf>,
        /// The path of the archive.
        archive: PathBuf,
        /// The format of the archive.
        format: PackFormat,
    },
    /// Split a file into parts and write a checksum file.
    Split {
        /// The file.
        source: PathBuf,
        /// The directory of the parts.
        dest: PathBuf,
        /// The size of each part in bytes. The last part can be smaller.
        part_size: u64,
    },
    /// Combine the parts of a checksum file into one file.
    Combine {
        /// The checksum file.
        checksum: PathBuf,
        /// The directory of the new file.
        dest: PathBuf,
    },
    /// Write over the contents of the files, then delete them.
    SecureDelete {
        /// The entries.
        paths: Vec<PathBuf>,
        /// The number of passes.
        passes: u32,
    },
    /// Delete entries permanently.
    Delete {
        /// The entries.
        paths: Vec<PathBuf>,
    },
    /// Move entries to the trash.
    Trash {
        /// The entries.
        paths: Vec<PathBuf>,
    },
    /// Make a directory.
    MakeDir {
        /// The path of the new directory.
        path: PathBuf,
    },
    /// Rename an entry in its directory.
    Rename {
        /// The entry.
        from: PathBuf,
        /// The new path.
        to: PathBuf,
    },
    /// Rename many entries of one directory. A pair has the old name and
    /// the new name.
    MultiRename {
        /// The directory of the entries.
        dir: PathBuf,
        /// The old name and the new name of each entry.
        pairs: Vec<(OsString, OsString)>,
    },
    /// Compare the content of files with the same name in two directories.
    /// The job reads the files only.
    Compare {
        /// The left directory.
        left: Location,
        /// The right directory.
        right: Location,
        /// The name and the size of each file.
        names: Vec<(OsString, u64)>,
    },
}

impl JobSpec {
    /// A short name of the job for the progress dialog, for example "Copy".
    pub fn title(&self) -> &'static str {
        match self {
            JobSpec::Transfer {
                mode: Mode::Copy, ..
            } => "Copy",
            JobSpec::Transfer {
                mode: Mode::Move, ..
            } => "Move",
            JobSpec::Extract {
                mode: Mode::Copy, ..
            } => "Extract",
            JobSpec::Upload {
                mode: Mode::Copy, ..
            } => "Copy",
            JobSpec::Extract {
                mode: Mode::Move, ..
            }
            | JobSpec::Upload {
                mode: Mode::Move, ..
            } => "Move",
            JobSpec::VfsDelete { .. } => "Delete",
            JobSpec::VfsMakeDir { .. } => "Make directory",
            JobSpec::VfsRename { .. } => "Rename",
            JobSpec::Pack { .. } => "Pack",
            JobSpec::Split { .. } => "Split",
            JobSpec::Combine { .. } => "Combine",
            JobSpec::SecureDelete { .. } => "Secure delete",
            JobSpec::Delete { .. } => "Delete",
            JobSpec::Trash { .. } => "Trash",
            JobSpec::MakeDir { .. } => "Make directory",
            JobSpec::Rename { .. } => "Rename",
            JobSpec::MultiRename { .. } => "Multi-rename",
            JobSpec::Compare { .. } => "Compare",
        }
    }
}

/// A job with its context in the TUI.
#[derive(Debug, Clone)]
pub struct Job {
    /// The work.
    pub spec: JobSpec,
    /// The panel that started the job. The job removes its marks after success.
    pub source_panel: Option<PanelId>,
    /// The name to put the cursor on after the job, for example a new directory.
    pub select: Option<OsString>,
}

/// A question of a job to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    /// An error. The answer is an [`ErrorChoice`].
    Error(String),
    /// The target exists. The answer is a [`ConflictChoice`].
    Conflict {
        /// The source.
        src: PathBuf,
        /// The target that exists.
        dst: PathBuf,
        /// The size and the time of the source, as text.
        src_info: String,
        /// The size and the time of the target, as text.
        dst_info: String,
    },
}

/// The size and the modification time of an entry as text. The job
/// thread makes the text, thus the UI thread does not read the disk.
fn entry_info(p: &Path) -> String {
    match fs::symlink_metadata(p) {
        Ok(m) => {
            let time = m
                .modified()
                .map(|t| {
                    chrono::DateTime::<chrono::Local>::from(t)
                        .format("%Y-%m-%d %H:%M:%S")
                        .to_string()
                })
                .unwrap_or_default();
            if m.is_dir() {
                format!("directory, {time}")
            } else {
                format!("{} bytes, {time}", crate::ui::group_thousands(m.len()))
            }
        }
        Err(e) => e.to_string(),
    }
}

/// The size and the modification time of an entry of a VFS as text.
fn vfs_entry_info(e: &Entry) -> String {
    let time = chrono::DateTime::<chrono::Local>::from(e.mtime())
        .format("%Y-%m-%d %H:%M:%S")
        .to_string();
    if e.kind() == EntryKind::Dir {
        format!("directory, {time}")
    } else {
        format!("{} bytes, {time}", crate::ui::group_thousands(e.size()))
    }
}

/// The answer to a [`Question`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// The answer to [`Question::Error`].
    Error(ErrorChoice),
    /// The answer to [`Question::Conflict`].
    Conflict(ConflictChoice),
}

/// A message from a job to the event loop.
#[derive(Debug)]
pub enum JobEvent {
    /// New progress data.
    Progress {
        /// The job.
        id: JobId,
        /// The data.
        progress: Progress,
    },
    /// The job waits for a decision.
    Ask {
        /// The job.
        id: JobId,
        /// The question.
        question: Question,
        /// The channel for the answer. When it closes, the job stops.
        reply: oneshot::Sender<Answer>,
    },
    /// The job is complete.
    Done {
        /// The job.
        id: JobId,
        /// The result.
        report: Report,
    },
}

/// The handler that connects a runner to the event loop.
struct ChannelHandler {
    id: JobId,
    tx: mpsc::UnboundedSender<AppEvent>,
    last: Option<Instant>,
    finished_sent: bool,
}

impl ChannelHandler {
    fn ask(&mut self, question: Question) -> Option<Answer> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(AppEvent::Job(JobEvent::Ask {
                id: self.id,
                question,
                reply,
            }))
            .ok()?;
        rx.blocking_recv().ok()
    }
}

impl Handler for ChannelHandler {
    fn progress(&mut self, progress: &Progress) {
        let due = self.last.is_none_or(|t| t.elapsed() >= PROGRESS_INTERVAL);
        let finished = progress.bytes_total > 0 && progress.bytes_done >= progress.bytes_total;
        let first_finish = finished && !self.finished_sent;
        if due || first_finish {
            self.finished_sent |= finished;
            self.last = Some(Instant::now());
            let _ = self.tx.send(AppEvent::Job(JobEvent::Progress {
                id: self.id,
                progress: progress.clone(),
            }));
        }
    }

    fn error(&mut self, error: &OpError) -> ErrorChoice {
        tracing::warn!("job {}: {error}", self.id);
        match self.ask(Question::Error(error.to_string())) {
            Some(Answer::Error(c)) => c,
            _ => ErrorChoice::Stop,
        }
    }

    fn conflict(&mut self, src: &Path, dst: &Path) -> ConflictChoice {
        let q = Question::Conflict {
            src: src.to_path_buf(),
            dst: dst.to_path_buf(),
            src_info: entry_info(src),
            dst_info: entry_info(dst),
        };
        match self.ask(q) {
            Some(Answer::Conflict(c)) => c,
            _ => ConflictChoice::Stop,
        }
    }

    fn conflict_entries(
        &mut self,
        src: &Path,
        src_entry: &Entry,
        dst: &Path,
        dst_entry: &Entry,
    ) -> ConflictChoice {
        let q = Question::Conflict {
            src: src.to_path_buf(),
            dst: dst.to_path_buf(),
            src_info: vfs_entry_info(src_entry),
            dst_info: vfs_entry_info(dst_entry),
        };
        match self.ask(q) {
            Some(Answer::Conflict(c)) => c,
            _ => ConflictChoice::Stop,
        }
    }
}

/// Run `op` until it succeeds or the user skips or stops. For the jobs
/// with one operation.
fn single(
    h: &mut ChannelHandler,
    ctl: &Control,
    mut op: impl FnMut() -> Result<(), OpError>,
) -> Report {
    let mut report = Report::default();
    loop {
        if ctl.is_stopped() {
            report.stopped = true;
            return report;
        }
        match op() {
            Ok(()) => {
                report.done = 1;
                return report;
            }
            Err(e) => match h.error(&e) {
                ErrorChoice::Retry => {}
                ErrorChoice::Skip | ErrorChoice::SkipAll => {
                    report.skipped = 1;
                    return report;
                }
                ErrorChoice::Stop => {
                    report.stopped = true;
                    return report;
                }
            },
        }
    }
}

/// Make a closure that converts a VFS error to an `OpError`.
fn vfs_op_error(op: &'static str, path: &Path) -> impl FnOnce(VfsError) -> OpError {
    let path = path.to_path_buf();
    move |e| match e {
        VfsError::Exists(p) => OpError::Exists(p),
        e => OpError::Io {
            op,
            path,
            source: std::io::Error::other(e.to_string()),
        },
    }
}

fn rename_no_replace(from: &Path, to: &Path) -> Result<(), OpError> {
    tuifile_core::ops::rename_no_replace(from, to)?;
    if let Some(dir) = to.parent() {
        sync_logged(dir);
    }
    Ok(())
}

/// Call `fsync` on a directory after an operation that is complete. A
/// retry of the operation is not possible, thus only log an error.
fn sync_logged(dir: &Path) {
    if let Err(e) = tuifile_core::ops::sync_dir(dir) {
        tracing::warn!("{e}");
    }
}

/// Move entries to the trash one by one. A failed entry asks for a decision.
fn trash_all(h: &mut ChannelHandler, paths: &[PathBuf], ctl: &Control) -> Report {
    let mut report = Report::default();
    let mut progress = Progress {
        files_total: paths.len(),
        ..Progress::default()
    };
    let mut skip_all = false;
    for p in paths {
        if ctl.is_stopped() {
            report.stopped = true;
            break;
        }
        progress.current = p.clone();
        h.progress(&progress);
        loop {
            let e = match move_to_trash(p) {
                Ok(_) => {
                    report.done += 1;
                    break;
                }
                Err(e) => e,
            };
            let choice = if skip_all {
                ErrorChoice::Skip
            } else {
                h.error(&e)
            };
            match choice {
                ErrorChoice::Retry => continue,
                ErrorChoice::SkipAll => skip_all = true,
                ErrorChoice::Skip => {}
                ErrorChoice::Stop => report.stopped = true,
            }
            report.skipped += 1;
            break;
        }
        if report.stopped {
            break;
        }
        progress.files_done += 1;
    }
    h.progress(&progress);
    report
}

fn run_job(spec: &JobSpec, ctl: &Control, h: &mut ChannelHandler) -> Report {
    match spec {
        JobSpec::Transfer {
            mode,
            sources,
            dest,
            check_content,
            copy,
        } => {
            let opts = Options {
                mode: *mode,
                check_content: *check_content,
                copy: copy.clone(),
            };
            run_transfer(sources, dest, opts, ctl, h)
        }
        JobSpec::Extract {
            mode,
            sources,
            dest,
        } => {
            // The job runs in a blocking task of the runtime.
            let rt = tokio::runtime::Handle::current();
            run_download(&rt, sources, dest, *mode, ctl, h)
        }
        JobSpec::Upload {
            mode,
            sources,
            dest,
        } => {
            let rt = tokio::runtime::Handle::current();
            run_upload(&rt, sources, dest, *mode, ctl, h)
        }
        JobSpec::VfsDelete { targets } => {
            let rt = tokio::runtime::Handle::current();
            run_vfs_delete(&rt, targets, ctl, h)
        }
        JobSpec::VfsMakeDir { path } => {
            let rt = tokio::runtime::Handle::current();
            single(h, ctl, || {
                rt.block_on(path.vfs.create_dir(&path.path))
                    .map_err(vfs_op_error("make", &path.path))
            })
        }
        JobSpec::VfsRename { from, to } => {
            let rt = tokio::runtime::Handle::current();
            single(h, ctl, || {
                rt.block_on(from.vfs.rename(&from.path, to, false))
                    .map_err(vfs_op_error("rename", &from.path))
            })
        }
        JobSpec::Pack {
            sources,
            archive,
            format,
        } => run_pack(sources, archive, *format, ctl, h),
        JobSpec::Split {
            source,
            dest,
            part_size,
        } => run_split(source, dest, *part_size, ctl, h),
        JobSpec::Combine { checksum, dest } => run_combine(checksum, dest, ctl, h),
        JobSpec::SecureDelete { paths, passes } => run_secure_delete(paths, *passes, ctl, h),
        JobSpec::Delete { paths } => run_delete(paths, ctl, h),
        JobSpec::Trash { paths } => trash_all(h, paths, ctl),
        JobSpec::MakeDir { path } => single(h, ctl, || {
            fs::create_dir(path).map_err(OpError::io("make", path))?;
            if let Some(dir) = path.parent() {
                sync_logged(dir);
            }
            Ok(())
        }),
        JobSpec::Rename { from, to } => single(h, ctl, || rename_no_replace(from, to)),
        JobSpec::Compare { left, right, names } => {
            // The job runs in a blocking task of the runtime.
            let rt = tokio::runtime::Handle::current();
            run_compare(&rt, left, right, names, ctl, h)
        }
        JobSpec::MultiRename { dir, pairs } => match run_multi_rename(dir, pairs, h, ctl) {
            Ok(report) => report,
            Err(e) => {
                // Only the last `fsync` can fail. The renames are complete.
                h.error(&e);
                Report {
                    stopped: true,
                    ..Report::default()
                }
            }
        },
    }
}

/// The job that runs now.
#[derive(Debug)]
pub struct Running {
    /// The number of the job.
    pub id: JobId,
    /// The job.
    pub job: Job,
    /// The last progress data.
    pub progress: Progress,
    /// The time of the start.
    pub started: Instant,
    /// The question that waits for an answer.
    pub question: Option<Question>,
    reply: Option<oneshot::Sender<Answer>>,
    ctl: Control,
}

impl Running {
    /// True when the progress dialog must show.
    pub fn show_progress(&self) -> bool {
        self.question.is_none() && self.started.elapsed() >= PROGRESS_DELAY
    }
}

/// The job queue.
#[derive(Debug, Default)]
pub struct JobQueue {
    running: Option<Running>,
    waiting: VecDeque<(JobId, Job)>,
    next_id: JobId,
}

impl JobQueue {
    /// The job that runs now.
    pub fn running(&self) -> Option<&Running> {
        self.running.as_ref()
    }

    /// The number of jobs that wait.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// True when no job runs and no job waits.
    pub fn is_idle(&self) -> bool {
        self.running.is_none() && self.waiting.is_empty()
    }

    /// Add a job. Start it when no other job runs. Return its number.
    pub fn push(&mut self, job: Job, tx: &mpsc::UnboundedSender<AppEvent>) -> JobId {
        self.next_id += 1;
        let id = self.next_id;
        self.waiting.push_back((id, job));
        self.start_next(tx);
        id
    }

    fn start_next(&mut self, tx: &mpsc::UnboundedSender<AppEvent>) {
        if self.running.is_some() {
            return;
        }
        let Some((id, job)) = self.waiting.pop_front() else {
            return;
        };
        let ctl = Control::new();
        let spec = job.spec.clone();
        let task_ctl = ctl.clone();
        let tx2 = tx.clone();
        tracing::info!("job {id} start: {spec:?}");
        tokio::task::spawn_blocking(move || {
            let mut h = ChannelHandler {
                id,
                tx: tx2.clone(),
                last: None,
                finished_sent: false,
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_job(&spec, &task_ctl, &mut h)
            }));
            let report = result.unwrap_or_else(|_| {
                tracing::error!("job {id} panicked");
                Report {
                    stopped: true,
                    ..Report::default()
                }
            });
            let _ = tx2.send(AppEvent::Job(JobEvent::Done { id, report }));
        });
        self.running = Some(Running {
            id,
            job,
            progress: Progress::default(),
            started: Instant::now(),
            question: None,
            reply: None,
            ctl,
        });
    }

    /// Ask the running job to stop. A question that waits gets no answer.
    /// The job takes a closed channel as the answer "stop". The next job
    /// in the list starts after the stop. Use [`JobQueue::stop_all`] to
    /// stop all jobs.
    pub fn stop(&mut self) {
        if let Some(r) = &mut self.running {
            r.ctl.stop();
            r.question = None;
            r.reply = None;
        }
    }

    /// Remove the jobs that wait and stop the running job.
    pub fn stop_all(&mut self) {
        self.waiting.clear();
        self.stop();
    }

    /// Send the answer to the question of the running job.
    pub fn answer(&mut self, answer: Answer) {
        if let Some(r) = &mut self.running {
            r.question = None;
            if let Some(reply) = r.reply.take() {
                let _ = reply.send(answer);
            }
        }
    }

    /// Use a message of a job. Return the job and its report when the job is complete.
    pub fn handle(
        &mut self,
        event: JobEvent,
        tx: &mpsc::UnboundedSender<AppEvent>,
    ) -> Option<(Job, Report)> {
        match event {
            JobEvent::Progress { id, progress } => {
                if let Some(r) = self.running.as_mut().filter(|r| r.id == id) {
                    r.progress = progress;
                }
                None
            }
            JobEvent::Ask {
                id,
                question,
                reply,
            } => {
                match self.running.as_mut().filter(|r| r.id == id) {
                    Some(r) if !r.ctl.is_stopped() => {
                        r.question = Some(question);
                        r.reply = Some(reply);
                    }
                    // Dropping `reply` stops the job.
                    _ => {}
                }
                None
            }
            JobEvent::Done { id, report } => {
                let r = self.running.take_if(|r| r.id == id)?;
                tracing::info!("job {id} done: {report:?}");
                self.start_next(tx);
                Some((r.job, report))
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn job(spec: JobSpec) -> Job {
        Job {
            spec,
            source_panel: Some(0),
            select: None,
        }
    }

    /// Run the queue until a job is complete. `answer` gives the answers.
    async fn run_until_done(
        q: &mut JobQueue,
        tx: &mpsc::UnboundedSender<AppEvent>,
        rx: &mut mpsc::UnboundedReceiver<AppEvent>,
        mut answer: impl FnMut(&mut JobQueue, &Question),
    ) -> (Job, Report) {
        loop {
            let Some(AppEvent::Job(ev)) = rx.recv().await else {
                continue;
            };
            if let Some(done) = q.handle(ev, tx) {
                return done;
            }
            if let Some(question) = q.running().and_then(|r| r.question.clone()) {
                answer(q, &question);
            }
        }
    }

    #[test]
    fn multi_rename_title() {
        let spec = JobSpec::MultiRename {
            dir: PathBuf::from("/d"),
            pairs: Vec::new(),
        };
        assert_eq!(spec.title(), "Multi-rename");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn multi_rename_job_swaps_names() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a"), b"A").unwrap();
        fs::write(d.path().join("b"), b"B").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut q = JobQueue::default();
        q.push(
            job(JobSpec::MultiRename {
                dir: d.path().to_path_buf(),
                pairs: vec![("a".into(), "b".into()), ("b".into(), "a".into())],
            }),
            &tx,
        );
        let (_, report) = run_until_done(&mut q, &tx, &mut rx, |_, _| {}).await;
        assert_eq!(report.done, 2);
        assert!(report.left.is_empty());
        assert_eq!(fs::read(d.path().join("a")).unwrap(), b"B");
        assert_eq!(fs::read(d.path().join("b")).unwrap(), b"A");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn compare_job_reports_the_different_files() {
        let (l, r) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (n, a, b) in [("x", "1", "1"), ("y", "1", "2")] {
            fs::write(l.path().join(n), a).unwrap();
            fs::write(r.path().join(n), b).unwrap();
        }
        let spec = JobSpec::Compare {
            left: Location::local(l.path()),
            right: Location::local(r.path()),
            names: vec![("x".into(), 1), ("y".into(), 1)],
        };
        assert_eq!(spec.title(), "Compare");
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut q = JobQueue::default();
        q.push(job(spec), &tx);
        let (_, report) = run_until_done(&mut q, &tx, &mut rx, |_, _| {}).await;
        assert_eq!(report.differ, vec![1]);
        assert_eq!((report.done, report.errors), (2, 0));
        assert!(!report.stopped);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn copy_job_asks_on_conflict_and_runs_next_job() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("s"), d.path().join("t"));
        fs::create_dir_all(&dst).unwrap();
        fs::write(&src, b"new").unwrap();
        fs::write(dst.join("s"), b"old").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut q = JobQueue::default();
        q.push(
            job(JobSpec::Transfer {
                mode: Mode::Copy,
                sources: vec![src.clone()],
                dest: dst.clone(),
                check_content: true,
                copy: CopyOptions::default(),
            }),
            &tx,
        );
        q.push(
            job(JobSpec::MakeDir {
                path: d.path().join("new-dir"),
            }),
            &tx,
        );
        assert_eq!(q.waiting(), 1);
        let mut asked = Vec::new();
        let (done, report) = run_until_done(&mut q, &tx, &mut rx, |q, question| {
            asked.push(question.clone());
            q.answer(Answer::Conflict(ConflictChoice::Overwrite));
        })
        .await;
        assert_eq!(done.spec.title(), "Copy");
        assert_eq!(report.done, 1);
        assert!(matches!(asked[..], [Question::Conflict { .. }]));
        assert_eq!(fs::read(dst.join("s")).unwrap(), b"new");
        // The second job starts after the first job.
        assert!(q.running().is_some());
        let (_, report) = run_until_done(&mut q, &tx, &mut rx, |_, _| {}).await;
        assert_eq!(report.done, 1);
        assert!(d.path().join("new-dir").is_dir());
        assert!(q.is_idle());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn stop_during_question_stops_job_and_keeps_files() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("s"), d.path().join("t"));
        fs::create_dir_all(&dst).unwrap();
        fs::write(&src, b"new").unwrap();
        fs::write(dst.join("s"), b"old").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut q = JobQueue::default();
        q.push(
            job(JobSpec::Transfer {
                mode: Mode::Move,
                sources: vec![src.clone()],
                dest: dst.clone(),
                check_content: false,
                copy: CopyOptions::default(),
            }),
            &tx,
        );
        let (_, report) = run_until_done(&mut q, &tx, &mut rx, |q, _| q.stop()).await;
        assert!(report.stopped);
        assert_eq!(fs::read(&src).unwrap(), b"new");
        assert_eq!(fs::read(dst.join("s")).unwrap(), b"old");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn rename_does_not_replace() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut q = JobQueue::default();
        q.push(
            job(JobSpec::Rename {
                from: a.clone(),
                to: b.clone(),
            }),
            &tx,
        );
        let mut errors = 0;
        let (_, report) = run_until_done(&mut q, &tx, &mut rx, |q, question| {
            assert!(matches!(question, Question::Error(_)));
            errors += 1;
            q.answer(Answer::Error(ErrorChoice::Skip));
        })
        .await;
        assert_eq!((errors, report.skipped), (1, 1));
        assert_eq!(fs::read(&b).unwrap(), b"b");
        assert!(a.exists());
    }
}
