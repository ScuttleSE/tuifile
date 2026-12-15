# Handoff 0085: Review branches after a merge

## Goal

Keep the final group A notes on `main`. Remove the two completed review
branches. Make branch deletion part of the Gitea merge procedure.

## Commits

- `b71af24` docs: Record the hard link fixes for PR #27
- `docs: Preserve the review notes and update branch cleanup` (this handoff)

## State

Gitea merged PRs 27 and 33. The group A branch had one more commit
with the review notes. The merge keeps that commit on `main`.
The reviewer instructions now request branch deletion after each successful merge.

## Open problems

The open issues in milestone 22 and UAT 18 remain as in
[handoff 0084](0084-reviewer.md).

## Next step

Check Gitea for the group C pull request. Review archive extraction for
issues 6 and 10. Post the verdict. Wait for the user to request a merge.

## Files to read

- `docs/REVIEW-22.md`: The reviewer instructions and the group C tests.
- `docs/handoff/0084-reviewer.md`: The review history and the archive modules.
