# Handoff 0090: Implementation of review group D

## Goal

Fix review group D (viewer search and text display) on the branch
`fix/review-22-viewer`. Fix issues 8, 7 and 9. Write one commit and one
regression test for each issue.

## Commits

- `5021510` viewer: Return no match for a needle longer than the file
- `34f7f14` view: Wrap the text again after a new load
- `7e32e61` view: Show wrapped rows after byte 20,000 of a line
- `937f8db` docs: Write the handoff for review group D
- `a59632b` view: Forget the current match after an encoding change
- This update of the handoff.

## State

- Issue 8: `Viewer::find` in `crates/tuifile/src/viewer.rs` returns no
  match when the needle is longer than the file. The test
  `search_needle_longer_than_or_equal_to_the_file` examines the two
  directions, an empty file, a short file and an exact match.
- Issue 7: The wrap cache in `crates/tuifile-view/src/views.rs` has the
  load generation and the number of columns as its key. The test
  `wrap_rows_follow_a_new_document_at_the_same_width` changes `éa` to
  Windows-1252 and examines each row.
- Issue 9: A wrapped row uses the full line. `row_matches` searches only
  the row and a margin. The test
  `wrapped_row_after_the_clip_shows_the_match` examines the text and the
  highlight of the last row.
- Issue 51 (first review): An encoding change clears the current match
  and the reveal position. It keeps the query. The drawing gives the
  accent color only to a real match. The tests
  `encoding_change_forgets_the_match_and_keeps_the_query` and
  `stale_current_match_gets_no_highlight` examine the state and each row.
- Each test failed before its fix. The hook `pre-push` ran all checks.

## Open problems

- The PR waits for the independent review.
- Nobody did a manual test in a Wayland window.
- UAT 18 is pending.

## Next step

Act as the independent reviewer of PR 50 (group D). Compare the new
head with the reviewed head `937f8db`. Use "Instructions
for the independent reviewer" in `docs/REVIEW-22.md`. Do not start
group E before the user merges group D.

## Files to read

- `docs/REVIEW-22.md`: The procedures and the group D tests.
- `crates/tuifile/src/viewer.rs`: The F3 search.
- `crates/tuifile-view/src/views.rs`: The wrap cache and the rows.
