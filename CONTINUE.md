# CONTINUE: state on 31 Dec 2026

## Where things stand

- `master` is at **0.9.52** with tag **`v0.9.52`** released (live on GitHub Releases, Homebrew tap `CosmicTaco22/homebrew-sekhmetx`, Winget/Chocolatey workflows ready, and 11-language GitHub Pages website).
- Branch `antigrav/sekhmetx-work` is synced with `v0.9.52`.
- `master` gets one combined commit per update only when the owner asks (see `HANDOFF.md`).

## Owner's rules for the next work

- Stay on 0.9.x; do NOT move to 0.10 until the owner says so.
- No release, tag or push to master without the owner's word.
- The licence stays LGPL-3.0-or-later. Features from another viewer (details private) are rebuilt from published methods, never copied; its name never goes into the repository.
- The dictation project waits for its licence.
- Every release to `master` must also update `README.md` and the 11-language landing website (`docs/index.html`, `docs/i18n.js`, `docs/app.js`).

## Completed on `antigrav/sekhmetx-work`

- **0.9.39–0.9.50** (released through `v0.9.50`): Core DICOM viewer, 3D MPR/VR/MIP with two-stage slab thickness & stripe-free bone reconstruction, ROI/Brush/Bone Removal, stenosis/plaque, DICOM SEG/RTSTRUCT/SR/Print, TLS PACS & DICOMweb, 14-tool Guided Measurements, 11-language website & app localization, Homebrew/Winget/Chocolatey packaging.
- **0.9.51** (released in `v0.9.51`):
  - Phase 5 features (Spine/Rib Stamp, Airways/Renal/Dental VR presets, catheter calibration, Guided Modality Receive, `F1` Quick-Start, 3D Pick, Open from URL, Specialty Measurements pack up to 22 tabs including PI-RADS v2.1 / Lung-RADS / Couinaud Liver / Dental CBCT & OPG, Cath-Lab Bounce & Runs Grid).
  - Unified Local AI Models Manager (`TotalSegmentator`, plus Beta packs `SynthSeg`, `MedSAM2`, `autoPET`, `BraTS`, Custom Local Models) with Reviewable AI Findings panel.
  - Windows 11 seamless native title bar matching app chrome, movable/resizable/scrollable Settings & modal windows, and Automatic CTA & MRA Angio Mode (Beta).
  - Standalone `publish-packages.yml` workflow & Winget/Chocolatey automation updates.
- **0.9.52** (released in `v0.9.52`):
  1. **Customizable Mouse Buttons & PACS Profiles** (`src/settings.rs`, `src/app/viewport.rs`, `src/app/modals.rs`): 1-click presets (`SekhmetX / Horos`, `Philips IntelliSpace`, `Sectra`, `Carestream / Vue`, `GE Centricity`), per-button drag assignment (`Left`, `Right`, `Middle`, `Side Back`, `Side Forward`), scroll-wheel mode (`Scroll`, `Zoom`, `W/L`), and Invert Scroll — while preserving Left-drag for ROI drawing tools and macOS `Ctrl+Rotate`.
  2. **Smart Hanging Protocols** (`src/imaging/smart_hanging.rs`, `src/app/mod.rs`, `src/ui/toolbar.rs`, `src/app/modals.rs`): Automatic clinical arrangement with linked slices for Multi-Phase CT (`Non-Contrast → Arterial → Venous → Delayed`), Multi-Sequence Brain/Body MR (`T1 / T2 / FLAIR / DWI+ADC / T1+C / SWI`), and Multi-Kernel CT (`Soft Tissue / Lung / Bone` with matching W/L presets), auto-applied on open (toggleable in Settings) and available 1-click in the toolbar.
  3. **Automatic PACS / DICOMweb Prior-Study Prefetch** (`src/net/prefetch.rs`, `src/app/mod.rs`, `src/app/browser.rs`, `src/app/modals.rs`): Non-blocking background query across configured DIMSE PACS nodes & DICOMweb servers for the active patient's remote prior studies, deduplicated against local studies, surfaced with 1-click `☁ ↓ Retrieve` chips in the Library Priors bar (plus optional automatic background retrieval in Settings).
  4. **Dual-Energy / Spectral CT Toolkit (Beta)** (`src/imaging/dual_energy.rs`, tab #23 in `src/app/guided_view.rs`): Two-material (Water / Iodine) Alvarez-Macovski spectral decomposition from paired Low-kVp and High-kVp series — Virtual Monoenergetic Images (`40–190 keV` slider + clinical presets), Virtual Non-Contrast (`VNC`), quantitative Iodine Overlay (`mg/mL`), Uric Acid vs. Calcium differentiation (renal calculi & gout), and 1-click report insertion.
  5. **True 3D Digital Subtraction CTA (`Pre-Contrast − Post-Contrast`, Beta)** (`src/imaging/angio.rs`, `src/app/mod.rs`, `src/ui/toolbar.rs`): Auto-detects pre-contrast CT series in the study, runs 3D rigid registration (`RigidTransform3D::register`) + parallel trilinear resampling + motion-tolerant 3×3×3 bone masking that removes skull base, spine, ribs, pelvis, and calcifications while preserving contrast-filled arteries (`petrous/cavernous ICA`, vertebrals), with 100% bit-exact 1-click Undo.
  6. **High-Priority PET SUV Computation Fix (Issue #3, implemented in-house):**
     - Fixed `DecayCorrection = "NONE"` with `Units = "BQML"`: now decays dose to each slice's `AcquisitionDateTime` / `AcquisitionTime` and accounts for mean decay over `ActualFrameDuration (0018,1242)` (`(1 - exp(-λT)) / (λT)`), while rejecting multi-frame `NONE` without per-frame timing and preserving Philips `CNTS` scale factors (`src/imaging/suv.rs`, `src/frame.rs`).
     - Fixed derived/re-reconstructed `START` PET series where `SeriesTime > AcquisitionTime` (previously inflated F-18 SUV by ~21% per 30 min): selects the earlier of `SeriesTime` and `AcquisitionTime` (`src/frame.rs`).
     - Fixed DICOM `DT` UTC timezone offsets (`+HHMM`/`-HHMM`/`Z` and dataset `TimezoneOffsetFromUTC (0008,0201)`): applies offsets accurately and rejects ambiguous mixed-clock timestamps (`src/imaging/suv.rs`).
     - Normalized multi-bed per-slice `suv_factor` values in `Volume3D::from_series_checked` so 3D MPR/MIP/PET Tumour Burden readings remain uniform across beds (`src/volume.rs`).
  7. **Reading-Room Ergonomics:**
     - **Auto-Switch to Scroll on Study Open** (`src/app/mod.rs`, `src/app/mpr_sync.rs`): opening or switching to a different study automatically resets the active tool to **Scroll** and clears unfinished drawings/stamps.
     - **Smart Same-Patient Prior Delete Dialog** (`src/app/browser.rs`, `src/app/modals.rs`, `src/app/mod.rs`): when removing a study for a patient who has other unprotected local studies, offers 1-click **Only this study** / **Both studies** / **Only prior** (for 2 studies) or an interactive multi-study checklist (for 3+ studies).

## Next / Optional future items

- **Section B.2 (deferred to-do):** Central Multi-User Server + Browser Web Viewer (LAN web viewer & sync server backed by SQLite/PostgreSQL).
- **Section C (owner review / parked):** Dictation integration (waiting on licence), web-portal login plugin (waiting on owner design), optional `CHOCOLATEY_API_KEY` / `WINGET_TOKEN` secrets, and future IsiX syncs (last review point `c8f06a8d`).
