# Handoff 0093: Independent review after group E

## Goal

Merge group E of milestone 22. Prepare the independent review of group F.

## Commits

- `c9d6bcd`: The approved head of [PR 54](https://git.hemmalab.se/scuttle/tuifile/pulls/54).
- `5c409da`: Gitea merged PR 54 into `main`.
- `docs: Prepare the reviewer handoff after PR #54`: This handoff.

## State

The merged files match the approved head. Gitea closed issues 12, 22,
19, 20, 55, 57 and 58. Gitea and the local clone no longer have the group E branch.
The [final review](https://git.hemmalab.se/scuttle/tuifile/pulls/54#issuecomment-2078)
records the tests of job completion during a refresh. The workspace had
1,004 passes and one ignored test.

## Open problems

- Issues 52, 53 and 56 remain open. They are separate from group F.
- Gitea had no open PR at the time of this handoff. UAT 18 is pending.

## Next step

Act as the independent reviewer for milestone 22. Another agent implements the fixes.

1. Check Gitea for the group F PR on `fix/review-22-startup` against `main`.
2. If no PR is ready, report that result and stop.
3. Follow the reviewer procedure in `docs/REVIEW-22.md`. Use a temporary config directory and a temporary state directory.
4. For issue 23, save a non-UTF-8 path, an ordinary tab and a hotlist change together.
   Compare the path bytes after a restart. Load a state file from the previous version.
5. For issue 11, check `report%20final`, `report final` and `100%` after a save and a load.
6. For issue 24, test both `-P` choices without paths. Start with the opposite saved panel. Check both directories.
7. For issue 25, start without the config directory. Create the directory and file. Check two theme changes without a restart.
8. Report each new defect on Gitea. Post the verdict on the PR. Give the user the comment URL.
9. Wait for an explicit merge request from the user. Use the Gitea API with `GITEA_REPO_RW_TOKEN` for the merge.

## Files to read

- `docs/REVIEW-22.md`: The reviewer procedure, group F tests and Gitea API instructions.
- `docs/PLAN.md`: The state file, remote locations, command line options and config.
- `crates/tuifile/src/`: `state.rs`, `app.rs`, `app/connect.rs`, `cli.rs`, `main.rs`, `window/mod.rs` and `config_watch.rs`.
- `crates/tuifile-core/src/`: `location.rs`, `remote/url.rs`, `instance.rs` and `config.rs`.
