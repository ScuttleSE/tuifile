//! The job queue. It runs the file operations in the background.
//!
//! A job runs immediately or waits in one of the queues. A queue runs
//! one job at a time. A limit for each device stops too many jobs on one
//! disk or one server. A job runs in a blocking task. It sends [`JobEvent`] messages to the
//! event loop. When the job needs a decision, it sends a question and
//! waits for the answer.

use std::{
    collections::HashMap,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use tokio::sync::{mpsc, oneshot};
use tuifile_core::Location;
use tuifile_core::entry::{Entry, EntryKind};
use tuifile_core::ops::{
    ConflictChoice, Control, CopyOptions, ErrorChoice, Handler, Mode, OpError, Options, PackFormat,
    Progress, Report, SyncJob, move_to_trash, run_combine, run_compare, run_delete, run_download,
    run_multi_rename, run_pack, run_secure_delete, run_split, run_sync, run_transfer, run_upload,
    run_vfs_delete,
};
use tuifile_core::vfs::VfsError;

use crate::{app::AppEvent, panel::TabId};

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
    /// Copy and delete entries to make two directory trees equal. The
    /// copies come before the deletes.
    Sync {
        /// The roots, the rows of the sync plan and the options.
        job: Box<SyncJob>,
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
            JobSpec::Sync { .. } => "Sync",
        }
    }
}

/// A job with its context in the TUI.
#[derive(Debug, Clone)]
pub struct Job {
    /// The work.
    pub spec: JobSpec,
    /// The tab that started the job. The job removes its marks after success.
    pub source: Option<JobSource>,
    /// The name to put the cursor on after the job, for example a new directory.
    pub select: Option<OsString>,
}

/// A question of a job to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    /// An error. The answer is an [`ErrorChoice`].
    Error(String),
    /// A copy failed or the user skipped it. The answer is an
    /// [`Answer::DeleteAnyway`]: true for "Delete anyway", false for
    /// "Stop". Only the sync job asks.
    DeleteAnyway(String),
    /// An entry of a sync delete changed after the tree walk. The answer
    /// is an [`Answer::Conflict`]. "Overwrite" means "Delete".
    DeleteChanged {
        /// The entry to delete.
        path: PathBuf,
        /// The size and the time at the tree walk, as text.
        walked_info: String,
        /// The size and the time now, as text.
        now_info: String,
    },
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
    /// The answer to [`Question::DeleteAnyway`].
    DeleteAnyway(bool),
}

/// A message from a job to the event loop.
#[derive(Debug)]
pub enum JobEvent {
    /// The job got a place on its device and starts its work.
    Started {
        /// The job.
        id: JobId,
    },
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

    fn delete_changed(&mut self, path: &Path, walked: &Entry, now: &Entry) -> ConflictChoice {
        let q = Question::DeleteChanged {
            path: path.to_path_buf(),
            walked_info: vfs_entry_info(walked),
            now_info: vfs_entry_info(now),
        };
        match self.ask(q) {
            Some(Answer::Conflict(c)) => c,
            _ => ConflictChoice::Stop,
        }
    }

    fn confirm_delete(&mut self, problems: usize) -> bool {
        let text = format!(
            "{problems} copies failed or the user skipped them. A delete can remove the only \
             good copy of an entry."
        );
        matches!(
            self.ask(Question::DeleteAnyway(text)),
            Some(Answer::DeleteAnyway(true))
        )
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
        JobSpec::Sync { job } => {
            let rt = tokio::runtime::Handle::current();
            run_sync(&rt, job, ctl, h)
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

/// The number of queues. The job list shows them as queue 1 to queue 9.
pub const QUEUES: u8 = 9;

/// The place of a job in the job queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// The job starts immediately, together with the other jobs.
    Now,
    /// The job waits in a queue. A queue runs one job at a time. The
    /// value is 1 to [`QUEUES`].
    Queue(u8),
}

impl Placement {
    /// A short text for the job list, for example "now" or "queue 2".
    pub fn label(self) -> String {
        match self {
            Placement::Now => "now".to_string(),
            Placement::Queue(n) => format!("queue {n}"),
        }
    }

    /// The next placement in the order: now, queue 1, ..., queue 9, now.
    pub fn next(self) -> Self {
        match self {
            Placement::Now => Placement::Queue(1),
            Placement::Queue(n) if n >= QUEUES => Placement::Now,
            Placement::Queue(n) => Placement::Queue(n + 1),
        }
    }
}

/// The state of a job in the job list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    /// The job waits in its queue. It did not start.
    Waiting,
    /// The job started. It waits for a free place on its device.
    Blocked,
    /// The job runs.
    Running,
    /// The job is paused.
    Paused,
    /// The job waits for an answer of the user.
    Asks,
    /// The job got the stop signal. It did not end yet.
    Stopping,
}

impl JobState {
    /// A short text for the job list.
    pub fn label(self) -> &'static str {
        match self {
            JobState::Waiting => "waits",
            JobState::Blocked => "waits for device",
            JobState::Running => "runs",
            JobState::Paused => "paused",
            JobState::Asks => "asks",
            JobState::Stopping => "stops",
        }
    }
}

