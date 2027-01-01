# CONTINUE: state on 01 Jan 2027

## Where things stand

- `master` is at **0.9.53** with tag **`v0.9.53`** released (live on GitHub Releases, Homebrew tap `CosmicTaco22/homebrew-sekhmetx`, Winget/Chocolatey workflows ready, and 11-language GitHub Pages website).
- Branch `antigrav/sekhmetx-work` is synced with `v0.9.53`.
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
  - Customizable Mouse Buttons & PACS Profiles, Smart Hanging Protocols, Automatic PACS/DICOMweb Prior-Study Prefetch, Dual-Energy / Spectral CT Toolkit (Beta, tab #23), True 3D Digital Subtraction CTA (Beta), PET SUV Computation Fix (GitHub Issue #3), Auto-Switch to Scroll on Study Open, and Smart Same-Patient Prior Delete Dialog.
- **0.9.53** (released in `v0.9.53`):
  - **Stripe-Free 4-Corner Global Shear-Warp MIP & MinIP + Per-Corner Keys-0.65 Cubic Peak Recovery** (`src/gpu_view.rs`, `src/volume.rs`, `src/imaging/cpr.rs`): eliminated concentric fingerprint/contour striping on curved ribs, clavicle, scapula, and thin airways/vessels across GPU thick-slab MPR MIP/MinIP, GPU 3D MIP (with crop/sculpt support), CPU MPR MIP/MinIP, and Curved MPR (CPR) MIP/MinIP, with 5–12× fewer texture fetches and 2D anisotropic curved-rib/airway regression tests.

## Next / Optional future items

- **Section B.2 (deferred to-do):** Central Multi-User Server + Browser Web Viewer (LAN web viewer & sync server backed by SQLite/PostgreSQL).
- **Section C (owner review / parked):** Dictation integration (waiting on licence), web-portal login plugin (waiting on owner design), optional `CHOCOLATEY_API_KEY` / `WINGET_TOKEN` secrets, and future IsiX syncs (last review point `c8f06a8d`).
