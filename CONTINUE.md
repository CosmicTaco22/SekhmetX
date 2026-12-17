# CONTINUE: state on 17 Dec 2026

## Where things stand

- `master` is at **0.9.40** (`263b843`) with tag **`v0.9.40`** pushed (combining `0.9.39` and `0.9.40`, completing Phase 1 IsiX 6.1.5 corrections; verified by owner in limited testing).
- Branch `antigrav/sekhmetx-work` is at **0.9.42** (Phase 2: IsiX 6.1.5 new features).
- All six cargo checks (Linux clippy, test clippy, Windows cross-clippy, release tests, release build, cargo audit), i18n (100% across all 9 non-EN/ES languages), and porting-map checks are green on Rust 1.100.
- `master` gets one combined commit per update only when the owner asks (see `HANDOFF.md`).

## Owner's rules for the next work

- Stay on 0.9.x; do NOT move to 0.10 until the owner says so.
- No release, tag or push to master without the owner's word.
- The licence stays LGPL-3.0-or-later. Features from another viewer (details private) are rebuilt from published methods, never copied; its name never goes into the repository.
- The dictation project waits for its licence.

## Completed on `antigrav/sekhmetx-work`

- **0.9.39** (merged to `master` in `v0.9.40`): Radiograph detector calibration guard & 16-bit derived DICOM export (`SecondaryCaptureExport`), half-pixel first-pixel-centre grid alignment, and viewport orientation/flip alignment.
- **0.9.40** (merged to `master` in `v0.9.40`): Cross-slice 3D patient-space Length & Open Polygon measurements, ROI copy/paste across series with different pixel spacing, and atomic multi-slice batch ROI undo/redo with safe redraw after batch removal.
- **0.9.41** (Phase 2, on `antigrav/sekhmetx-work` only): Separate precise-mouse settings for measurements and zoom, ROI label visibility controls (hide all / selected only), interactive 3D VR crop-box face handles, previous-study lone-window colour + **Previous** badge (`src/study_marks.rs`), and IsiX 6.1.5 database rules (`src/db_rules.rs`: `StudyOpening` unread dot & manual Mark as Opened/Not Opened, `RecentStudies` filter & Smart Album, `CopiedFilesJournal` crash-safe recovery, and `SamePatientStudies`).
- **0.9.42** (Phase 2, on `antigrav/sekhmetx-work` only): Painted mask / Brush ROIs (`src/roi/brush.rs`), Brush Operations (Erode, Dilate, Close, Open, Merge, Convert to Polygon), multi-slice 3D mask volume & orthogonal 3D diameters, circular Repulsor contour tool, and undoable planar-margin 3D CT Bone Removal (`src/imaging/bone_removal.rs`).

## Next, in order

1. Remaining IsiX 6.1.5 new features (`porting/reports/2026-12-15-isix-review.md`):
   - **0.9.43:** Progressive cinematic 3D rendering and JPEG XL transfer syntaxes.
   - Plugins: ask the owner first.
2. Older IsiX pieces: StenosisMeasurement, DICOM SEG, send queue, retrieve inventory, TLS, WADO rules, RIS, DICOM print. Bonjour sharing, web portal and CD burning stay skipped.
3. The owner's feature list from another viewer (given to the agent privately).

Run the IsiX sync from `AGENTS.md` first (last review point `a62f0a30`).
