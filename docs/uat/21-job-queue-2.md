# UAT 21: Job queue, part 2

| Subject | Value |
|---|---|
| Milestone | 16. Job queue, part 2 |
| Commit | `3831b3d` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat --big 4096
    target/release/tuifile /tmp/tuifile-uat

The directory `jobs/` has `a.bin`, `b.bin` and `c.bin` with 1 GiB each,
and the empty directories `t1/`, `t2/` and `t3/`. When a copy ends too
fast, make the demo directory again with a larger value for `--big`.

Open `jobs/` in the left panel. Open `jobs/t1/` in the right panel.
Make the left panel active.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Push F5 on `a.bin`. | The dialog has four buttons: "OK", "OK and check", "Start now" and "Cancel". | |
| 2 | Push Enter. Then copy `b.bin` to `t2` and `c.bin` to `t3` with Enter. Push F12. | The job list opens with the title "Jobs". Three rows show "queue 1". Only the first job runs. The other jobs show "waits". Each job starts when the job before it ends. | |
| 3 | Wait until the jobs end. | The rows leave the list. The list shows "No jobs.". Esc closes the list. | |
| 4 | Delete the copies. Copy `a.bin` to `t1`, `b.bin` to `t2` and `c.bin` to `t3` with "Start now" (Tab to the button, or a click). Push F12 immediately. | The rows show "now". Two jobs run. The third job shows "waits for device". It starts when one of the other jobs ends. | |
| 5 | Delete the copies. Copy `a.bin`, `b.bin` and `c.bin` to `t1`, `t2` and `t3` with Enter. Push F12. | Three rows show "queue 1". Only the first job runs. | |
| 6 | Select the third job. Push Ctrl+Up. | The third job moves one row up. The selection stays on it. Push `+` to move it down again. | |
| 7 | Select a job that waits. Push Q. | The placement changes to "queue 2" and the job starts immediately. Each push of Q selects the next placement. | |
| 8 | Push Ctrl+Up or Q on a job that runs. | The job does not move. The status bar shows "The job started. Only a job that waits can move". | |
| 9 | Select a job that runs. Push Space. | The state changes to "paused" in a muted color. The percent does not change. | |
| 10 | Push Space again. | The state changes to "runs". The job continues from the same position. | |
| 11 | Select a job that waits. Push Delete. | The job leaves the list. Its file is not in the target directory. | |
| 12 | Pause a job that runs. Push Delete on it. | The job stops in less than one second. The target directory has no part file and no incomplete file. | |
| 13 | Copy `a.bin` to `t1` and `b.bin` to `t2` again, so that the targets exist. Start the two jobs with "Start now" in less than 2 seconds. | One conflict dialog shows. After the answer, the conflict dialog of the other job shows. | |
| 14 | Wait until no job runs. Start two copies with "OK". Do not push a key. | After 0.2 seconds, the progress dialog of the first copy shows. It shows "1 more job. F12 shows the job list.". The button "Stop" stops only the first copy. Then the second copy starts. | |
| 15 | Push F8 on a file. Push Shift+F8 on a second file. | The trash dialog and the delete dialog have the button "Start now". "OK" and "Delete" put the job in queue 1. N runs the job immediately. | |
| 16 | Set `jobs_per_device = 1` in `~/.config/tuifile/config.toml`. Do not stop tuifile. Start two copies with "Start now". | The second copy shows "waits for device" until the first copy ends. Remove the key after the test. | |
| 17 | Set `jobs_per_device = 0`. | The config error dialog shows the key `jobs_per_device`. Remove the key after the test. | |
| 18 | Start a copy. Pause it in the job list. Push F10 and confirm the quit. | tuifile stops in less than one second. The target directory has no part file. | |
| 19 | Push F1. Type `job`. | The help screen has the group "Job list" with the keys of tests 6 to 12. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the job list update smoothly? Do the panels stay fast while three jobs run? | |
| Layout | Are the columns of the job list clear? Is the hint line useful? | |
| Colors | Are the states easy to see: runs, paused, waits and asks? | |
| Keys | Are the keys of the job list easy to use? Do you prefer different keys? | |

## Other notes

The user: a job queue must queue the jobs, one after another. Before
the change, each job started immediately.

## Changes from this UAT

| No. | Task | Commit | State |
|---|---|---|---|
| C1 | Put each new job at the end of queue 1. Replace the button "Add to queue" with "Start now". | `d5bdaf0` | Done |
