# Handoff 0074: Job queue, part 2

## Goal

Milestone 16: the job list, pause and continue, the order of jobs, more
than one queue and jobs that run at the same time. Then prepare UAT 21.

## Commits

- `5b7dc49` ops: Add pause and continue to the job control
- `c2729c9` ops: Run jobs at the same time and in more than one queue
- `7b97f39` jobs: Add the job list dialog
- `abe637a` dialog: Add the button "Add to queue"
- docs: Describe the job queue and the job list
- `a5118a4` xtask: Add large files for the job queue test to demo-dir
- jobs: Close the question dialog of a stopped job
- `3831b3d` docs: Record the limits of the job queue

## State

`tuifile_core::ops::Control` has `pause`, `resume` and `is_paused`.
`is_stopped` waits while the job is paused. `is_stop_set` does not wait.

`crates/tuifile/src/ops.rs`: `JobQueue` keeps all jobs in one list.
Each job has a `Placement`: `Now` or `Queue(1..=9)`. A queue runs one
job at a time. Each job takes a place on its device in the blocking
task (`Slots`, `device_key`). The config key `jobs_per_device` gives the
number of places. The default is 2.

`crates/tuifile/src/joblist.rs` and `ui::draw_job_list`: F12 opens the
job list. The keymap `Keymap::job_list` gives the keys. One question
dialog shows at a time. `App::show_question` closes the dialogs of jobs
without a question.

The dialogs of copy, move, delete and trash have the button "Add to
queue". It gives queue 1.

## Review

An Opus subagent reviewed the commits. It found one bug: a stopped job
kept its question dialog. The fix is in this milestone. The other
points are limits. `docs/PLAN.md`, section "Job queue", records them.

## Open problems

- The job queue does not lock files. Two jobs on the same files can
  conflict. An overwrite can replace a file of a different job.
- A paused job keeps its place on the device.
- The field of the target pattern does not select its text when it
  gets the focus (from 0071).
- In terminal mode without Wayland, a copy to the clipboard shows an
  error (from 0071).

## Next step

UAT 21: the user tests milestone 16 with `docs/uat/21-job-queue-2.md`.
Write each problem as a task in the UAT document and fix it. When the
user approves, start milestone 17.

## Files to read

- `docs/uat/21-job-queue-2.md`.
- `docs/PLAN.md`: the sections "Job queue" and "Job list".
- `crates/tuifile/src/ops.rs` and `crates/tuifile/src/joblist.rs`.
