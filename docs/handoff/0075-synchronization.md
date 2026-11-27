# Handoff 0075: Synchronization of directories

## Goal

Milestone 17: the synchronization of directories. Then prepare UAT 22.

## Commits

- `20cb77a` docs: Design the synchronization of directories
- `d62aa83` sync: Add the tree walk, the filter and the sync plan
- `f60318d` ops: Add the sync job
- `84e9f9a` ops: Run the sync job in the job queue
- `663a47f` ops: Do not follow a link at the root of a sync delete
- `90c6a1c` ops: Ask a delete question for a changed sync entry
- `7f22d7c` docs: Record the sync limits and complete step 17.3
- `708b58f` sync: Add a counter to the tree walk
- `e485f97` xtask: Add sync test data to demo-dir
- `d524bc9` sync: Add the sync dialog and the preview

## State

`tuifile-core/src/sync.rs` has the tree walk, the filter and the pure
sync plan. `tuifile-core/src/ops/sync.rs` has the sync job. The job
does all copies before the deletes. It reads the metadata of each
target again before it replaces or deletes the target. A delete of a
directory removes only the entries that the tree walk found.

`tuifile/src/syncview.rs` has the preview. Ctrl+F2 opens the sync
dialog. `JobSpec::Sync` runs the job in the job queue. An Opus model
reviewed steps 17.2 and 17.3. It found one bug and the fix is in
`663a47f`.

## Open problems

- During the job, the progress dialog covers the preview. After the
  job, the cursor and the marks go back to the start.
- The size in the confirm dialog counts only files.
- A stop of the content compare stops the full sync.
- Nobody did a manual check of the dialog and the preview before the
  UAT.
- The sync does not check when one root is in the other root.
  Examine this case during the UAT.
- The test of a pause in a sync job is missing.

## Next step

UAT 22: the user tests milestone 17 with
`docs/uat/22-synchronization.md`. Write each problem as a task in the
UAT document and fix it. The user must also answer the questions Q1
to Q3. When the user approves, start milestone 18.

## Files to read

- `docs/uat/22-synchronization.md`: the tests and the questions.
- `docs/PLAN.md`: the section "Synchronization".
- `crates/tuifile/src/syncview.rs` and
  `crates/tuifile-core/src/ops/sync.rs`.
