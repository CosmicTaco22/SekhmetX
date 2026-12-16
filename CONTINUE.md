# CONTINUE: state on 16 Dec 2026

## Where things stand

- `master` is at 0.9.38 (Rust 1.100 lint fix: `as_chunks`). The last published
  release is v0.9.37.
- Branch `work/phase1-isix-corrections` is at **0.9.40** (two commits: `0.9.39`
  and `0.9.40`), completing **Phase 1: IsiX 6.1.5 corrections** (all 6
  measurement-accuracy and ROI-safety items from
  `porting/reports/2026-12-15-isix-review.md`).
- 338 tests. All six cargo checks (Linux clippy, test clippy, Windows
  cross-clippy, release tests, release build, cargo audit), i18n (100% across
  all 9 non-EN/ES languages), and porting-map checks are green on Rust 1.100.
- `master` gets one combined commit per update only when the owner asks
  (see `HANDOFF.md`).

## Owner's rules for the next work

- Stay on 0.9.x; do NOT move to 0.10 until the owner says so.
- No release, tag or push to master without the owner's word.
- The licence stays LGPL-3.0-or-later. Features from another viewer (details
  private) are rebuilt from published methods, never copied; its name never
  goes into the repository.
- The dictation project waits for its licence.

## Completed in Phase 1 (`work/phase1-isix-corrections`)

- **0.9.39:** Radiograph detector calibration guard & 16-bit derived DICOM
  export (`SecondaryCaptureExport`), half-pixel first-pixel-centre grid
  alignment (slice centres, MPR crosshairs/cursor, non-3D fusion, region
  growing), and viewport orientation/flip alignment.
- **0.9.40:** Cross-slice 3D patient-space Length & Open Polygon measurements
  with one-time revision-2 upgrade, ROI copy/paste across series with different
  pixel spacing (preserving physical size & position in mm with spacing notes),
  and atomic multi-slice batch ROI undo/redo with safe redraw after batch
  removal.

## Next, in order

1. IsiX 6.1.5 new features (`porting/reports/2026-12-15-isix-review.md`): mask
   ROIs and brush, automatic CT segmentation, undoable bone removal, cinematic
   rendering, JPEG XL, measurement/zoom precision, ROI label visibility, crop
   handles, prior colour on lone windows, database features. Plugins: ask the
   owner first.
2. Older IsiX pieces: StenosisMeasurement, brush/repulsor ROIs and DICOM SEG,
   send queue, retrieve inventory, TLS, WADO rules, RIS, DICOM print.
   Bonjour sharing, web portal and CD burning stay skipped.
3. The owner's feature list from another viewer (given to the agent privately).

Run the IsiX sync from `AGENTS.md` first (last review point `a62f0a30`).
