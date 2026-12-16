# Handoff 0114: Review group N

## Goal

Fix group N of `docs/REVIEW-22.md` (issues 85 and 86) on
`fix/review-22-sync-3`. Open one PR.

## Commits

- `f831d5a` sync: Do not count a gone directory as a skip (fixes #85)
- `adb90ab` instance: Wait for an answer before a socket is active (fixes #86)
- `f74efb8` instance: Pause between checks and bind outside the UI (refs #86)
- This handoff.
- `c5bb489` instance: Stop bind at its limit when the queue is full (fixes #95)
- The update of this handoff after review 1.

## State

Issue 85: `dir_state` gives three states. A deleted directory that is
gone after the preview gives no skip. The test
`flat_directory_delete_of_a_gone_directory_is_not_a_skip` failed before
the fix with one skip.

Issue 86: the server answers a check connection with `ok`.
`Server::bind` takes a socket as active only after an answer. Without
an answer, it waits 100 ms and connects again for a maximum of 3
seconds. Then it gives `None`. The test
`bind_waits_for_a_copy_of_an_old_socket` failed before the fix. The
tests `bind_keeps_an_active_instance` and
`bind_keeps_a_server_that_does_not_answer` check that `bind` does not
replace an instance. The last test failed with 598 connections when
the pause was removed. The app calls `Server::bind` in a blocking task.

The Opus review approved the fixes. The commit `f74efb8` applies its two
medium findings. All checks pass.

Review 1 found issue 95. A full queue of an old socket blocked the
connect of `Server::bind` with no limit. Now `bind` connects without a
wait. A full queue is the same as a check without an answer. The test
`bind_stops_at_its_limit_when_the_queue_is_full` failed before the fix
because `bind` did not stop in 5 seconds. The tests of issues 75 and 86
stop the copy with an event and not with `sleep 0.3`. The Opus review
approved the fix.

## Open problems

- Issue 93: `remove_empty_dir` does not count a directory that stays as a skip.
- An older tuifile does not answer the check. A new tuifile then waits 3 seconds in a task and does not take the socket.
- Issue 92 (group O) remains open.
- UAT 18 is pending.

## Next step

The independent reviewer reviews the PR of group N again from `c5bb489`. Use
`docs/handoff/0112-reviewer.md` and the reviewer instructions in
`docs/REVIEW-22.md`. After the merge, do group O on
`fix/review-22-upload-3`.

## Files to read

- `docs/REVIEW-22.md`: The procedures and the table of group N.
- `crates/tuifile-core/src/ops/sync.rs`: `delete_dir` and `dir_state`.
- `crates/tuifile-core/src/instance.rs`: `Server::bind`, `answers` and the tests.
- `crates/tuifile/src/app.rs`: `start_instance_socket`.
