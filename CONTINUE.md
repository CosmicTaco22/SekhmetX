# CONTINUE: state on 24 Dec 2026

## Where things stand

- `master` is at **0.9.50** with tag **`v0.9.50`** released (live on GitHub Releases, Homebrew tap `CosmicTaco22/homebrew-sekhmetx`, Chocolatey `.nupkg` attached, Winget v1.10.0 manifests uploaded, and 11-language GitHub Pages website).
- Branch `antigrav/sekhmetx-work` is ahead of `v0.9.50` with **all Phase 4 and Phase 5 features completed**, ready for the owner to test `v0.9.50` or request a **`v0.9.51`** release.
- `master` gets one combined commit per update only when the owner asks (see `HANDOFF.md`).

## Owner's rules for the next work

- Stay on 0.9.x; do NOT move to 0.10 until the owner says so.
- No release, tag or push to master without the owner's word.
- The licence stays LGPL-3.0-or-later. Features from another viewer (details private) are rebuilt from published methods, never copied; its name never goes into the repository.
- The dictation project waits for its licence.
- Every release to `master` must also update `README.md` and the 11-language landing website (`docs/index.html`, `docs/i18n.js`, `docs/app.js`).

## Completed on `antigrav/sekhmetx-work`

- **0.9.39–0.9.40** (released in `v0.9.40`): Detector calibration guard, 16-bit derived DICOM export, half-pixel grid alignment, cross-slice 3D measurements, ROI copy/paste across series, atomic batch ROI undo/redo.
- **0.9.41–0.9.44** (released in `v0.9.44`): Precise-mouse settings, ROI label visibility, interactive 3D VR crop handles, previous-study marks, database rules (`StudyOpening`, `RecentStudies`, `CopiedFilesJournal`, `SamePatientStudies`), Brush ROIs & morphology + Repulsor + 3D Bone Removal, progressive cinematic 3D VR, JPEG XL DICOM transfer syntaxes, macOS in-app updater fix, Homebrew/Winget/Chocolatey packaging.
- **0.9.45–0.9.47** (released in `v0.9.47`): Carotid NASCET & Coronary stenosis/plaque analysis, DICOM SEG import/export, DICOM TLS on client & SCP receiver, retryable send queue, retrieve inventory, WADO hygiene, RIS deep links, GitHub Pages landing website.
- **0.9.48–0.9.49** (released in `v0.9.48`–`v0.9.49`): 11-language localized landing website with synthetic clinical previews, RadReport structured reporting templates & BI-RADS/Encapsulated PDF/SR save, Explorer-style multi-select & Patient Age in Library, intuitive comparison UX, 14-tool Guided Clinical Measurements suite (MRPI/MRPI 2.0, Evans/Callosal, L3 Body Comp, MR Liver PDFF/R2\*/LIC, CT Emphysema, Genant, Aortic diameters, Cervical Nodes I–VII, Nasopharynx A/N, Follow-up Lesion Doubling Time, PET Tumour Burden MTV/TLG, Breast DCE-MRI kinetics & distances, Nuclear Medicine renogram/gastric/HIDA/DMSA/thyroid/parathyroid/salivary, MR Perfusion/Tofts/DTI/DWI).
- **0.9.50** (released in `v0.9.50`): Two-stage slab thickness scale past 50 mm (`TwoStageSlabScale`) and thick-slab MIP + 3D VR bone-striping elimination (sub-voxel stepping, IGN jitter, overshoot-safe Catmull-Rom cubic Z/peak reconstruction, 3-step outer-cortex bisection); Multi-monitor layout memory & extra Library folders, GPU Mosaic/Lightbox, Film Sheet Composer + DICOM Print, Mammography 4-view + ACR density, DICOM RTSTRUCT + 2D motion correction, binary glTF `.glb` export, Parathyroid MIBI / Salivary NM / Extended Tofts DCE-MRI, ROI L↔R mirroring & cloning, Library worklist status/priority/delete-lock/priors/attached PDFs, cross-study CT registration & macOS `Ctrl/Cmd+Rotate` + Lock 3D Sync.
- **Phase 5 (ahead of `v0.9.50`, ready for `v0.9.51`):**
  - Spine & Rib Auto-Numbering Stamp (`C2→C7`, `T1→T12`, `L1→S1`, `Rib 1→12`) (`src/imaging/spine_stamp.rs`).
  - Extra CT 3D VR presets: **Airways (Bronchial Tree)**, **Renal Calculi**, and **Dental / Maxillofacial** (`src/imaging/vr_presets.rs`).
  - Manual pixel calibration presets (**5F / 6F / 7F / 8F catheters** + 25/100 mm rulers), **Guided Direct Modality Receive** setup card with auto-detected LAN IP, and **`F1` Quick-Start & Keyboard Shortcuts** modal (`src/app/modals.rs`).
  - **3D Pick** (`Shift+Click` on 3D VR / 3D MIP → jump MPR crosshairs straight to clicked 3D coordinates, `src/sculpt.rs`, `src/app/viewport.rs`).
  - **Open Study from URL** (`Ctrl+Shift+U` / Open menu, auto-rewriting Google Drive & Dropbox share links, `src/net/url_fetch.rs`).
  - **AI Findings → 1-Click Insert into Report** for both 3D Lesion Volumetry and AI-segmented anatomy structures (`src/app/modals.rs`).
  - **Specialty Measurements Pack** (expanding Guided Clinical Measurements to **18** calculators in `src/imaging/specialty_measurements.rs` & `src/app/guided_view.rs`): 3-axis Ellipsoid Volume (mL + PSA density) & Cardiothoracic Ratio (CTR), Orthopaedics Suite (LLD, HKA bowing angle, Böhler's angle), Per-Vessel Coronary Calcium (`LM/LAD/LCx/RCA` Agatston + SCCT `CAC-DRS` with 1-click slice scoring), and Cath-Lab QCA (`RVD/MLD`, `%DS/%AS`, ACC/AHA lesion length, bifurcation angle).
  - **Advanced Cath-Lab / Echo Cine Controls:** Bounce (ping-pong) cine (`⇄`) and simultaneous **Runs Grid Overview** (`Runs`) (`src/app/mod.rs`, `src/ui/toolbar.rs`).
  - **Phase 4 Gap Closures & Audit:**
    - **IsiX upstream sync (`c8f06a8d`):** Ported `DatabaseRefreshPlan::movie_order` 4D phase-preservation rule + tests (`src/net/retrieve.rs`), `porting/reports/2026-12-24-isix-review.md`, `PORTING_MAP.md` (6,398/6,398 files mapped).
    - **PET SUL (PERCIST 1.0 Janmahasatian/James) & Glucose-Corrected `SUVglc`** (`src/imaging/suv.rs`, `src/imaging/pet_burden.rs`, `src/app/guided_view.rs`).
    - **Pixel-Wise Breast DCE-MRI 6-Colour Kinetic Map & MR Perfusion/DTI Maps** (`compute_breast_dce_pixel_maps` with live preview in `src/app/guided_view.rs`; pixel-wise `rCBV/MTT/rCBF/Tmax` & Jacobi `FA/MD/DEC-FA` RGB in `src/imaging/mr_quant.rs`).
    - **Prostate PI-RADS v2.1 & Pulmonary Nodule Workup (Fleischner 2017 / ACR Lung-RADS v2022)** (`src/imaging/pirads_lungrads.rs`, bringing Guided Clinical Measurements to **20** tools).
    - **DICOM Basic Grayscale & Color Print Management SCU + Print SCP Receiver** (`src/net/dicom_print.rs`, wired into Film Sheet Composer `src/app/film_view.rs` with end-to-end loopback test).
    - **Nuclear Medicine ANT/POST Geometric Mean Image Synthesis & Multi-Frame NM Grouping** (`src/imaging/nuclear_medicine.rs`).
  - **Section A Clinical Workstation Extras (all 7 complete, 100% i18n across 1,522 strings):**
    1. **Direct Visual Previews / Overlays** for Mammography ACR Fibroglandular Density Mask (`src/imaging/mammo_hanging.rs`), Nuclear Medicine ANT/POST Geometric Mean image, and Pixel-Wise MR DSC Perfusion `rCBV` map (`src/app/guided_view.rs`).
    2. **Reviewable AI Findings Panel & Library AI Badges (`✦`/`⚙`)** (`src/imaging/ai_review.rs`, `src/app/modals.rs`, `src/app/browser.rs`): Confirm / Correct / Discard each AI finding before inserting confirmed findings into the report; study rows show `⚙` while running and `✦` when ready/reviewed.
    3. **Couinaud Liver Segment Labelling (I–VIII)** (`src/imaging/couinaud.rs`, tab #21 in `src/app/guided_view.rs`): venous/portal landmark auto-classifier, 9-segment picker, focal lesion list with optional LI-RADS category, and 1-click report insertion.
    4. **Saved Study Reading Sessions ("Reopen where you left off")** (`study_session` table in `src/db.rs`, auto-save/auto-restore & manual Save/Restore in `src/app/mod.rs` & `src/app/browser.rs`).
    5. **Pixel-Verified Lossless Archive Recompression (DICOM RLE) + Audit Report** (`src/imaging/archive_compress.rs`, `src/app/browser.rs`, `src/app/modals.rs`): compresses uncompressed studies to RLE Lossless (`1.2.840.10008.1.2.5`) and verifies every single pixel bit-for-bit before replacing any file.
    6. **Dental CBCT / Panoramic (OPG) Suite** (`src/imaging/dental_cbct.rs`, tab #22 in `src/app/guided_view.rs`): Curved Dental Arch OPG projection, perpendicular transaxial cross-sections, Metal Artifact Reduction (MAR), ISO 3950 / FDI tooth numbering (`11–48`), and IAN canal safety clearance calculator.
  - **Section B.1 — Unified Local AI Models Manager** (`src/imaging/ai_models.rs`, `src/app/modals.rs`, `src/app/mod.rs`):
    - On-demand local Python/ONNX pack installer, offline-ready status/disk-size probe, local `.onnx`/checkpoint picker, and one-click pack removal for **TotalSegmentator**, **SynthSeg (Brain)**, **MedSAM2 (Point-Prompt 3D)**, **autoPET (PET-CT Tumour)**, **BraTS (Brain Tumour)**, plus **Custom Local AI Models (ONNX / CLI)**.
    - Pure-Rust clinical volumetric post-processors (work on both live AI run and manual NIfTI import): **SynthSeg** brain volumetrics (TIV, BPF, lateral ventricles, VBR, hippocampal L/R & asymmetry), **BraTS** RANO 2.0 subregions (`ET`, `TC`, `WT` + 3D diameters), and **autoPET** 3D 6-connected lesion count & total MTV — auto-synced into Reviewable AI Findings.

## Next / Optional future items

- **Section B.2 (deferred to-do):** Central Multi-User Server + Browser Web Viewer (LAN web viewer & sync server backed by SQLite/PostgreSQL).
- **Section C (owner review / parked):** Dictation integration (waiting on licence), web-portal login plugin (waiting on owner design), optional `CHOCOLATEY_API_KEY` / `WINGET_TOKEN` secrets, optional `v0.9.51` release (updating `README.md` + 11-language `docs/` website), and future IsiX syncs (last review point `c8f06a8d`).
