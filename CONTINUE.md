# CONTINUE: state on 17 Dec 2026

## Where things stand

- `master` is at **0.9.47** with tag **`v0.9.47`** released (combining `0.9.45`–`0.9.47`: NASCET vessel stenosis & coronary plaque analysis, DICOM SEG import/export, full DICOM TLS on client & SCP receiver, retryable send queue, retrieve inventory, WADO hygiene, RIS deep links, Brew/Winget/Chocolatey metadata fix, refreshed README, and GitHub Pages landing website).
- Branch `antigrav/sekhmetx-work` continues with **Phase 4** (subspecialty workstation tools + DICOM Print paired with Film Composer).
- All six cargo checks (Linux clippy, test clippy, Windows cross-clippy, release tests, release build, cargo audit), i18n (100% across all 9 non-EN/ES languages), and porting-map checks are green on Rust 1.100.
- `master` gets one combined commit per update only when the owner asks (see `HANDOFF.md`).

## Owner's rules for the next work

- Stay on 0.9.x; do NOT move to 0.10 until the owner says so.
- No release, tag or push to master without the owner's word.
- The licence stays LGPL-3.0-or-later. Features from another viewer (details private) are rebuilt from published methods, never copied; its name never goes into the repository.
- The dictation project waits for its licence.

## Completed on `antigrav/sekhmetx-work`

- **0.9.39** (released in `v0.9.40`): Radiograph detector calibration guard & 16-bit derived DICOM export (`SecondaryCaptureExport`), half-pixel first-pixel-centre grid alignment, and viewport orientation/flip alignment.
- **0.9.40** (released in `v0.9.40`): Cross-slice 3D patient-space Length & Open Polygon measurements, ROI copy/paste across series with different pixel spacing, and atomic multi-slice batch ROI undo/redo with safe redraw after batch removal.
- **0.9.41** (Phase 2, released in `v0.9.44`): Separate precise-mouse settings for measurements and zoom, ROI label visibility controls (hide all / selected only), interactive 3D VR crop-box face handles, previous-study lone-window colour + **Previous** badge (`src/study_marks.rs`), and IsiX 6.1.5 database rules (`src/db_rules.rs`: `StudyOpening` unread dot & manual Mark as Opened/Not Opened, `RecentStudies` filter & Smart Album, `CopiedFilesJournal` crash-safe recovery, and `SamePatientStudies`).
- **0.9.42** (Phase 2, released in `v0.9.44`): Painted mask / Brush ROIs (`src/roi/brush.rs`), Brush Operations (Erode, Dilate, Close, Open, Merge, Convert to Polygon), multi-slice 3D mask volume & orthogonal 3D diameters, circular Repulsor contour tool, and undoable planar-margin 3D CT Bone Removal (`src/imaging/bone_removal.rs`).
- **0.9.43** (Phase 2, released in `v0.9.44`): Progressive cinematic 3D volume rendering (`src/imaging/cinematic.rs` + single-scattering volumetric shadows in `src/gpu_view.rs`, refining up to 64 samples when still) and JPEG XL DICOM transfer syntaxes (`1.2.840.10008.1.2.4.110`–`.112` via `dicom-rs` + `jxl-oxide`, decode guard in `src/decode_guard.rs`, PACS negotiation in `src/net/rnet/scu.rs`).
- **0.9.44** (released in `v0.9.44`): Fixed macOS in-app updater (`src/updater.rs` now updates `Info.plist`, clears extended attributes, ad-hoc re-signs `SekhmetX.app`, refreshes LaunchServices, and relaunches via `open -n`), pinned `MACOSX_DEPLOYMENT_TARGET=12.0` + ad-hoc signing & verification in `.github/workflows/release.yml`, and added Homebrew Cask, Winget v1.10.0 manifest generator, and Chocolatey `.nupkg` packaging workflows (`packaging/`, `docs/PACKAGING.md`).
- **0.9.45** (Phase 3, released in `v0.9.47`): Ported IsiX `StenosisMeasurement`, `StenosisPlaque`, and `StenosisSummary` (`src/imaging/stenosis.rs`) with calcium exclusion, blooming margin, stent-strut ring & neointima exclusion, Carotid NASCET / Coronary proximal-distal reference interpolation, coronary outer-wall plaque volume & 4 HU bands, cross-section lumen contour overlay, and Copy Summary (`src/app/cpr_view.rs`).
- **0.9.46** (Phase 3, released in `v0.9.47`): Ported IsiX `MaskSegmentationExchange` and DICOM SEG reading & writing (`src/imaging/dicom_seg.rs`) — Bradford D50 CIELab colours, UID/Frame/3D-position slice matching, multi-layer overlap handling, BINARY/FRACTIONAL/LABELMAP import, and BINARY DICOM SEG export from both Anatomy overlays and painted Brush ROIs (`src/app/modals.rs`, `src/app/mod.rs`, `src/ui/toolbar.rs`); also fixed `release-metadata/` artifact path in `.github/workflows/release.yml` for Homebrew/Winget/Chocolatey jobs.
- **0.9.47** (Phase 3, released in `v0.9.47`): Completed the Phase 3 PACS remainder — DICOM TLS (`rustls`/`dicom-ul` `sync-tls`) on both the `rnet` PACS client and built-in SCP receiver (`src/net/tls.rs`, `src/net/rnet/*`), retryable DICOM send queue (`src/net/send_queue.rs`), retrieve concurrency guard & persistent inventory (`src/net/retrieve.rs`), WADO retrieve rules & credential hygiene (`src/net/wado_rules.rs`, `src/net/dicomweb.rs`), and RIS deep-link request rules (`src/net/ris.rs`, `src/main.rs`); also added the GitHub Pages landing website (`docs/`).
- **0.9.48** (Phase 4.1, on `antigrav/sekhmetx-work` only): Implemented the 9-tool **Guided Clinical Measurements** suite (`src/imaging/guided_measurements.rs`, `src/app/guided_view.rs`) from published radiology methods — MRPI & MRPI 2.0, Evans Index & Callosal Angle, L3 Body Composition (with direct axial CT slice estimation), MR Liver PDFF & R2\*/LIC (with multi-echo fit), CT Emphysema per-lobe/zone LAA-950%/Perc15 (computed directly on 3D CT volumes), Genant vertebral fracture grading, ACC/AHA perpendicular aortic diameters (imported from Curved MPR), Cervical lymph-node levels I–VII, and Nasopharynx A/N ratio — with Copy Summary and one-click Insert into Report.

