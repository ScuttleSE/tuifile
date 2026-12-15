# Instructions for agents

## Project

tuifile is a file manager for Linux. It has two panels and uses
the keys of Double Commander. tuifile shows its panels in a Wayland
window. The option `--terminal` shows them in a terminal. A second
program, tuifile-view, shows files in a Wayland window.

## Start of a session

Read these documents first. Do not read other files until the task
needs them.

1. This file.
2. `docs/STATUS.md`: the current milestone and the latest handoff.
3. The latest handoff in `docs/handoff/`.

Read `docs/PLAN.md` for the architecture. Use the terms in
`docs/glossary.md`. Read `docs/RELEASE.md` when the task changes the
release.

Install the Git hooks one time in each clone:

    ln -sf ../../scripts/pre-commit .git/hooks/pre-commit
    ln -sf ../../scripts/pre-push .git/hooks/pre-push

## Handoffs

Do one step in each session. A step is one part of a milestone.

Stop and write a handoff when one of these conditions is true:

- The step is complete.
- The context is large, for example after you read many files or after
  a long search for a bug.

Write the handoff in `docs/handoff/NNNN-<name>.md`. Use the next number.
Use `docs/handoff/TEMPLATE.md`. Include this data:

- The goal of the step.
- The commits of the step.
- The current state of the code.
- The open problems.
- The next step. Write it so that a new agent can start it.
- The files that the next agent must read.

Update `docs/STATUS.md` so that it points to the new handoff. Commit and
push with `cargo xtask push`. Keep five handoffs in `docs/handoff/`. Move older handoffs to
`docs/handoff/archive/`.

Give searches and large reads to a subagent. Keep only its summary.

## UAT

A UAT (user acceptance test) is a test of the look and feel by the
user. A milestone is complete only when the user approves its UAT.

Prepare a UAT at these times:

- At the end of each milestone.
- At the end of a step that changes the look of the TUI or the viewer,
  for example a new dialog or a new theme.

Do these steps:

1. Make sure that all checks pass and that all commits are pushed with
   `cargo xtask push`.
2. Write `docs/uat/NN-<name>.md`. Use the next number. Use
   `docs/uat/TEMPLATE.md`.
3. Write tests that the user can do in 15 minutes or less. Tell what
   the user must do and what the user must see. Include the speed, the
   layout, the colors and the keys.
4. Write a handoff. Set the UAT as the next step in `docs/STATUS.md`.
5. Commit and push with `cargo xtask push`. Then stop and tell the user that the UAT is ready.
   Do not start the next step.

After the UAT, the user writes the results in the UAT document or in
the conversation. Then do these steps:

1. Write each problem as a task in the UAT document, in the section
   "Changes from this UAT".
2. Fix the problems. Commit each fix alone.
3. When the user approves, set the result to "Approved". Then the
   milestone is complete.

`cargo xtask demo-dir <path>` makes a directory with test data for the
UAT. Add new types of test data when a milestone needs them.

## Workspace

| Crate | Function |
|---|---|
| `crates/tuifile` | The TUI file manager (ratatui, crossterm, tokio). |
| `crates/tuifile-view` | The viewer (egui, Wayland). |
| `crates/tuifile-core` | Shared code: VFS, file type detection, themes, IPC. |
| `xtask` | Tools for development, for example `doclint`. |

## Code rules

- Do not do file system operations in the UI thread. Use the job queue.
- Send each key through the keymap as an action. Do not read keys
  directly in a widget.
- Use a location (a VFS and a path) for each path.
- Use pure Rust crates when possible. Use an external tool only when
  no Rust crate can do the work. Do not use crates with an AGPL or GPL
  license.
- Do not use `unwrap()` or `expect()` in code that is not a test, unless
  a comment tells why the operation cannot fail.
- Send logs to a file with `tracing`. Do not write to stdout or stderr
  while the TUI is active.

## Speed and integrity

The program must be fast and smooth. A file operation must never cause a
loss of data. Integrity is more important than speed.

