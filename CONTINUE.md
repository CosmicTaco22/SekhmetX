# CONTINUE: state on 16 Dec 2026

## Where things stand

- master is at 0.9.38 (Rust 1.100 lint fix: `as_chunks`). The last published
  release is v0.9.37.
- 310 tests. The three clippy runs (Linux, tests, Windows), the build and
  cargo audit were green at 0.9.38 with Rust 1.100.
- The old work branch was deleted by the owner. Work continues on a new branch;
  master gets one combined commit per update (see `HANDOFF.md`).
- README front page redesigned (16 Dec). No code changes.

## Owner's rules for the next work

- Stay on 0.9.x; do NOT move to 0.10 until the owner says so.
- No release, tag or push to master without the owner's word.
- The licence stays LGPL-3.0-or-later. Features from another viewer (details
  private) are rebuilt from published methods, never copied; its name never
  goes into the repository.
- The dictation project waits for its licence.

## Next, in order

1. IsiX 6.1.5 corrections (`porting/reports/2026-12-15-isix-review.md`,
   "Corrections"): radiograph calibration in 16-bit export, half-pixel grid
   alignment, cross-slice measurement points, ROI copy between spacings,
   derived-image metadata, ROI batch removal.
2. IsiX 6.1.5 new features (same report): mask ROIs and brush, automatic CT
   segmentation, undoable bone removal, cinematic rendering, JPEG XL,
   measurement/zoom precision, ROI label visibility, crop handles, prior
   colour on lone windows, database features. Plugins: ask the owner first.
3. Older IsiX pieces: StenosisMeasurement, brush/repulsor ROIs and DICOM SEG,
   send queue, retrieve inventory, TLS, WADO rules, RIS, DICOM print.
   Bonjour sharing, web portal and CD burning stay skipped.
4. The owner's feature list from another viewer (given to the agent privately).

Run the IsiX sync from `AGENTS.md` first (last review point `a62f0a30`).