## Next, in order

1. Phase 4 remainder (rebuilt cleanly from published methods):
   - Follow-up: lesion tracking across studies with doubling time + PET tumour burden (MTV, TLG, lesion count for FDG/PSMA/DOTA).
   - Breast imaging: mammography/tomosynthesis hanging protocol, breast density, dynamic breast MR maps (MSI, PEI, SER, kinetic map), and distances to skin/nipple/pectoralis.
   - Nuclear medicine: renogram, gastric emptying, HIDA, DMSA, parathyroid, thyroid uptake, salivary glands, geometric mean, decay-corrected time-activity curves.
   - MR maps: perfusion, Tofts, DTI and diffusion.
   - Reporting: BI-RADS templates, DICOM Encapsulated PDF & SR save, AI findings into report.
   - Film Composer + DICOM Print (paired with Phase 3 DICOMPrintJob).
   - Library & Viewer upgrades + 3D SEG/RTSTRUCT editing, GLB export, motion correction.
2. Quality-of-life & specialty workflow backlog (Phase 5, inspired by Personal DICOM Viewer):
   - Spine & rib auto-numbering stamp (`C2→C7`, `T1→T12`, `L1→S1`, `Rib 1→12`).
   - Manual pixel calibration by known reference line (including 5F/6F/7F/8F catheter presets).
   - Specialty measurement tools: 3-axis ellipsoid volume (mL), cardiothoracic ratio (CTR), LLD, HKA bowing angle, Böhler's angle, per-vessel coronary calcium scoring panel (LM/LAD/LCx/RCA with copyable summary), and cath-lab QCA (RVD/MLD, %DS/%AS, lesion length, bifurcation angle, 1–30 fps slow-mo, Bounce cine, Runs Grid Overview).
   - 3D Pick → jump MPR crosshairs straight to clicked 3D coordinates.
   - Open study directly from URL (`Ctrl+Shift+U`, including Google Drive / Dropbox / `.zip` links).
   - Guided Direct Modality Receive setup card (auto-detected LAN IP, Port, and AE Title).
   - First-run Quick-Start & Shortcuts guide (`F1`) and extra CT 3D VR presets (Renal Calculi, Airways, Dental).

Run the IsiX sync from `AGENTS.md` first (last review point `a62f0a30`).