/// The tab that started a job, and the location of the tab at that time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobSource {
    /// The number of the tab.
    pub tab: TabId,
    /// The location of the tab when the job started.
    pub location: Location,
}

/// A job in the job queue.
#[derive(Debug)]
pub struct JobInfo {
    /// The number of the job.
    pub id: JobId,
    /// The job.
    pub job: Job,
    /// The place of the job.
    pub placement: Placement,
    /// The last progress data.
    pub progress: Progress,
    /// The time of the start, or of the push for a job that waits.
    pub started: Instant,
    /// The question that waits for an answer.
    pub question: Option<Question>,
    reply: Option<oneshot::Sender<Answer>>,
    /// The control of a job that started. `None` for a job that waits.
    ctl: Option<Control>,
    /// True after the job got a place on its device.
    active: bool,
}

impl JobInfo {
    /// True when the job started.
    pub fn is_started(&self) -> bool {
        self.ctl.is_some()
    }

    /// The state of the job.
    pub fn state(&self) -> JobState {
        let Some(ctl) = &self.ctl else {
            return JobState::Waiting;
        };
        if self.question.is_some() {
            JobState::Asks
        } else if ctl.is_stop_set() {
            JobState::Stopping
        } else if ctl.is_paused() {
            JobState::Paused
        } else if !self.active {
            JobState::Blocked
        } else {
            JobState::Running
        }
    }

    /// True when the progress dialog must show.
    pub fn show_progress(&self) -> bool {
        self.is_started() && self.question.is_none() && self.started.elapsed() >= PROGRESS_DELAY
    }

    /// The progress in percent.
    pub fn percent(&self) -> u64 {
        let p = &self.progress;
        p.bytes_done
            .saturating_mul(100)
            .checked_div(p.bytes_total)
            .or_else(|| {
                (p.files_done * 100)
                    .checked_div(p.files_total)
                    .map(|n| n as u64)
            })
            .unwrap_or(0)
            .min(100)
    }
}

/// The places for jobs on each device. A job takes a place before it
/// does its work and gives it back at the end.
#[derive(Debug)]
struct Slots {
    used: Mutex<HashMap<String, usize>>,
    free: Condvar,
    limit: AtomicUsize,
}

impl Slots {
    fn new(limit: usize) -> Self {
        Self {
            used: Mutex::new(HashMap::new()),
            free: Condvar::new(),
            limit: AtomicUsize::new(limit.max(1)),
        }
    }

    fn set_limit(&self, limit: usize) {
        self.limit.store(limit.max(1), Ordering::Relaxed);
        self.free.notify_all();
    }

    /// Wait for a place on the device `key`. Return `None` when the job
    /// gets the stop signal before it gets a place.
    fn acquire<'a>(&'a self, key: &str, ctl: &Control) -> Option<SlotGuard<'a>> {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if ctl.is_stop_set() {
                return None;
            }
            let n = used.get(key).copied().unwrap_or(0);
            if n < self.limit.load(Ordering::Relaxed) {
                used.insert(key.to_string(), n + 1);
                return Some(SlotGuard {
                    slots: self,
                    key: key.to_string(),
                });
            }
            // The timeout lets the job see a stop signal.
            used = self
                .free
                .wait_timeout(used, Duration::from_millis(100))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

struct SlotGuard<'a> {
    slots: &'a Slots,
    key: String,
}

impl Drop for SlotGuard<'_> {
    fn drop(&mut self) {
        let mut used = self
            .slots
            .used
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(n) = used.get_mut(&self.key) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                used.remove(&self.key);
            }
        }
        self.slots.free.notify_all();
    }
}

/// The device of a local entry: the device of the path, or of its
/// nearest parent that exists. A link gives the device of the link.
/// Use this function when the job changes the entry itself.
fn local_device(path: &Path) -> String {
    device_of(path, false)
}

/// The device of a local destination: the device of the path, or of
/// its nearest parent that exists. A link gives the device of its
/// target, because the job writes into the target.
fn dest_device(path: &Path) -> String {
    device_of(path, true)
}