- Obey the targets and rules in "Speed and response" in
  `docs/PLAN.md`. Do not make a benchmark slower by more than 10
  percent.
- Obey all rules in "Integrity of files" in `docs/PLAN.md`. Write each
  file to a temporary file first. Rename it only after `fsync`.
- Do not remove a source file before the copy is complete.
- Write a test for each integrity rule that a change touches.
- Ask the Opus model to review each change to the job queue and to the
  copy and move code.

## Checks

Do these checks before each push. All checks must pass. The hook
`pre-push` does all the checks. The hook `pre-commit` does only the fast
checks: `fmt`, `clippy` and `doclint`. It does not do the Rust checks
when a commit changes only documents.

    cargo fmt --all
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace
    cargo xtask doclint
    cargo deny check

Run `cargo test` for the changed crate before each commit.

The check `cargo deny check` is optional. The hook `pre-push` skips it
when `cargo-deny` is not installed or when the advisory database is not
available. Install the tool with `cargo install cargo-deny --locked`.

Write tests for new logic. Test the logic in `tuifile-core` and in the
state code. Do not test the drawing code unless a test is easy.

## Documentation

Write all documentation in ASD-STE100 (Simplified Technical English).
This rule applies to:

- the files in `docs/`, `README.md` and this file,
- the doc comments (`///` and `//!`),
- the commit message bodies,
- the command help, the error messages and the text in dialogs.

Use these STE rules:

- Use only the approved meaning of each word. Use the terms in
  `docs/glossary.md`. Add new technical terms to the glossary.
- Write procedural sentences with a maximum of 20 words. Write
  descriptive sentences with a maximum of 25 words.
- Write one instruction in each sentence. Use the imperative.
- Use the active voice.
- Do not use phrasal verbs, for example "set up" or "find out".
- Use the same term for the same thing each time.

Use the skill `asd-ste100` when you write or check a document. Add new
documents to `.doclint`. Run `cargo xtask doclint` after you change a
document.

## Commits

Commit after each complete change. A person must be able to review each
commit alone. Do not put different changes in one commit. Do not commit
code that does not compile or that fails a check. Push after each
commit to `origin` with `cargo xtask push`.

The command `cargo xtask push` pushes `HEAD`. Then it builds a release
when code changed since the last release. This takes some minutes. Do
not use `git push` on the branch `main`. Use `git push` only for a
branch other than `main`. `docs/RELEASE.md` tells more.

Use this format:

    <area>: <Verb> <what changed>

    <Why the change is necessary. What the change does. Limits or
    known problems. Write in STE.>

Rules for the subject:

- Start with a verb in the imperative, for example "Add", "Fix",
  "Support", "Remove", "Refactor".
- Write a maximum of 60 characters. Do not put a full stop at the end.
- The area is optional, for example `vfs`, `panel`, `view`, `docs`.

Write a body when the reason for the change is not clear from the
subject. Wrap the body at 72 characters.

Example:

    vfs: Add read access to zip archives

    The user can open a zip file as a directory. The reader uses the
    zip crate. It does not need an external tool. Write access is not
    available. Milestone 6 adds it.

## Subagents

Give a task to a subagent when the task is clear and has limits. Use a
less expensive model when the task is easy. A new subagent does not
know this conversation. Give it all the files, rules and conditions
that it needs. Tell it to read this file.

Check the result of each subagent. Run the checks before you commit.

Use the models of the provider `github-copilot`. Do not use other
providers.

| Model | Tasks |
|---|---|
| `github-copilot/claude-haiku-5.5` | Search the code. Run the checks and report the result. Do mechanical edits and renames. Write test tables. Do STE checks of documents. Write a commit message for a diff. |
| `github-copilot/claude-sonnet-5.5` | Write a module from a clear specification. Write a widget or a dialog. Fix a bug that has a known cause. Write the tests for a module. |
| `github-copilot/claude-opus-5.5` | Make decisions about the architecture. Design the async code and the job queue. Find a bug that has an unknown cause. Review a full milestone. |

Do tasks in parallel when they do not change the same files.
