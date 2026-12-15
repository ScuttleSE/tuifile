# Handoff 0080: Plan for pull requests

## Goal

Group the review findings into pull requests for an agent.

## Commits

- `docs: Group the review issues into pull requests` (this handoff)

## State

`docs/REVIEW-22.md` assigns 20 issues to 15 proposed pull requests.
Each row gives the scope and the tests for one session.

## Open problems

Gitea milestone 22 contains the open findings. UAT 18 is pending.

## Next step

Start A1 on a work branch. Reproduce issue 13 with disposable files.
Verify that the move keeps a source file that changed after the copy.
Open a Gitea pull request for review.

## Files to read

- `docs/REVIEW-22.md`: The procedure and the required evidence.
- `docs/PLAN.md`: The rules for file integrity.
- `crates/tuifile-core/src/ops/run.rs`: Source removal after a move.
- `crates/tuifile-core/src/ops/remove.rs`: The check before removal.
- `crates/tuifile-core/tests/ops.rs`: Tests for moves.