fn device_of(path: &Path, follow: bool) -> String {
    use std::os::unix::fs::MetadataExt;
    let mut cur = Some(path);
    while let Some(p) = cur {
        let meta = if follow {
            // A broken link gives the device of the link.
            fs::metadata(p).or_else(|_| fs::symlink_metadata(p))
        } else {
            fs::symlink_metadata(p)
        };
        if let Ok(m) = meta {
            return format!("dev:{}", m.dev());
        }
        cur = p.parent();
    }
    "dev:?".to_string()
}

/// The device of a new file that the job writes as a temporary file in
/// the parent directory and then renames. A link at the path gives the
/// device of the parent, because the rename replaces the link.
fn file_dest_device(path: &Path) -> String {
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dest_device(dir),
        _ => dest_device(Path::new(".")),
    }
}

/// The device of a location. A remote location gives its server.
fn location_device(loc: &Location) -> String {
    if let Some(url) = loc.vfs.url() {
        return format!("url:{url}");
    }
    dest_device(&loc.local_anchor().path)
}

/// The device of a location that the job changes itself. A local link
/// gives the device of the link.
fn entry_location_device(loc: &Location) -> String {
    if loc.is_local() {
        return local_device(&loc.path);
    }
    location_device(loc)
}

/// The device on which a job does its main work. The job runs in a
/// blocking task, thus this function can read the disk.
fn device_key(spec: &JobSpec) -> String {
    match spec {
        JobSpec::Transfer { dest, .. }
        | JobSpec::Extract { dest, .. }
        | JobSpec::Split { dest, .. }
        | JobSpec::Combine { dest, .. } => dest_device(dest),
        JobSpec::Upload { dest, .. } => location_device(dest),
        JobSpec::VfsDelete { targets } => targets
            .first()
            .map_or_else(|| "dev:?".to_string(), entry_location_device),
        JobSpec::VfsMakeDir { path } => location_device(path),
        JobSpec::VfsRename { from, .. } => entry_location_device(from),
        JobSpec::Pack { archive, .. } => file_dest_device(archive),
        JobSpec::SecureDelete { paths, .. }
        | JobSpec::Delete { paths }
        | JobSpec::Trash { paths } => paths
            .first()
            .map_or_else(|| "dev:?".to_string(), |p| local_device(p)),
        JobSpec::MakeDir { path } => dest_device(path),
        JobSpec::Rename { from, .. } => local_device(from),
        JobSpec::MultiRename { dir, .. } => dest_device(dir),
        JobSpec::Compare { left, .. } => location_device(left),
        JobSpec::Sync { job } => {
            use tuifile_core::sync::SyncAction;
            // The target is the right side, also for the direction Both.
            let left_only =
                job.rows
                    .iter()
                    .any(|r| matches!(r.action, SyncAction::CopyLeft | SyncAction::DeleteLeft))
                    && !job.rows.iter().any(|r| {
                        matches!(r.action, SyncAction::CopyRight | SyncAction::DeleteRight)
                    });
            location_device(if left_only { &job.left } else { &job.right })
        }
    }
}

/// The job queue.
///
/// The list keeps the jobs in their order. A job with [`Placement::Now`]
/// starts immediately. A queue starts its first job that waits when no
/// other job of the queue runs. Each job that started takes a place on
/// its device. When all places of the device are in use, the job waits.
#[derive(Debug)]
pub struct JobQueue {
    jobs: Vec<JobInfo>,
    next_id: JobId,
    slots: Arc<Slots>,
}

impl Default for JobQueue {
    fn default() -> Self {
        Self {
            jobs: Vec::new(),
            next_id: 0,
            slots: Arc::new(Slots::new(usize::from(
                tuifile_core::config::DEFAULT_JOBS_PER_DEVICE,
            ))),
        }
    }
}

impl JobQueue {
    /// All jobs in their order.
    pub fn jobs(&self) -> &[JobInfo] {
        &self.jobs
    }

    /// The job with the number `id`.
    pub fn get(&self, id: JobId) -> Option<&JobInfo> {
        self.jobs.iter().find(|j| j.id == id)
    }

    fn get_mut(&mut self, id: JobId) -> Option<&mut JobInfo> {
        self.jobs.iter_mut().find(|j| j.id == id)
    }

    /// The first job that started. The progress dialog shows it.
    pub fn running(&self) -> Option<&JobInfo> {
        self.jobs.iter().find(|j| j.is_started())
    }

