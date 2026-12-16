# Handoff 0118: Review group Q

## Goal

Fix the last open issues of milestone 22 in one PR. Gitea merged
groups O and P in [PR 97](https://git.hemmalab.se/scuttle/tuifile/pulls/97).
Group Q has issues 100, 101 and 99 on `fix/review-22-upload-3`.

## Commits

- `4b8fe63` sync: Check a remote directory again before each remove try (issue 100)
- `f443d7a` ftp: Do not find "not found" in the path of a reply (issue 101)
- `6052381` sync: Ask about an ambiguous vsftpd remove reply (issue 99)
- `1f8adba` ftp: Remove only the full path from a reply before the check (Opus review, issue 101)
- `4d028fa` docs: Write the handoff of review group Q
- `2742d72` ftp: Remove the name of a path from a reply before the check (review 1, point 3, issue 101)
- `d69b92a` ftp: Do not take a denied MLST reply as a missing path (review 1, point 2, issue 100)
- `eaf426a` sync: Check each directory of a tree delete before its remove (review 1, point 1, issue 102)
- `e16b31b` ftp: Remove the path from a MLST reply before the denial check (Opus review, issue 100)
- `eb5e079` sync: Read the parent state just after each file remove (Opus review, issue 102)
- `5229e71` docs: Update the handoff of group Q after review 1
- `bca096c` ftp: Remove the name only at the start of a reply (review 2, issue 101)
- `787e58a` sync: Keep the old state of a parent that another program changed (review 2, issue 102)
- `a055485` ftp: Remove only the reply code before the name check (Opus review, issue 101)
- `aa2a173` sync: Read a parent state only at a question or a new parent (Opus review, issue 102)
- `1833233` sync: Ask about a parent after a changed-entry question (Opus review, issue 102)
- `9008f39` docs: Update the handoff of group Q after review 2
- `c948465` ftp: Accept a relative path with spaces in a reply (review 3, issue 101)
- This update of the handoff.

## State

The flat delete of a directory compares the metadata with the
approved state before each remove try. A replacement during an error
question gets the changed-entry question (issue 100). The FTP error
mapping removes the full path from a reply before it searches for
"not found". A reply about a denial never gives `NotFound` (issue 101).
The ambiguous 550 reply of vsftpd keeps the error question. After
Retry, the job finds no directory and asks nothing more (issue 99).
Each issue has a regression test that failed before its fix. The test
of issue 99 runs without end on the code before the fix of issue 100.
Opus approved the first three commits. The fourth commit applies its
finding 1 in a simpler form.

The [first independent review](https://git.hemmalab.se/scuttle/tuifile/pulls/103#issuecomment-2840)
found three more cases. The tree delete now compares each directory
with its approved state. It reads the state of a parent again just
after each remove in it (issue 102). A MLST reply about a denial is
not proof that a path is missing. The FTP check removes the full path
and the name of a path from a reply before the other checks.

The [second independent review](https://git.hemmalab.se/scuttle/tuifile/pulls/103#issuecomment-2856)
found two more cases. A parent that another program changed keeps its
old approved state, thus the remove of the parent asks. The job
compares a parent before its first remove in it and after each
question. It does not read the parent for each file, because each read
can be a round trip to a server. The FTP check removes the name only
at the start of a reply, after the code. Opus approved all commits.

The [third independent review](https://git.hemmalab.se/scuttle/tuifile/pulls/103#issuecomment-2869)
found one case. The FTP check now accepts a relative path with spaces
when it is the end of the full path. Opus approved the commit.

## Open problems

- Another program can replace a directory during the removes in it without a question.
- The test of issue 37 now gets three questions, because the change during the question also changes the parent.
- Without `STATX_MNT_ID`, a hidden mount on the path of a sync root stops the job.
- A local sync stops when `/proc/self/mountinfo` is not available.
- UAT 18 is pending.

## Next step

The independent reviewer does the fourth review of the PR of group Q. Use the reviewer
instructions in `docs/REVIEW-22.md`. After the merge, select the next
work with the user.

## Files to read

- `docs/REVIEW-22.md`: The procedures for the review and the table of group Q.
- `crates/tuifile-core/src/ops/sync.rs`: `delete_dir` and `remove_empty_dir` (issues 99 and 100).
- `crates/tuifile-core/src/remote/ftp.rs`: `map_error` and `says_missing` (issue 101).
