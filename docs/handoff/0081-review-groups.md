# Handoff 0081: Larger groups for review

## Goal

Reduce the number of pull requests for the 20 review findings.

## Commits

- `docs: Group the review fixes into six pull requests` (this handoff)

## State

The six groups in `docs/REVIEW-22.md` replace the previous 15 groups.
Each group has one branch. Each issue has a separate commit with tests.

## Open problems

Gitea milestone 22 contains all 20 open findings. UAT 18 is pending.

## Next step

Start group A on `fix/review-22-local`. Address issues 13, 14, 21 and 15
in that order. Open one Gitea pull request for review. Stop before group B.

## Files to read

- `docs/REVIEW-22.md`: The groups, tests and review procedure.
- `docs/PLAN.md`: The rules for file integrity.
- `crates/tuifile-core/src/ops/run.rs`: The first fix for group A.
