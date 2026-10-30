# Handoff 0039: Step 9.6, the directory compare

## Goal

Add Shift+F2 to `tuifile`. The directory compare marks the different
entries in the two panels. The methods are Time, Size and Content.

## Commits

- `e85d89d` core: Add the directory compare and the content job
- `ecc87ed` ops: Add the compare job to the job queue
- `da7140e` panel: Add replace_marks and the state of a settled tab
- `3f56b85` tuifile: Add the directory compare on Shift+F2

## State

Step 9.6 is complete. All checks pass. The Opus review of the job
queue change is open. No UAT is ready. The UAT of milestone 9 comes
after step 9.7.

- `tuifile_core::compare` has the pure function `compare(left, right,
  method) -> Diff`. `Diff` has `left`, `right` (indices to mark) and
  `pairs` (files with the same size that need a content compare). The
  module doc lists the rules. A file and a directory with the same name
  mark both sides. A symbolic link is an entry. Two links are equal when
  the targets have the same text. The cost is linear (hash map). A test
  uses 100,000 entries.
- `tuifile_core::ops::run_compare` reads the file pairs through the VFS
  and compares the bytes block by block (256 KiB). It stops at the first
  different block. It does not use BLAKE3: a hash cannot stop early.
  `docs/PLAN.md` ("Directory compare") tells this. A read error counts in
  `Report::errors`, puts the index in `Report::differ` and does not stop
  the job. The job does not call `Handler::error`. The report has two
  new fields: `differ` and `errors`.
- `JobSpec::Compare { left, right, names }` has the title "Compare". It
  calls `run_compare` in the blocking task. It shows progress with bytes
  and files. F12 and the stop button work as for other jobs.
- `Tab` has `generation()`, `is_settled()`, `entries_shared()` and
  `replace_marks(&[usize])`. `replace_marks` removes all marks and marks
  only the entries that show (the filter and the hidden entries apply).
- `Action::Compare` (config name `compare`) is bound to Shift+F2. A test
  in `window/keys.rs` checks that window mode keeps the Shift modifier.
- `crates/tuifile/src/compare.rs` has `CompareRun`, `Marks`, `merge` and
  `summary`. `App` has `compare: Option<CompareRun>`.
  - `open_compare` needs both tabs settled and no compare that runs. It
    opens a dialog (`Purpose::Compare`, `COMPARE_BUTTONS`: Time, Size,
    Content, Cancel). The keys are t, s, o and c.
  - `start_compare` runs `compare` in `spawn_blocking` with shared
    entries (`Arc`). It sends `AppEvent::Compared`.
  - `compare_diff_ready` checks the generations. For Content with pairs
    it pushes the job. Otherwise it applies the result.
  - `compare_job_done` merges `Report::differ` and applies the marks. A
    stopped job leaves the marks as they are. The job does not reload the
    panels.
  - A changed generation gives "Compare: a directory changed. Compare
    again". Old marks stay in this case.
  - Both panels with the same location: marks go away. The status bar
    shows "The directories are equal".
  - Status texts: "Compare: N marked left, M marked right", with ", K not
    readable" for errors. "The directories are equal" when no entry gets
    a mark.

Tests cover:

- table tests in the core,
- five job tests with files,
- a job test in the queue,
- a panel test,
- nine app tests. They cover size, time, content, an unreadable file,
  equal directories, the same directory, a change during the compare,
  a panel that loads and the filter.

## Open problems

- The Opus review of `JobSpec::Compare` and `run_compare` is not done.
- The status text counts the marks that the panels set. Entries that the
  filter or the hidden setting hide are not counted. The text does not
  tell that entries are hidden.
- The compare does not use `Handler::error`. A read error does not show
  its text. Only the count shows. The log of the app has no entry
  because the core has no `tracing`.
- A watcher reload during the compare cancels it. The user must start it
  again.
- The key bar does not show a label for Shift+F2.
- Entries with the same name twice in one list are not a case. The
  function uses the last one.

## Next step

Step 9.7 of milestone 9. Add Alt+Q, the preview panel, in `tuifile`.
Read the section "Preview panel" in `docs/PLAN.md`. The state file keeps
the state of the preview panel. The step is complete when the checks
pass. Then prepare UAT 09 (`docs/uat/09-search-rename-compare.md`).

## Files to read

- `docs/PLAN.md`: the sections "Preview panel" and "Directory compare".
- `crates/tuifile/src/app.rs`: the actions, the overlays and the state.
- `crates/tuifile/src/ui.rs`: the drawing of the panels.
- `crates/tuifile/src/state.rs`: the state file.
- `docs/glossary.md`: the terms.
