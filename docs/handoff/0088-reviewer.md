# Handoff 0088: Independent review after group C

## Goal

Merge group C of milestone 22. Prepare the independent review of group D.

## Commits

- `4d23541`: The approved head of [PR 45](https://git.hemmalab.se/scuttle/tuifile/pulls/45).
- `70f4c52`: Gitea merged PR 45 into `main`.
- `docs: Prepare the reviewer handoff after PR #45`: This handoff.

## State

Gitea closed issues 6, 10, 46, 47, 48 and 49. The Rust code matches
the approved head. The [final review](https://git.hemmalab.se/scuttle/tuifile/pulls/45#issuecomment-1794)
records 16 independent tests. All passed. The workspace had 991 passes
and one ignored test. Gitea and the local clone no longer have the group C branch.

## Open problems

- Gitea had no open PR at the time of this handoff.
- UAT 18 is pending. The review does not replace the UAT.

## Next step

Act as the independent reviewer for milestone 22. Check Gitea for the
group D PR on `fix/review-22-viewer`. If no PR is ready, stop.
Another agent implements the fixes.

1. Follow the reviewer procedure in `docs/REVIEW-22.md`.
2. Test [issue 8](https://git.hemmalab.se/scuttle/tuifile/issues/8) in the terminal viewer. Check both search directions and the cursor position.
3. Test [issue 7](https://git.hemmalab.se/scuttle/tuifile/issues/7) in `tuifile-view`. Change the encoding at a constant width with wrap active.
4. Test [issue 9](https://git.hemmalab.se/scuttle/tuifile/issues/9). Check the highlighted match after 25,000 characters.
5. Report each new defect on Gitea. Post the verdict on the PR.
6. Wait for an explicit merge request from the user. Approval alone does not permit a merge.

## Files to read

- `docs/REVIEW-22.md`: The review procedure, tests and Gitea API tokens.
- `docs/PLAN.md`: The viewer design and keys.
- `crates/tuifile/src/viewer.rs` and `crates/tuifile/src/app.rs`: F3 search and cursor position.
- `crates/tuifile-view/src/app.rs` and `crates/tuifile-view/src/views.rs`: Encoding, wrap and display.
- `crates/tuifile-view/src/search.rs`: Match offsets.