    /// The number of jobs that started.
    pub fn started(&self) -> usize {
        self.jobs.iter().filter(|j| j.is_started()).count()
    }

    /// The number of jobs that wait.
    pub fn waiting(&self) -> usize {
        self.jobs.iter().filter(|j| !j.is_started()).count()
    }

    /// True when no job runs and no job waits.
    pub fn is_idle(&self) -> bool {
        self.jobs.is_empty()
    }

    /// Set the limit of jobs that run at the same time on one device.
    pub fn set_device_limit(&self, limit: usize) {
        self.slots.set_limit(limit);
    }

    /// Add a job at the end of the list. Start it when its placement
    /// permits it. Return its number.
    pub fn push(
        &mut self,
        job: Job,
        placement: Placement,
        tx: &mpsc::UnboundedSender<AppEvent>,
    ) -> JobId {
        self.next_id += 1;
        let id = self.next_id;
        self.jobs.push(JobInfo {
            id,
            job,
            placement,
            progress: Progress::default(),
            started: Instant::now(),
            question: None,
            reply: None,
            ctl: None,
            active: false,
        });
        self.schedule(tx);
        id
    }

    /// Add a job that waits. The job does not start. For tests without
    /// a runtime.
    #[cfg(test)]
    pub fn push_waiting(&mut self, job: Job, placement: Placement) -> JobId {
        self.next_id += 1;
        let id = self.next_id;
        self.jobs.push(JobInfo {
            id,
            job,
            placement,
            progress: Progress::default(),
            started: Instant::now(),
            question: None,
            reply: None,
            ctl: None,
            active: false,
        });
        id
    }

    /// Start each job that waits and that its placement permits.
    fn schedule(&mut self, tx: &mpsc::UnboundedSender<AppEvent>) {
        let mut busy = [false; QUEUES as usize + 1];
        for j in &self.jobs {
            if let (Placement::Queue(n), true) = (j.placement, j.is_started()) {
                busy[usize::from(n)] = true;
            }
        }
        for i in 0..self.jobs.len() {
            if self.jobs[i].is_started() {
                continue;
            }
            match self.jobs[i].placement {
                Placement::Now => {}
                Placement::Queue(n) => {
                    if std::mem::replace(&mut busy[usize::from(n)], true) {
                        continue;
                    }
                }
            }
            self.start(i, tx);
        }
    }

