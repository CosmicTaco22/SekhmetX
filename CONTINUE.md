# CONTINUE: owner's batch of 10 Dec 2026

Owner approved, in this order:

1. **Report editor**: DONE in 0.9.14 (committed on the work branch, not yet
   on master). Still to come: the owner's own templates (neutralize them, list
   them first).
2. **HTJ2K decoding**: DONE in 0.9.15 (already decoded by OpenJPEG 2.5.3; test added).
3. **Translation project**: DONE in 0.9.16 (9 table languages, beta).
4. **Ruthos**: DONE so far: 0.9.17 (12-bit JPEG, magnifier), 0.9.18 (decode
   guard, scale basis). The rest
   is listed in `porting/reports/2026-12-10-ruthos-review.md`; ask the owner
   which to port next.

Later, by the owner's choice: TotalSegmentator without Python (explain ONNX to
the owner), PACS ideas from rusty-dicom-node, plugin template, OsiriX-Backup and
dcmtag2table ideas. Dictation (AZIG Speak) waits for its author to add a
licence.

Last released: v0.9.13. Master has 0.9.16 (pushed 10 Dec; the release
dispatch for v0.9.16 was refused by the session's permission check, so the
owner must start it or allow it). 0.9.17 and 0.9.18 (Ruthos pieces, audit fix) are on
branch `claude/fervent-johnson-ekq5ps`: 204 tests at 0.9.18, clippy (Linux, tests,
Windows) and build green, cargo audit clean. Windows ARM64 with libjpeg-turbo
is untested until CI runs.