    fn start(&mut self, index: usize, tx: &mpsc::UnboundedSender<AppEvent>) {
        let slots = Arc::clone(&self.slots);
        let j = &mut self.jobs[index];
        let ctl = Control::new();
        let (id, spec, task_ctl, tx2) = (j.id, j.job.spec.clone(), ctl.clone(), tx.clone());
        tracing::info!("job {id} start: {spec:?}");
        tokio::task::spawn_blocking(move || {
            let mut h = ChannelHandler {
                id,
                tx: tx2.clone(),
                last: None,
                finished_sent: false,
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let key = device_key(&spec);
                let Some(_slot) = slots.acquire(&key, &task_ctl) else {
                    return Report {
                        stopped: true,
                        ..Report::default()
                    };
                };
                let _ = tx2.send(AppEvent::Job(JobEvent::Started { id }));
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
        j.ctl = Some(ctl);
        j.started = Instant::now();
    }

    /// Stop a job. A job that started gets the stop signal. A question
    /// that waits gets no answer. The job takes a closed channel as the
    /// answer "stop". A job that waits leaves the list.
    pub fn stop(&mut self, id: JobId, tx: &mpsc::UnboundedSender<AppEvent>) {
        let Some(i) = self.jobs.iter().position(|j| j.id == id) else {
            return;
        };
        let j = &mut self.jobs[i];
        match &j.ctl {
            Some(ctl) => {
                ctl.stop();
                j.question = None;
                j.reply = None;
            }
            None => {
                tracing::info!("job {id} removed before its start");
                self.jobs.remove(i);
                self.schedule(tx);
            }
        }
    }

    /// Remove the jobs that wait and stop the jobs that started.
    pub fn stop_all(&mut self) {
        self.jobs.retain(|j| j.is_started());
        for j in &mut self.jobs {
            if let Some(ctl) = &j.ctl {
                ctl.stop();
            }
            j.question = None;
            j.reply = None;
        }
    }

    /// Pause a job that runs, or continue a paused job. A job that waits
    /// does not change. Return true when the job is paused after the call.
    pub fn toggle_pause(&mut self, id: JobId) -> bool {
        let Some(ctl) = self.get(id).and_then(|j| j.ctl.as_ref()) else {
            return false;
        };
        if ctl.is_paused() {
            ctl.resume();
            false
        } else {
            ctl.pause();
            true
        }
    }

    /// Move a job that waits one place up (`-1`) or down (`1`) in the
    /// list of the jobs that wait. Return true when the job moved.
    pub fn move_job(
        &mut self,
        id: JobId,
        delta: isize,
        tx: &mpsc::UnboundedSender<AppEvent>,
    ) -> bool {
        let Some(i) = self.jobs.iter().position(|j| j.id == id && !j.is_started()) else {
            return false;
        };
        let other = if delta < 0 {
            self.jobs[..i].iter().rposition(|j| !j.is_started())
        } else {
            self.jobs[i + 1..]
                .iter()
                .position(|j| !j.is_started())
                .map(|k| i + 1 + k)
        };
        let Some(k) = other else {
            return false;
        };
        self.jobs.swap(i, k);
        self.schedule(tx);
        true
    }

    /// Change the placement of a job that waits. Return true when the
    /// placement changed.
    pub fn set_placement(
        &mut self,
        id: JobId,
        placement: Placement,
        tx: &mpsc::UnboundedSender<AppEvent>,
    ) -> bool {
        let Some(j) = self.get_mut(id).filter(|j| !j.is_started()) else {
            return false;
        };
        j.placement = placement;
        self.schedule(tx);
        true
    }

    /// The first job that waits for an answer.
    pub fn question(&self) -> Option<(JobId, &Question)> {
        self.jobs
            .iter()
            .find_map(|j| j.question.as_ref().map(|q| (j.id, q)))
    }

    /// Send the answer to the question of a job.
    pub fn answer(&mut self, id: JobId, answer: Answer) {
        if let Some(j) = self.get_mut(id) {
            j.question = None;
            if let Some(reply) = j.reply.take() {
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
            JobEvent::Started { id } => {
                if let Some(j) = self.get_mut(id) {
                    j.active = true;
                    j.started = Instant::now();
                }
                None
            }
            JobEvent::Progress { id, progress } => {
                if let Some(j) = self.get_mut(id) {
                    j.progress = progress;
                }
                None
            }
            JobEvent::Ask {
                id,
                question,
                reply,
            } => {
                match self.get_mut(id) {
                    Some(j) if j.ctl.as_ref().is_some_and(|c| !c.is_stop_set()) => {
                        j.question = Some(question);
                        j.reply = Some(reply);
                    }
                    // Dropping `reply` stops the job.
                    _ => {}
                }
                None
            }
            JobEvent::Done { id, report } => {
                let i = self.jobs.iter().position(|j| j.id == id)?;
                let j = self.jobs.remove(i);
                tracing::info!("job {id} done: {report:?}");
                self.schedule(tx);
                Some((j.job, report))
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
            source: None,
            select: None,
        }
    }

    /// Run the queue until a job is complete. `answer` gives the answers.
    async fn run_until_done(
        q: &mut JobQueue,
        tx: &mpsc::UnboundedSender<AppEvent>,
        rx: &mut mpsc::UnboundedReceiver<AppEvent>,
        mut answer: impl FnMut(&mut JobQueue, JobId, &Question),
    ) -> (Job, Report) {
        loop {
            let Some(AppEvent::Job(ev)) = rx.recv().await else {
                continue;
            };
            if let Some(done) = q.handle(ev, tx) {
                return done;
            }
            if let Some((id, question)) = q.question().map(|(i, q)| (i, q.clone())) {
                answer(q, id, &question);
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
            Placement::Now,
            &tx,
        );
        let (_, report) = run_until_done(&mut q, &tx, &mut rx, |_, _, _| {}).await;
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
        q.push(job(spec), Placement::Now, &tx);
        let (_, report) = run_until_done(&mut q, &tx, &mut rx, |_, _, _| {}).await;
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
            Placement::Queue(1),
            &tx,
        );
        q.push(
            job(JobSpec::MakeDir {
                path: d.path().join("new-dir"),
            }),
            Placement::Queue(1),
            &tx,
        );
        assert_eq!(q.waiting(), 1);
        let mut asked = Vec::new();
        let (done, report) = run_until_done(&mut q, &tx, &mut rx, |q, id, question| {
            asked.push(question.clone());
            q.answer(id, Answer::Conflict(ConflictChoice::Overwrite));
        })
        .await;
        assert_eq!(done.spec.title(), "Copy");
        assert_eq!(report.done, 1);
        assert!(matches!(asked[..], [Question::Conflict { .. }]));
        assert_eq!(fs::read(dst.join("s")).unwrap(), b"new");
        // The second job starts after the first job.
        assert!(q.running().is_some());
        let (_, report) = run_until_done(&mut q, &tx, &mut rx, |_, _, _| {}).await;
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
        let tx2 = tx.clone();
        let mut q = JobQueue::default();
        q.push(
            job(JobSpec::Transfer {
                mode: Mode::Move,
                sources: vec![src.clone()],
                dest: dst.clone(),
                check_content: false,
                copy: CopyOptions::default(),
            }),
            Placement::Now,
            &tx,
        );
        let (_, report) = run_until_done(&mut q, &tx, &mut rx, |q, id, _| {
            q.stop(id, &tx2);
        })
        .await;
        assert!(report.stopped);
        assert_eq!(fs::read(&src).unwrap(), b"new");
        assert_eq!(fs::read(dst.join("s")).unwrap(), b"old");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sync_job_asks_before_the_deletes_after_a_failed_copy() {
        use tuifile_core::compare::Method;
        use tuifile_core::sync::{Direction, SyncOptions, WalkOptions, plan, walk};
        for agree in [false, true] {
            let (l, r) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            fs::write(l.path().join("a"), b"new").unwrap();
            fs::write(l.path().join("b"), b"bb").unwrap();
            fs::write(r.path().join("extra"), b"x").unwrap();
            let (left, right) = (Location::local(l.path()), Location::local(r.path()));
            let wo = WalkOptions::default();
            let ctl = Control::new();
            let tl = walk(left.vfs.clone(), l.path(), &wo, &ctl).await.unwrap();
            let tr = walk(right.vfs.clone(), r.path(), &wo, &ctl).await.unwrap();
            let o = SyncOptions {
                method: Method::Size,
                direction: Direction::LeftToRight,
                delete: true,
            };
            let plan = plan(&tl, &tr, &o);
            // The copy of `a` fails because its source is gone.
            fs::remove_file(l.path().join("a")).unwrap();
            let spec = JobSpec::Sync {
                job: Box::new(plan.job(left, right, false, wo)),
            };
            assert_eq!(spec.title(), "Sync");
            let (tx, mut rx) = mpsc::unbounded_channel();
            let mut q = JobQueue::default();
            q.push(job(spec), Placement::Now, &tx);
            let mut asked = Vec::new();
            let (_, report) = run_until_done(&mut q, &tx, &mut rx, |q, id, question| {
                asked.push(question.clone());
                match question {
                    Question::Error(_) => q.answer(id, Answer::Error(ErrorChoice::Skip)),
                    Question::DeleteAnyway(_) => q.answer(id, Answer::DeleteAnyway(agree)),
                    Question::Conflict { .. } | Question::DeleteChanged { .. } => unreachable!(),
                }
            })
            .await;
            assert!(matches!(asked.last(), Some(Question::DeleteAnyway(_))));
            assert_eq!(report.stopped, !agree);
            assert_eq!(r.path().join("extra").exists(), !agree);
            assert_eq!(fs::read(r.path().join("b")).unwrap(), b"bb");
        }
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
            Placement::Now,
            &tx,
        );
        let mut errors = 0;
        let (_, report) = run_until_done(&mut q, &tx, &mut rx, |q, id, question| {
            assert!(matches!(question, Question::Error(_)));
            errors += 1;
            q.answer(id, Answer::Error(ErrorChoice::Skip));
        })
        .await;
        assert_eq!((errors, report.skipped), (1, 1));
        assert_eq!(fs::read(&b).unwrap(), b"b");
        assert!(a.exists());
    }

    fn mkdir(d: &Path, name: &str) -> Job {
        job(JobSpec::MakeDir { path: d.join(name) })
    }

    fn ids(q: &JobQueue) -> Vec<(JobId, bool)> {
        q.jobs().iter().map(|j| (j.id, j.is_started())).collect()
    }

    /// Two files of 16 MiB with the same content for a compare job.
    fn compare_spec(l: &Path, r: &Path) -> JobSpec {
        let data = vec![7u8; 16 << 20];
        fs::write(l.join("big"), &data).unwrap();
        fs::write(r.join("big"), &data).unwrap();
        JobSpec::Compare {
            left: Location::local(l),
            right: Location::local(r),
            names: vec![("big".into(), data.len() as u64)],
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn jobs_now_start_together_and_queues_wait() {
        let d = tempfile::tempdir().unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut q = JobQueue::default();
        let a = q.push(mkdir(d.path(), "a"), Placement::Now, &tx);
        let b = q.push(mkdir(d.path(), "b"), Placement::Now, &tx);
        let c = q.push(mkdir(d.path(), "c"), Placement::Queue(1), &tx);
        let e = q.push(mkdir(d.path(), "e"), Placement::Queue(1), &tx);
        let f = q.push(mkdir(d.path(), "f"), Placement::Queue(2), &tx);
        // A queue runs one job at a time. Different queues run together.
        assert_eq!(
            ids(&q),
            vec![(a, true), (b, true), (c, true), (e, false), (f, true)]
        );
        assert_eq!((q.started(), q.waiting()), (4, 1));
        while !q.is_idle() {
            let Some(AppEvent::Job(ev)) = rx.recv().await else {
                continue;
            };
            if let Some((done, _)) = q.handle(ev, &tx)
                && done.spec
                    == (JobSpec::MakeDir {
                        path: d.path().join("c"),
                    })
            {
                // The next job of queue 1 starts after the first job.
                assert!(q.get(e).is_some_and(JobInfo::is_started));
            }
        }
        for n in ["a", "b", "c", "e", "f"] {
            assert!(d.path().join(n).is_dir(), "{n}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn order_placement_and_stop_of_jobs_that_wait() {
        let (l, r) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let spec = compare_spec(l.path(), r.path());
        let d = tempfile::tempdir().unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut q = JobQueue::default();
        let first = q.push(job(spec), Placement::Queue(1), &tx);
        q.toggle_pause(first);
        let a = q.push(mkdir(d.path(), "a"), Placement::Queue(1), &tx);
        let b = q.push(mkdir(d.path(), "b"), Placement::Queue(1), &tx);
        let c = q.push(mkdir(d.path(), "c"), Placement::Queue(1), &tx);
        // A job that started does not move. A job that waits moves.
        assert!(!q.move_job(first, 1, &tx));
        assert!(!q.move_job(a, -1, &tx));
        assert!(q.move_job(c, -1, &tx));
        assert!(q.move_job(c, 1, &tx));
        assert!(q.move_job(c, -1, &tx));
        let order: Vec<JobId> = q.jobs().iter().map(|j| j.id).collect();
        assert_eq!(order, vec![first, a, c, b]);
        // A stop of a job that waits removes it. Its directory is not made.
        q.stop(a, &tx);
        assert!(q.get(a).is_none());
        // A new placement starts the job when the placement permits it.
        assert!(q.set_placement(b, Placement::Queue(2), &tx));
        assert!(q.get(b).is_some_and(JobInfo::is_started));
        assert!(!q.set_placement(b, Placement::Queue(3), &tx));
        assert!(q.get(c).is_some_and(|j| !j.is_started()));
        q.stop_all();
        assert_eq!(q.waiting(), 0);
        assert!(!d.path().join("a").exists());
        assert!(!d.path().join("c").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pause_holds_the_job_until_continue() {
        let (l, r) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let spec = compare_spec(l.path(), r.path());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut q = JobQueue::default();
        let id = q.push(job(spec), Placement::Now, &tx);
        assert!(q.toggle_pause(id));
        let timeout = tokio::time::sleep(Duration::from_millis(300));
        tokio::pin!(timeout);
        loop {
            tokio::select! {
                () = &mut timeout => break,
                ev = rx.recv() => {
                    if let Some(AppEvent::Job(ev)) = ev {
                        assert!(q.handle(ev, &tx).is_none(), "a paused job ended");
                    }
                }
            }
        }
        assert_eq!(q.get(id).map(JobInfo::state), Some(JobState::Paused));
        assert!(!q.toggle_pause(id));
        let (_, report) = run_until_done(&mut q, &tx, &mut rx, |_, _, _| {}).await;
        assert_eq!((report.done, report.errors), (1, 0));
        assert!(!report.stopped);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn stop_ends_a_paused_job() {
        let (l, r) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let spec = compare_spec(l.path(), r.path());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut q = JobQueue::default();
        let id = q.push(job(spec), Placement::Now, &tx);
        q.toggle_pause(id);
        q.stop(id, &tx);
        let (_, report) = run_until_done(&mut q, &tx, &mut rx, |_, _, _| {}).await;
        assert!(report.stopped);
        assert!(q.is_idle());
    }

    #[test]
    fn device_slots_obey_the_limit() {
        let slots = Arc::new(Slots::new(1));
        let ctl = Control::new();
        let first = slots.acquire("dev:1", &ctl).unwrap();
        // A different device has its own places.
        let other = slots.acquire("dev:2", &ctl).unwrap();
        let (s2, c2) = (Arc::clone(&slots), ctl.clone());
        let t = std::thread::spawn(move || {
            let start = Instant::now();
            let got = s2.acquire("dev:1", &c2).is_some();
            (got, start.elapsed())
        });
        std::thread::sleep(Duration::from_millis(100));
        drop(first);
        let (got, waited) = t.join().unwrap();
        assert!(got);
        assert!(waited >= Duration::from_millis(90), "{waited:?}");
        drop(other);
        assert!(slots.used.lock().unwrap().is_empty());
    }

    #[test]
    fn device_slots_stop_and_limit_change() {
        let slots = Arc::new(Slots::new(1));
        let ctl = Control::new();
        let _first = slots.acquire("dev:1", &ctl).unwrap();
        let stop = Control::new();
        stop.stop();
        assert!(slots.acquire("dev:1", &stop).is_none());
        slots.set_limit(2);
        assert!(slots.acquire("dev:1", &ctl).is_some());
    }

    #[test]
    fn device_key_uses_the_nearest_parent() {
        let d = tempfile::tempdir().unwrap();
        let a = local_device(&d.path().join("x/y/z"));
        assert_eq!(a, local_device(d.path()));
        assert!(a.starts_with("dev:"));
    }

    #[test]
    fn device_key_follows_a_destination_link() {
        // `/proc` is on a different device than the temporary directory.
        let d = tempfile::tempdir().unwrap();
        let target = Path::new("/proc");
        if local_device(target) == local_device(d.path()) {
            return;
        }
        let link = d.path().join("link");
        std::os::unix::fs::symlink(target, &link).unwrap();
        let transfer = |dest: PathBuf| JobSpec::Transfer {
            mode: Mode::Copy,
            sources: vec![d.path().join("a")],
            dest,
            check_content: false,
            copy: CopyOptions::default(),
        };
        let direct = device_key(&transfer(target.to_path_buf()));
        assert_ne!(direct, device_key(&transfer(d.path().to_path_buf())));
        assert_eq!(device_key(&transfer(link.clone())), direct);
        assert_eq!(
            device_key(&JobSpec::MakeDir {
                path: link.join("new")
            }),
            direct
        );
        // A delete removes the link itself, on the device of the link.
        assert_eq!(
            device_key(&JobSpec::Delete {
                paths: vec![link.clone()]
            }),
            local_device(d.path())
        );
    }

    #[test]
    fn device_key_of_a_file_destination_and_a_local_link() {
        // `/proc` is on a different device than the temporary directory.
        let d = tempfile::tempdir().unwrap();
        let other = Path::new("/proc");
        let here = local_device(d.path());
        if local_device(other) == here {
            return;
        }
        let file_link = d.path().join("file-link");
        std::os::unix::fs::symlink("/proc/version", &file_link).unwrap();
        let dir_link = d.path().join("dir-link");
        std::os::unix::fs::symlink(other, &dir_link).unwrap();
        // Pack writes a temporary file in the parent and renames it.
        let pack = |archive: PathBuf| JobSpec::Pack {
            sources: vec![d.path().join("a")],
            archive,
            format: PackFormat::Zip,
        };
        assert_eq!(device_key(&pack(file_link.clone())), here);
        assert_eq!(
            device_key(&pack(dir_link.join("x.zip"))),
            local_device(other)
        );
        // Split and Combine write into the directory that a link gives.
        let split = JobSpec::Split {
            source: d.path().join("a"),
            dest: dir_link.clone(),
            part_size: 1,
        };
        assert_eq!(device_key(&split), local_device(other));
        let combine = JobSpec::Combine {
            checksum: d.path().join("a.sha256"),
            dest: dir_link.clone(),
        };
        assert_eq!(device_key(&combine), local_device(other));
        // VfsDelete and VfsRename change the local link itself.
        for link in [&file_link, &dir_link] {
            let loc = Location::local(link);
            let delete = JobSpec::VfsDelete {
                targets: vec![loc.clone()],
            };
            assert_eq!(device_key(&delete), here);
            let rename = JobSpec::VfsRename {
                from: loc,
                to: d.path().join("new"),
            };
            assert_eq!(device_key(&rename), here);
        }
    }

    #[test]
    fn placement_order() {
        assert_eq!(Placement::Now.next(), Placement::Queue(1));
        assert_eq!(Placement::Queue(1).next(), Placement::Queue(2));
        assert_eq!(Placement::Queue(QUEUES).next(), Placement::Now);
        assert_eq!(Placement::Queue(3).label(), "queue 3");
    }
}
