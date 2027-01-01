# Changelog

All notable changes to **SekhmetX** (formerly RDicom Viewer) are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [0.9.53] - 2027-01-01

### Fixed
- **Stripe-Free 4-Corner Shear-Warp MIP & MinIP (GPU MPR, GPU 3D MIP, CPU MPR & Curved MPR)** (`src/gpu_view.rs`, `src/volume.rs`, `src/imaging/cpr.rs`):
  - Replaced trilinear-then-max/min ray-marching — which averaged thin curved rib cortices (and curved airways) with adjacent lung/marrow across neighboring slices and columns and produced concentric fingerprint/contour rings — with a **single-pass 4-corner Global Shear-Warp projection** (`project-before-interpolate`) paired with **per-corner 1D overshoot-safe Keys-0.65 cubic peak recovery** along each sheared corner ray.
  - Eliminates both transverse slice/curvature rings (isotropic `0.7 mm` through anisotropic `2.5–4.0 mm` CTs, orthogonal and arbitrary oblique angles) and longitudinal half-voxel Gaussian peak bullseye rings on curved ribs, clavicle, scapula, and thin contrast vessels, while preserving 3D crop boxes and scissors sculpt masks.
  - Uses **5–12× fewer texture fetches** per pixel than the previous dense trilinear ray-march, making thick-slab (`≥ 50 mm`) and 3D MIP interaction noticeably faster and smoother.

## [0.9.52] - 2026-12-31

### Added
- **Customizable Mouse Buttons & Hospital PACS Profiles** (`src/settings.rs`, `src/app/viewport.rs`, `src/app/modals.rs`): new **Settings → Mouse Buttons & PACS Profiles** panel with 1-click presets (**SekhmetX / Horos**, **Philips IntelliSpace**, **Sectra**, **Carestream / Vue**, and **GE Centricity**), per-button drag assignment (`Left`, `Right`, `Middle`, `Side Back / Btn 4`, `Side Forward / Btn 5`), configurable scroll wheel (`Scroll Slices`, `Zoom`, `Window Level`), and **Invert scroll wheel direction** — while preserving Left-drag for ROI drawing tools and macOS `Ctrl+Rotate`.
- **Smart Hanging Protocols (Auto-Arrange by Phase, Sequence & Kernel)** (`src/imaging/smart_hanging.rs`, `src/app/mod.rs`, `src/ui/toolbar.rs`, `src/app/modals.rs`): automatically classifies and tiles studies with linked slices into clinical grids for **Multi-Phase CT** (`Non-Contrast → Arterial → Venous → Delayed`), **Multi-Sequence Brain/Body MR** (`T1 / T2 / FLAIR / DWI+ADC / T1+C / SWI`), and **Multi-Kernel CT** (`Soft Tissue | Lung | Bone` with matching default W/L presets); runs automatically on open (toggleable in Settings) and is available 1-click in the toolbar.
- **Automatic Prior-Study Prefetch from PACS / DICOMweb** (`src/net/prefetch.rs`, `src/app/mod.rs`, `src/app/browser.rs`, `src/app/modals.rs`): non-blocking background query across configured DIMSE PACS nodes and DICOMweb servers for the active patient's remote prior exams, deduplicated against already-local studies and surfaced as 1-click `☁ ↓` retrieve buttons right inside the Library **Priors** bar (plus an on-demand **☁ Check PACS Priors** button and optional automatic background download in Settings).
- **Dual-Energy / Spectral CT Toolkit (Beta)** (`src/imaging/dual_energy.rs`, tab #23 in `src/app/guided_view.rs`): pure-Rust two-material (Water / Iodine) Alvarez-Macovski spectral decomposition from paired Low-kVp and High-kVp CT series (auto-detected or manually picked) offering **Virtual Monoenergetic Images (`40–190 keV`)** with clinical quick presets, **Virtual Non-Contrast (`VNC`)**, quantitative **Iodine Concentration Overlay (`mg/mL`)**, **Uric Acid vs. Calcium Differentiation** (renal calculi & gout tophi), and 1-click **Insert into Report**.
- **True 3D Digital Subtraction CTA (`Pre-Contrast − Post-Contrast`, Beta)** (`src/imaging/angio.rs`, `src/app/mod.rs`, `src/ui/toolbar.rs`): added directly inside the **Angio (Beta)** popover — auto-detects the pre-contrast CT series in the same study, runs 3D rigid registration (`RigidTransform3D::register`) + parallel trilinear resampling + motion-tolerant 3×3×3 subtraction bone masking to erase skull base, spine, ribs, pelvis, and calcifications while preserving contrast-filled arteries (`petrous/cavernous ICA`, vertebrals), with 1-click bit-exact **Restore Bone / Undo**.
- **Smart Same-Patient Prior Study Delete Dialog** (`src/app/browser.rs`, `src/app/modals.rs`, `src/app/mod.rs`): when deleting a study for a patient who also has other unprotected local studies (e.g., downloaded prior exams for comparison), asks whether to remove **Only this study**, **Both studies (this + prior)**, or **Only the prior/other study** when 2 studies exist — or presents an interactive multi-study checklist (**Only this study** / **Select all** / **Only priors**) when 3+ studies exist.

### Fixed
- **PET SUV Computation Accuracy (GitHub Issue #3)** (`src/imaging/suv.rs`, `src/frame.rs`, `src/volume.rs`):
  - Fixed `Units = BQML` with `DecayCorrection = NONE`: now decays the injected dose to each slice's `AcquisitionDateTime` / `AcquisitionTime` and accounts for mean decay over `ActualFrameDuration (0018,1242)` (`(1 − e^(−λT)) / (λT)`), while guarding multi-frame `NONE` files lacking per-frame timing and preserving Philips `CNTS` scale factors.
  - Fixed derived / re-reconstructed `START` PET series where `SeriesTime > AcquisitionTime` (which previously inflated F-18 SUV by ~21% per 30 min): now selects the earlier of `SeriesTime` and `AcquisitionTime`.
  - Fixed DICOM `DT` UTC timezone offsets (`+HHMM`/`-HHMM`/`Z` and `TimezoneOffsetFromUTC (0008,0201)`): reconciles offsets cleanly and rejects ambiguous mixed-clock timestamp pairs instead of reporting inaccurate SUVs.
  - Normalized per-bed slice `suv_factor` values inside `Volume3D::from_series_checked` so 3D MPR, MIP, and PET Tumour Burden SUV readouts stay consistent across all bed positions.
- **Auto-Switch to Scroll Tool on Study Open** (`src/app/mod.rs`, `src/app/mpr_sync.rs`): opening or switching to a different study automatically resets the active tool to **Scroll** (and clears any unfinished drawing/stamp state) so you never carry a measurement tool into the next patient's exam by accident.

## [0.9.51] - 2026-12-31

### Added
- **Automatic CTA & MRA Angio Mode (Beta)** (`src/imaging/angio.rs`, `src/imaging/bone_removal.rs`, `src/ui/toolbar.rs`, `src/app/mod.rs`): new toolbar **Angio (Beta)** popover with 6 modality & region-tuned profiles (**CT Brain / Circle of Willis**, **CT Neck & Carotids**, **CT Abdomen & Pelvis**, **CT General / Runoff**, **MR Brain TOF / CE-MRA**, and **MR Neck & Body CE-MRA**). On contrast CT, uses automatic cortical-bone core seeding, 3D volume filtering (preserving small arterial calcified plaques), distance-limited geodesic trabecular expansion (protecting vessels contacting bone), bounded marrow-cavity fill, partial-volume rim cleanup, and arterial contrast-phase detection; on MRI, strips outer scalp/subcutaneous fat rinds and isolates 3D-connected vessel trees with auto-calibrated intensity windows. One-click switching to **3D MIP**, **3D VR Angio**, or **Thick-Slab MPR MIP**, with 1-click bit-exact **Restore Bone / Undo**.
- **Unified Local AI Models Manager & Clinical Analyzers (Beta packs)** (`src/imaging/ai_models.rs`, `src/app/modals.rs`, `src/app/mod.rs`): optional on-demand local Python/ONNX model packs installed into isolated folders (keeping the core installer lightweight and working offline once installed) for **TotalSegmentator** plus new Beta packs **SynthSeg (Brain)**, **MedSAM2 (Point-Prompt 3D)**, **autoPET (PET-CT Tumour)**, **BraTS (Brain Tumour)**, and **Custom Local AI Models (ONNX / CLI)**. Includes pure-Rust volumetric post-processors (working on live runs and imported NIfTI masks) for **SynthSeg** brain volumetrics (TIV, BPF, lateral ventricles, VBR, hippocampal L/R & asymmetry), **BraTS** RANO 2.0 subregions (`ET`, `TC`, `WT` + 3D diameters), and **autoPET** 3D 6-connected lesion count & total MTV.
- **Reviewable AI Findings Panel & Library AI Badges (`✦` / `⚙`)** (`src/imaging/ai_review.rs`, `src/app/modals.rs`, `src/app/browser.rs`): explicitly **Confirm (`✓`)**, **Correct (`✎`)** inline, or **Discard (`✕`)** each AI finding before inserting confirmed findings into the report; Study Browser shows `⚙` while AI is running and `✦` when results are ready/reviewed.
- **22 Guided Clinical Calculators & Direct Visual Map Overlays** (`src/imaging/{specialty_measurements,pirads_lungrads,couinaud,dental_cbct,mammo_hanging,breast_mr,mr_quant,nuclear_medicine,suv}.rs`, `src/app/guided_view.rs`):
  - **Prostate PI-RADS v2.1** (PZ/TZ/DWI/DCE scoring, gland ellipsoid volume, PSA density) and **Pulmonary Nodule Workup** (Fleischner 2017 & ACR Lung-RADS v2022).
  - **Couinaud Liver Segment Labelling (I–VIII)** with venous/portal landmark auto-selection, focal lesion list with optional ACR LI-RADS, and 1-click report insertion.
  - **Dental CBCT / Panoramic (OPG) Suite** with curved dental-arch panoramic projection, perpendicular transaxial cross-sections, Metal Artifact Reduction (MAR), ISO 3950 / FDI tooth numbering (`11–48` & `51–85`), and IAN canal / sinus safety clearance.
  - **Specialty Measurements Pack:** 3-axis Ellipsoid Volume & Cardiothoracic Ratio (CTR), Orthopaedics Suite (LLD, HKA bowing angle, Böhler's angle), Per-Vessel Coronary Calcium (`LM/LAD/LCx/RCA` Agatston + SCCT `CAC-DRS`), and Cath-Lab QCA (`RVD/MLD`, `%DS/%AS`, ACC/AHA lesion length, bifurcation angle).
  - **PET `SUL` (PERCIST 1.0 Janmahasatian/James lean body mass) & `SUVglc`**, plus live visual previews for **Mammography ACR Fibroglandular Density Mask**, **Nuclear Medicine ANT/POST Geometric Mean**, **Breast DCE-MRI 6-Colour Kinetic Map**, and **Pixel-Wise MR DSC Perfusion (`rCBV`) & DTI (`FA/MD/DEC-FA`)**.
- **Saved Study Reading Sessions ("Reopen where you left off")** (`src/db.rs`, `src/app/mod.rs`, `src/app/browser.rs`): automatically saves and restores layout, active viewport, series, slice, W/L, invert, colour map, and zoom per study (plus manual Save / Restore in the Study Browser menu).
- **Pixel-Verified Lossless Archive Recompression (DICOM RLE)** (`src/imaging/archive_compress.rs`, `src/app/browser.rs`, `src/app/modals.rs`): right-click any study to recompress uncompressed DICOM files to standard DICOM RLE Lossless (`1.2.840.10008.1.2.5`) with bit-for-bit pixel read-back verification and a copyable audit report.
- **DICOM Basic Grayscale & Color Print Management SCU + SCP** (`src/net/dicom_print.rs`, `src/app/film_view.rs`): print Film Sheets directly to hospital DICOM film printers or test against the built-in Print SCP receiver.
- **Workstation Ergonomics & Teaching Tools** (`src/imaging/spine_stamp.rs`, `src/imaging/vr_presets.rs`, `src/sculpt.rs`, `src/net/url_fetch.rs`, `src/app/modals.rs`):
  - **Spine & Rib Auto-Numbering Stamp** (`C2→C7`, `T1→T12`, `L1→S1`, `Rib 1→12`).
  - **3D Pick (`Shift+Click` on 3D VR / 3D MIP)** jumping MPR crosshairs directly to the clicked 3D surface.
  - **3 Extra CT 3D VR Presets:** Airways (Bronchial Tree), Renal Calculi, and Dental / Maxillofacial.
  - **Open Study from URL** (`Ctrl/Cmd+Shift+U`, auto-rewriting Google Drive & Dropbox share links).
  - **Bounce Cine (`⇄`) & Runs Grid Overview (`Runs`)**, **5F–8F Catheter & 25/100 mm Calibration Presets**, **Guided Direct Modality Receive LAN Card**, and **`F1` Quick-Start & Keyboard Shortcuts Guide**.
- **Upstream Sync & Packaging Improvements** (`src/net/retrieve.rs`, `.github/workflows/{release,publish-packages}.yml`, `packaging/chocolatey/sekhmetx.nuspec`): synced IsiX upstream commit `c8f06a8d` (`DatabaseRefreshPlan::movie_order` 4D phase order), added first-time + incremental `microsoft/winget-pkgs` PR automation, standalone `Publish Package Managers` workflow, and pinned jsDelivr CDN icon URL for Chocolatey moderation compliance.

### Fixed
- **Windows 11 Seamless Native Title Bar & Uniform Chrome** (`src/ui/theme.rs`, `src/app/mod.rs`): synced the native OS window theme (`ViewportCommand::SetTheme`) and Windows 11 DWM title bar attributes (`DWMWA_USE_IMMERSIVE_DARK_MODE`, `DWMWA_CAPTION_COLOR`, `DWMWA_TEXT_COLOR`, `DWMWA_BORDER_COLOR`) directly to SekhmetX's active toolbar chrome colour (Dark, OLED black, Light, or accent-tinted chrome) across both the main window and the detached Library window, and removed the top toolbar border seam so the header is completely uniform.
- **Movable, Resizable & Scrollable Settings and Dialog Windows** (`src/app/modals.rs`): replaced static centered anchors on Settings, PACS/DICOMweb, Local AI Models, Teaching Slides, Quick-Start (`F1`), Crash Log, and First-Run windows with dynamically screen-clamped, draggable, resizable, vertically scrollable windows so nothing ever clips off-screen when the app is unmaximized or on smaller displays.

## [0.9.50] - 2026-12-24

### Added
- **Two-Stage Slab Thickness Scale Beyond 50 mm** (`src/imaging/slab_scale.rs`, `src/ui/toolbar.rs`): keeps fine exponential control up to a marked **50 mm main stop** (track notch + magnetic detent) and extends past 50 mm through clean clinical extra stops (`75`, `100`, `125`, `150`, `200`, … up to **Full** volume thickness), plus a **`▾`** quick-stops menu beside the thickness box.
- **GPU-Accelerated In-Viewport Mosaic / Lightbox Mode** (`src/app/viewport.rs`, `src/ui/toolbar.rs`): switch any viewport to a `2×2`, `3×3`, or `4×4` multi-slice GPU lightbox with page-step wheel scrolling and double-click to zoom into any tile.
- **Interactive Film Sheet Composer Modal** (`src/report/film_composer.rs`, `src/app/film_view.rs`): arrange study slices and key images into multi-page `1×1`–`3×4` grids and export dark-film or white-paper PDF sheets.
- **Mammography / Tomosynthesis 4-View Hanging Protocol & ACR Density** (`src/imaging/mammo_hanging.rs`, `src/app/mod.rs`): automatic `RCC / LCC / RMLO / LMLO` hanging for `MG`/`BTO` studies with chest-wall orientation and an ACR BI-RADS `A–D` breast density estimator.
- **DICOM `RTSTRUCT` Export & Import + 2D Stack Motion Correction** (`src/imaging/rtstruct.rs`, `src/imaging/motion_correction.rs`, `src/app/mod.rs`): export/import radiotherapy contour sets (`1.2.840.10008.5.1.4.1.1.481.3`) and run rigid 2D slice-to-slice motion correction on dynamic or shaky stacks.
- **Binary glTF 2.0 (`.glb`) 3D Surface Export** (`src/imaging/mesh_io.rs`): export smooth-normal 3D surface meshes ready for web viewers, presentations, and 3D software alongside `.stl`, `.3mf`, `.obj`, and `.ply`.
- **Parathyroid MIBI, Salivary Gland NM & DCE-MRI Extended Tofts** (`src/imaging/nuclear_medicine.rs`, `src/imaging/mr_quant.rs`, `src/app/guided_view.rs`): adds dual-phase Tc-99m MIBI parathyroid washout, salivary gland uptake/excretion indices, and Extended Tofts DCE-MRI (`Ktrans`, `ve`, `vp`, `kep` with Parker AIF).
- **ROI Horizontal Mirroring (`L ↔ R`) & Cross-Viewport Cloning** (`src/app/mod.rs`, `src/app/viewport.rs`): flip measurements horizontally for contralateral comparison and clone ROIs onto linked or other open viewports.
- **Library Worklist Upgrades & Multi-Monitor Persistence** (`src/db.rs`, `src/settings.rs`, `src/main.rs`, `src/app/{mod,browser,modals}.rs`): adds study status (`Unread / In Progress / Dictated / Finalized / Teaching`), delete protection (`🔒`), hidden series drawer, worklist priority (`STAT / Urgent / Routine`) & deadlines, prior-studies quick-compare bar, attached external PDFs, multi-monitor window layout memory, and additional Library storage folders.

### Fixed
- **Smooth Ribs, Scapula & Torso Bones in Thick-Slab MIP and 3D VR** (`src/gpu_view.rs`, `src/volume.rs`, `src/imaging/cpr.rs`): eliminated concentric wood-grain/contour banding on thin curved bones at 50 mm+ MIP and in 3D VR by raising slab sampling to sub-voxel stepping (up to 512 GPU / 256 CPU & CPR), adding ray jitter and 5-plane integer-grid Catmull-Rom cubic peak/trough reconstruction, raising 3D VR step density up to 1,536 steps (offscreen-cached at 0% idle GPU), adding overshoot-safe cubic Z interpolation for thicker-slice body CTs, and refining outer cortical bone surface crossings.
- **Cross-Study 3D CT Registration & macOS Manual Rotation** (`src/volume.rs`, `src/app/mpr_sync.rs`, `src/app/viewport.rs`): improved automatic alignment for chest/abdomen/TAP studies with opposite Z offsets or large patient roll, fixed `Ctrl`/`Cmd+Rotate` manual orientation on macOS, and added **Lock 3D Sync**.

## [0.9.49] - 2026-12-21

### Added
- **Longitudinal Lesion Follow-Up, VDT & RECIST 1.1** (Guided Clinical Measurements → **Lesion Follow-Up & VDT**; `src/imaging/lesion_followup.rs`, `src/app/guided_view.rs`): multi-timepoint lesion tracker with 1-click **Use open study dates**, exponential Volume Doubling Time (Schwartz 1961; Fleischner / BTS `<400 d`, `400–600 d`, `>600 d`), and RECIST 1.1 response grading (`CR` / `PR` / `SD` / `PD`) with nadir tracking.
- **PET Tumour Burden Quantification** (Guided Clinical Measurements → **PET Tumour Burden**; `src/imaging/pet_burden.rs`, `src/app/guided_view.rs`): 3D 6-connected whole-body lesion extraction directly on the active PET volume for **FDG** (MTV / TLG), **PSMA** (PSMA-TV / TL-PSMA), and **DOTA / SSTR** (SSTR-TV / TL-SSTR) using Fixed SUV, PERCIST Liver (`1.5 × mean + 2 × SD`), or `% SUVmax` thresholds — computing lesion count, total MTV, total TLG, `SUVmax`, 1-cm³ spherical `SUVpeak`, `SUVmean`, and a ranked lesion table.
- **Breast MRI Kinetics & Landmarks** (Guided Clinical Measurements → **Breast MRI & Kinetics**; `src/imaging/breast_mr.rs`, `src/app/guided_view.rs`): DCE-MRI time-intensity table with live colour-coded curve preview, initial enhancement speed (Slow / Medium / Fast), Kuhl delayed curve typing (**Type I Persistent**, **Type II Plateau**, **Type III Washout**), PEI, MSI, SER, ACR BI-RADS composition (`A–D`) & BPE, clock-face localization, and nipple / skin / pectoralis distances (with `≤ 2 mm` abutment alert).
- **Nuclear Medicine Scintigraphy Calculators** (Guided Clinical Measurements → **Nuclear Medicine**; `src/imaging/nuclear_medicine.rs`, `src/app/guided_view.rs`): 4 quantitative modes following SNMMI / EANM guidelines — **Renogram (MAG3 / DTPA)** split function & diuretic `T1/2` obstruction grading, **Gastric Emptying** geometric mean with automatic Tc-99m physical decay correction (`0–4 h`), **HIDA GBEF**, and **DMSA split function & Thyroid RAIU**.
- **MR Diffusion / IVIM, DTI & DSC Perfusion** (Guided Clinical Measurements → **MR Diffusion & Perfusion**; `src/imaging/mr_quant.rs`, `src/app/guided_view.rs`): multi-`b` log-linear **ADC** with two-step IVIM true diffusion **D** and perfusion fraction **f (%)**, **DTI** (`FA`, `MD`, `AD`, `RD`) from principal eigenvalues, and **DSC Perfusion** (`rCBV`, `rCBF`, `MTT`, `Tmax`) with Law (`rCBV > 1.75`) and DEFUSE 3 (`Tmax > 6 s`) flags.
- **Structured BI-RADS · LI-RADS · ACR TI-RADS Report Pickers** (Report Editor; `src/report/rads.rs`, `src/app/report_view.rs`): collapsible structured scoring bar with ACR BI-RADS (`0`–`6`), ACR LI-RADS (`LR-NC`, `LR-1`–`LR-5`, `LR-M`, `LR-TIV`), and interactive 5-feature ACR TI-RADS (`TR1`–`TR5`) point calculator with size-based FNA/follow-up recommendations and 1-click insertion into the report.
- **DICOM Encapsulated PDF (`.dcm`) Report Export** (Report Editor → **Export DICOM PDF…**; `src/report/encapsulated_pdf.rs`, `src/app/report_view.rs`): wraps rendered PDF reports (including key images) into standards-compliant DICOM Encapsulated PDF Storage (`1.2.840.10008.5.1.4.1.1.104.1`, Modality `DOC`) preserving patient metadata and the active study's `StudyInstanceUID` for PACS archiving.
- **4-Level Viewport Overlay Cycling** (`src/app/mod.rs`, `src/app/overlays.rs`, `src/app/viewport.rs`, `src/ui/toolbar.rs`): click the toolbar **Overlay** button, open **View → Overlays**, or right-click any viewport to switch between **Full**, **Minimal**, **Anonymized (no PHI)** (hides patient identity & study date while preserving scan parameters for teaching and tumour boards), and **Off**.

## [0.9.48] - 2026-12-17

### Added
- **Guided Clinical Measurements Suite** (ROI menu → **Guided Measurements…**; `src/imaging/guided_measurements.rs`, `src/app/guided_view.rs`): nine literature-backed quantitative tools with published reference ranges, severity indicators, **Copy Summary**, and one-click **Insert into Report**:
  - **MRPI & MRPI 2.0** (Quattrone et al., *Radiology* 2008; *Neurology* 2018)
  - **Evans Index & Callosal Angle** (Evans 1942; Ishii et al., *AJNR* 2008)
  - **L3 Body Composition** — SMA, SMI, SMD, VAT, SAT with one-click estimation directly from the active axial CT slice (Prado et al., *Lancet Oncol* 2008; Martin et al., *JCO* 2013)
  - **MR Liver Fat (PDFF) & Iron ($R_2^*$ / LIC)** — dual-echo IP/OP fat fraction, direct PDFF/R2\* readouts, and signal-weighted multi-echo $T_2^*$ decay fit with 1.5 T / 3.0 T Wood calibration (Reeder et al., *JMRI* 2011; Wood et al., *Blood* 2005)
  - **CT Emphysema Quantification** — whole-lung and per-lobe (or 6-zone automatic HU) LAA-950%, LAA-910%, Perc15, and Mean Lung Density computed directly on the active 3D CT volume (Gevenois et al., *Radiology* 1996; COPDGene)
  - **Genant Vertebral Fracture Grading** — Grade 0–3 with wedge / biconcave / crush morphology (Genant et al., *JBMR* 1993)
  - **Aortic Diameters Perpendicular to Centre Line** — ACC/AHA 2022 station thresholds with direct import from the active Curved MPR cross-section
  - **Cervical Lymph-Node Levels (I–VII & Retropharyngeal)** — anatomical boundary guide, Som et al. (*AJR* 2000) level-specific short-axis cutoffs, S/L ratio, and RECIST 1.1 target flag
  - **Nasopharynx Cephalometry (A/N Ratio)** — Fujioka et al. (*AJR* 1979) grading
- **RSNA RadReport Structured Reporting Library** (`assets/templates/radreport.json`, `src/report/mod.rs`, `src/app/report_view.rs`): bundles all 434 public RSNA RadReport structured radiology report templates across 16 languages directly inside the Report Editor, with instant search by title, subspecialty, or template ID, source filter tabs (**All / Starter / RadReport**), and an optional all-languages toggle.
- **Study Library Patient Age & Finder/Explorer Multi-Selection** (`src/app/browser.rs`, `src/app/overlays.rs`): added a sortable **Age** column (`56y`, `8m`, `14d`) next to Patient Name, removed the checkbox column in favor of native Finder/Windows Explorer selection (**Click**, **Ctrl/Cmd+Click**, **Shift+Click** ranges, **Ctrl/Cmd+A**, **Esc**), and added 1-click **Compare (2–4)** directly from selected studies in the Library toolbar and right-click menu.
- **Streamlined Viewport Comparison UX** (`src/ui/toolbar.rs`, `src/app/viewport.rs`, `src/app/mpr_sync.rs`): replaced the cumbersome Compare checkbox dropdown with a 1-click **Compare** toggle (2 viewports) and an interactive **Click-to-Pick** mode (3+ viewports), always-visible clickable **`🔗 Linked`** / **`○ Unlinked`** badges directly on every viewport, and direct **Link & Compare / Unlink / Compare All** actions in the viewport right-click menu.
- **11-Language Landing Website & Synthetic AI Showcase** (`docs/index.html`, `docs/i18n.js`, `docs/app.js`, `docs/styles.css`, `docs/screenshots/*.png`): localized the entire landing website into all 11 app languages with automatic browser detection and a navbar switcher, upgraded the showcase screenshots with realistic AI-generated synthetic abdominal CT anatomy, and placed a subtle AI-illustration disclaimer in the page footer.

## [0.9.47] - 2026-12-17

### Added
- **DICOM TLS on PACS client & SCP receiver** (`src/net/tls.rs`, `src/net/rnet/{dimse,scu,scp,error}.rs`, `src/net/pacs_ops.rs`, `src/app/modals.rs`; ported from IsiX `TLSVerificationPolicy.swift` and `TLSNodeSettings.swift`): full TLS (`rustls` + `ring` via `dicom-ul/sync-tls`) across C-ECHO, C-FIND (study & series), C-GET, C-MOVE, C-STORE, Modality Worklist, Storage Commitment, and the built-in SCP receiver — with fail-closed peer verification (`Require` / `Verify` / `Ignore`), custom hospital CA PEM bundles, mutual-TLS client certificates, and plain-language TLS certificate errors.
- **Retryable DICOM send queue** (`src/net/send_queue.rs`, `src/net/pacs_ops.rs`, `src/app/modals.rs`; ported from IsiX `DICOMSendQueue.swift`, `DICOMSendRetry.swift`, and `DICOMSendRequest.swift`): selectable retry policies (`No retry`, `Retry 5×`, `Retry 1 h`, `Retry 12 h`) that retry only unsent files every 30 s while releasing their concurrency slot during waits and reporting failures once on the final attempt.
- **Retrieve concurrency guard & persistent inventory** (`src/net/retrieve.rs`, `src/net/pacs_ops.rs`; ported from IsiX `RetrieveMoveQueue.swift`, `RetrieveFallback.swift`, `RetrieveRules.swift`, and `RetrieveInventory*.swift`): prevents duplicate concurrent retrieves on the same PACS node, tracks expected/received/derived/failed instances with series-level fallback planning, and persists JSON retrieve manifests.
- **WADO retrieve rules & credential hygiene** (`src/net/wado_rules.rs`, `src/net/dicomweb.rs`; ported from IsiX `WADORetrieveRules.swift`, `WADOCredentialRules.swift`, and `WADOOriginalSyntax.swift`): validates `DICM` magic on WADO-RS payloads so proxy HTML login pages are rejected cleanly, enforces same-origin redirect credential rules, and remembers endpoints refusing `transferSyntax=*`.
- **RIS deep-link requests** (`src/net/ris.rs`, `src/main.rs`, `src/app/mod.rs`; ported from IsiX `RISRequestRules.swift`): parses `sekhmetx://`, `horos://`, and `osirix://` `DisplayStudy` / `DisplaySeries` links on launch, validates retrieve filters against empty/wildcard-only queries, and redacts URL queries and credentials before display.
- **Dedicated GitHub Pages landing website** (`docs/index.html`, `docs/styles.css`, `docs/app.js`, `.github/workflows/pages.yml`): reading-room dark theme with OS-detecting live GitHub Releases download links, workstation preview tabs, interactive capabilities explorer, copyable Homebrew/Winget/Chocolatey/AUR commands, and automatic deploy workflow.

## [0.9.46] - 2026-12-17

### Added
- **DICOM SEG reading and writing** (Anatomy / Study Mode modal & Brush Operations menu; ported from IsiX `MaskSegmentationExchange.swift` & `DicomSEG.swift` in `src/imaging/dicom_seg.rs`): exports both 3D anatomy/label masks and painted **Brush ROIs** as standards-compliant BINARY DICOM Segmentation Storage (`1.2.840.10008.5.1.4.1.1.66.4`) `.dcm` files with Bradford D50 CIELab display colours, coded segment metadata, and source-slice references; imports BINARY, FRACTIONAL, and LABELMAP DICOM SEG `.dcm` files aligned to the active series by SOP Instance UID / Frame Number or 3D LPS patient coordinates.

### Fixed
- **Release packaging metadata path (`.github/workflows/release.yml`):** staged `SHA256SUMS` and `RELEASE_NOTES.md` in a single `release-metadata/` folder before uploading so the Homebrew, Winget, and Chocolatey release jobs read them cleanly.

## [0.9.45] - 2026-12-17

### Added
- **Accurate NASCET vessel stenosis and coronary plaque analysis** (Curved MPR → **Stenosis**; ported from IsiX `StenosisMeasurement.swift`, `StenosisPlaque.swift`, and `StenosisSummary.swift` in `src/imaging/stenosis.rs`): replaces the temporary single-threshold estimate with per-section lumen segmentation relative to centerline contrast, reference-anchored calcified plaque exclusion (with adjustable **Edge %**, **Ca %**, and **Margin mm**), stent-strut ring and neointima exclusion, minimum Feret & equivalent diameters, **Carotid** (distal NASCET reference) and **Coronary** (linearly interpolated proximal + distal reference plus outer-wall plaque volume and Lipid/Fibro-fatty/Fibrous/Calcium HU bands) presets, live lumen & excluded-hole contours overlaid on the perpendicular cross-section, shaded reference zones on the area chart, and **Copy Summary**.

## [0.9.44] - 2026-12-17

### Fixed
- **macOS in-app updater and `.app` signing (`src/updater.rs`, `.github/workflows/release.yml`):** updating SekhmetX from inside `SekhmetX.app` now updates `Contents/Info.plist`, clears extended-attribute detritus/quarantine, ad-hoc re-signs `SekhmetX.app` (`codesign --force --deep --sign -`), refreshes LaunchServices, and relaunches via `open -n` — fixing *"The application 'SekhmetX.app' can't be opened."* after in-app updates on Apple Silicon Macs. Release builds also pin `MACOSX_DEPLOYMENT_TARGET=12.0` (`LSMinimumSystemVersion` 12.0) and ad-hoc sign and verify `SekhmetX.app` before zipping.

### Added
- **Homebrew, Winget, and Chocolatey release packaging (`packaging/`, `docs/PACKAGING.md`, `.github/workflows/release.yml`):** every tagged release now generates a macOS **Homebrew Cask** (`Casks/sekhmetx.rb` with automatic quarantine removal and ad-hoc signing), **Winget** v1.10.0 multi-file manifests for Windows x64 and ARM64 Inno Setup installers, and a **Chocolatey** `.nupkg` package — with optional automatic publishing to each channel once repository secrets are configured.

## [0.9.43] - 2026-12-17

### Added
- **Progressive cinematic 3D volume rendering** (3D VR toolbar → **Cinematic**; from IsiX 6.1.5): computes single-scattering volumetric soft shadows from an extended area light source and progressively refines up to 64 samples while the 3D view is still (dropping back to `~0%` idle GPU once converged, and resetting smoothly on orbit/clip/preset changes). Includes the ported `CinematicSequence` sample accumulator (`src/imaging/cinematic.rs`).
- **JPEG XL DICOM transfer syntaxes** (from IsiX 6.1.5): decodes **JPEG XL Lossless** (`1.2.840.10008.1.2.4.110`), **JPEG XL JPEG Recompression** (`1.2.840.10008.1.2.4.111`), and **JPEG XL** (`1.2.840.10008.1.2.4.112`) images via `dicom-rs` + `jxl-oxide`, validates bare codestream and ISO BMFF container signatures in the decode guard (`src/decode_guard.rs`), and negotiates JPEG XL & HTJ2K transfer syntaxes in PACS transfers (`src/net/rnet/scu.rs`).

## [0.9.42] - 2026-12-17

### Added
- **Painted mask (Brush) ROIs and Brush Operations** (ROI menu & right-click palette; from IsiX 6.1.5): paint pixel-accurate mask ROIs with an adjustable circular brush (`[` / `]` to resize; toggle **Erase** or hold `Alt` to erase), persisted compactly in the library database and exported to DICOM SR. Includes **Dilate**, **Erode**, **Close holes**, **Open / smooth**, **Merge Brush ROIs**, and **Convert Brush to Polygon** (`src/roi/brush.rs`).
- **Whole-structure 3D Volume and 3D Diameters on multi-slice masks** (from IsiX 6.1.5): when a painted Brush ROI with the same structure name spans two or more slices, its callout reports both per-slice statistics (Area, Mean, SD, Min, Max) and whole-structure 3D volume ($\text{cm}^3$) plus orthogonal 3D diameters ($d_x \times d_y \times d_z$ mm).
- **Repulsor ROI editing tool** (ROI menu & right-click palette; from IsiX 6.1.5): drag an adjustable circular repulsor (`[` / `]` to resize) across polygon, pencil, open-polygon, or point ROIs to smoothly push vertices to the circle edge with automatic neighbour resampling and single-step undo.
- **Undoable planar CT Bone Removal** (ROI menu & right-click palette → **Bone Removal (CT click)**; from IsiX 6.1.5): click any bone (`250–2000 HU`) on a CT series to grow the connected 3D bone structure in the background and apply IsiX's planar-only margin (2D disc dilation 10 px, erosion 6 px, never leaking across slices) across all affected slices and 3D MPR/VR views. Original Hounsfield units are stored in compact run-length patches for exact **Undo / Redo Bone Removal** without modifying files on disk (`src/imaging/bone_removal.rs`).

## [0.9.41] - 2026-12-17

### Added
- **Separate precise-mouse settings for measurements and zoom** (Settings; from IsiX 6.1.5): enable reduced pointer sensitivity independently for dragging ROI handles/bodies and for zooming (Zoom tool or right-drag zoom).
- **ROI label visibility controls** (ROI menu and Settings; from IsiX 6.1.5): hide measurement callout labels to keep busy images clear, or show the label only for the currently selected ROI (live previews stay visible while drawing).
- **Interactive 3D crop-box handles** (3D VR toolbar → **Crop Box**; from IsiX 6.1.5): show the 3D clipping box directly over the volume with 6 colour-coded, draggable face handles (`X-`/`X+`/`Y-`/`Y+`/`Z-`/`Z+`) for quick cropping alongside the Clip sliders.
- **Previous-study lone-window colour and "Previous" badge** (Settings; from IsiX 6.1.5): when opening an older study of a patient who has a newer exam in the library, even in a single 1×1 viewport, its border is tinted with the patient's study-rank colour and shows a clear **Previous** badge (both configurable in Settings).
- **Opened / Not Opened tracking, Recent studies, and crash-safe import journal** (Study Browser & Library view; from IsiX 6.1.5): newly imported studies show an unread accent dot until opened; right-click any study (or multi-selection) to **Mark as Opened** / **Mark as Not Opened**; filter quickly with **Recent** (sidebar pill and Smart Album) and **Not Opened** (Smart Album); interrupted library copies recover cleanly on next launch via the `COPIED.noindex` journal.

## [0.9.40] - 2026-12-16

### Added
- **Cross-slice 3D measurements (Length and Open Polygon)** (from IsiX 6.1.5): click a point on one slice, scroll to another slice, and place the remaining point(s) to measure exact 3D patient-space length or path length across slices. Endpoints and vertices keep their exact clicked patient-space coordinates through handle/body editing, scrolling, MPR projection, CSV/SR export, and saving to the library; any older pre-revision-2 measurements are upgraded once on load.
- **Copy and Paste ROIs across series with different pixel spacing** (`Ctrl+Shift+C` / `Ctrl+Shift+V`, ROI menu, and right-click menu; from IsiX 6.1.5): ROIs copied from one series and pasted onto another keep their physical size and position in millimetres when both images have 3D patient coordinates, or stay on their drawn pixels on unpositioned radiographs, with a clear status note whenever the two pixel spacings differ.
- **Redo ROI (`Ctrl+Y` / `Ctrl+Shift+Z`)** and **atomic multi-slice batch undo/redo** (from IsiX 6.1.5): ROI creation, handle/body dragging, pasting, clearing, and multi-slice ROI interpolation each record a single undo/redo step, while empty or no-op batches leave the undo and redo history untouched.

### Fixed
- **Safe redraw after clearing or batch-removing ROIs** (from IsiX 6.1.5): clearing ROIs from the right-click menu or toolbar now records undo, persists the removal to the library database, and clears any active selection, drag, or text-edit handle so redraws never reference removed ROIs.

## [0.9.39] - 2026-12-16

### Added
- **Export Image as DICOM (16-bit)…** (Export menu and right-click menu): saves the current 2D slice or MPR plane as a DICOM file using IsiX 6.1.5's derived-image rules. Changes to pixels (flips, rotations, filters, thick slabs, or MPR reformats) are marked `DERIVED\SECONDARY`, lossy compression history is kept, and source overlays, shutters, collimators, and detector placement tags that no longer match the exported pixels are removed. On 16-bit digital radiographs (`DX`, `MG`, `IO`), detector calibration is preserved and rescaled when the image is resampled.

### Fixed
- **Radiograph calibration** (from IsiX 6.1.5): unpositioned projection radiographs that already carry an independently calibrated pixel spacing keep it as-is even when magnification correction is turned on; estimated magnification is applied only to unpositioned radiographs whose spacing comes from the detector (`ImagerPixelSpacing`).
- **Half-pixel grid alignment** (from IsiX 6.1.5): aligned slice centres, 3D orthogonal MPR crosshairs (display and drag), live MPR cursor readouts, non-3D fusion hover lookup, and region-growing seeds with the centre of the first pixel so overlays and exported MPR planes stay lined up with the displayed pixels.

## [0.9.38] - 2026-12-15

### Fixed
- The automatic checks on GitHub failed with Rust 1.100, whose code checker added a rule (`as_chunks` instead of `chunks_exact` with a constant size) that two places broke; the app itself was not affected. Checks now also run here with Rust 1.100.

## [0.9.37] - 2026-12-15

This release gathers the work of 0.9.19 to 0.9.36 (listed below) and adds:

### Added: automatic searches (from IsiX/Horos), beta
- **Automatic searches** (PACS window → DICOM PACS): save the current search (patient, modality, date choice) for a node; it runs every so many minutes, and with **retrieve** on, new studies that are not fully in the library are fetched and added, optionally with the patient's earlier studies of the same modality. IsiX's rules decide what is fetched: no two studies of the same accession number, nothing fetched in the last hour again, at most ten a run.

### PACS work in this release, in short
- A fuller PACS client from Ruthos (C-GET, series, worklist, storage commitment, network problems in plain words), autorouting from IsiX/Horos, a receiver that can answer other machines' searches and retrieves with an allowed-devices list, date choices in the search, and automatic searches. All are beta: tested against an in-process test PACS, not yet against a hospital PACS.

## [0.9.36] - 2026-12-15

### Added: a new receiver that also answers searches (Ruthos, IsiX/Horos), beta
- The DICOM receiver is rebuilt on the dicom-rs network library (after Ruthos): images sent to it (C-STORE), echo, and a PACS's later confirmation of what it holds (storage commitment).
- **Answer other machines' searches and send studies they ask for** (off by default): other DICOM devices can search this library at study, series and image level (C-FIND, with IsiX's matching rules for wildcards, date ranges, modalities and UID lists) and have studies sent to one of the configured nodes (C-MOVE, by its AE title).
- **Accept only these devices**: a list of allowed AE titles, each optionally from an address or subnet (`192.168.1.0/24`); others are refused and named in the status line.
- **Date choices in the PACS search** (from IsiX): today, yesterday, the day before, the last 2 or 7 days, last month, 2 or 3 months, last year.

### Removed
- The old hand-written receiver.

## [0.9.35] - 2026-12-15

### Added: autorouting (from IsiX/Horos), beta
- **Routing** tab in the PACS window: rules that send studies arriving through the receiver or a watch folder on to other DICOM nodes, as Horos's autorouting does. Each rule has a destination node, a filter (modality, words in the name, ID, description or accession), which files (every image, received or imported, made in SekhmetX), images only, up to ten earlier studies of the same patient (optionally of the same modality or a similar description; each is sent to a node at most once in three hours), retries if sending fails, an optional "ask the node first whether it has the study already", and when to send: at once, after some hours, or every day between two times (a window may cross midnight).
- A rule whose destination is missing, switched off or shared by two nodes says so once and sends nothing; a failed send is said once per node and tried again every minute while the rule's retries last.
- Each node has **Routing may send here**, on for existing nodes.

## [0.9.34] - 2026-12-15

### Added: a fuller PACS client (from Ruthos), beta
- **Retrieve with C-GET** as well as C-MOVE: C-GET brings the images back over the same connection, so the PACS does not need to know this computer's address. Each node has **Retrieve with**: Automatic (C-GET, else C-MOVE, the new default), C-GET or C-MOVE.
- **Series**: list a study's series on the PACS and retrieve just one.
- **Modality worklist (MWL)**: the procedures scheduled for a date (and modality), with patient, ID, accession and procedure.
- **Storage commitment**: tick **Ask it to confirm** and, after sending, the PACS is asked to confirm it holds every image.
- Sending converts compressed images the PACS does not accept, after the same safety checks as opening them.
- **Network problems in plain words**: a wrong address, closed port, unknown AE title, unreachable network or a PACS that does not know SekhmetX each get a sentence saying what to check, with this computer's AE title, address and port to give the PACS administrator.
- Nodes set to TLS keep the previous client for echo, search, send and C-MOVE.

## [0.9.33] - 2026-12-15

### Added: teaching cases (from Ruthos)
- **Export as Teaching Case…** (Export menus): the active study as a de-identified copy under a teaching case, in a folder named after the case's reference. The patient's name and ID become the case's (suggested `CASE^0001`, `TEACH-2026-0001`), every date, the birth date included, moves back by the case's own random offset (one to ten years), so ages and intervals stay true, and times of day are kept; **Keep the season** moves dates by whole years. UIDs are replaced from the case's secret, so exporting the same study into the same case again gives the same UIDs and replaces the earlier copy. An optional title becomes the study description. The copy goes through the same check as any anonymized copy.
- **Teaching register**: which study each case came from is kept only in this library; a study already in a case is offered that case again. A case can be removed from the register.

## [0.9.32] - 2026-12-15

### Added: magnification correction (from Ruthos), off by default
- Settings → **Correct radiograph lengths for magnification (estimated)**. On radiographs (CR, DX, RF, XA, MG…) that state their Estimated Radiographic Magnification Factor and whose spacing is not declared calibrated, lengths are divided by that factor, giving the size in the patient rather than at the detector. Such values are marked **≈** and the corner says "Scale: corrected for magnification (estimated)". Off by default, as values then differ from Horos's.

## [0.9.31] - 2026-12-15

### Added: scanner blanking templates (from Ruthos)
- For machines that burn the patient's details into the image: draw rectangles over that text with the Rectangle tool, then right-click → Export → **Scanner Blanking Template** → **Save Rectangles Drawn Here**. Every later anonymized copy from the same scanner (maker, model and image size) has those areas blanked, also inside an ultrasound image region when a machine puts its header band there. **Remove This Scanner's Template** forgets it. Images that do not name their scanner cannot get a template.

## [0.9.30] - 2026-12-15

### Added: share a study with a page to open first (from Ruthos)
- **Share Study (with a page to open first)** (Export menus), as a folder or as one zip file: the study as standard DICOM with a DICOMDIR (any viewer or PACS reads it), the study's key images as plain pictures with their measurements, and a **Read me first** page that opens on any phone, tablet or computer, listing the study and showing the key images. The folder is named after the patient, modality and date, and only takes its name once it is complete. Measurement reports saved in the study go with it.

## [0.9.29] - 2026-12-15

### Added: lighter 3D surfaces (from Ruthos)
- **Export 3D Surface** now asks how much detail to keep: all triangles, half, a quarter or a tenth. Fewer triangles make much smaller files for 3D printing and sharing while keeping the shape (a ball keeps its volume within 2% with a tenth of its triangles), and the surface stays closed, so a printable model stays printable. Works for STL, 3MF, OBJ and PLY.

## [0.9.28] - 2026-12-15

### Added: a check of every anonymized copy (from Ruthos)
- After an anonymized DICOM export, each written file is read back and compared with the originals. Anything that could still identify the patient is listed: a word from the patient's name or ID, the accession number, institution, station, device serial number or staff names in any text at any depth, an original UID or date, or a private, curve or overlay attribute. Tick **Blank** beside a descriptive text and **Blank and check again**; **Keep the copy** accepts words left in descriptive texts; **Delete the copy** removes it. Names, IDs, original UIDs and dates can never be accepted.
- The command-line tool interface (`--mcp`, `anonymize_study`) reports the same check.

### Changed
- Anonymized export now also replaces every other date (instance creation, calibration, procedure steps…), not only the study, series, acquisition, content and birth dates, and removes curve attributes (groups 50xx) as the DICOM basic profile asks.

## [0.9.27] - 2026-12-15

### Added: smart albums (from Ruthos)
- **Smart albums**: in the library sidebar, the gear button beside MY ALBUMS makes an album filled by a rule instead of by hand: a modality, words in the patient's name or ID, the study description or accession, a study date (today, last 7, 30 or 365 days) and/or only studies with a comment. New studies that fit appear in it by themselves. Right-click it → **Edit rule…** to change it.
- **Horos import brings smart albums**: a Horos smart album whose rule SekhmetX can follow (modality, name, ID, description, accession, study date, comments) comes over as a SekhmetX smart album; the others are counted in the import message.

## [0.9.26] - 2026-12-15

### Added: more from Ruthos
- **Load Measurements from the Study's Reports** (Export menus): DICOM measurement reports in the study, SekhmetX's own or another program's, are read back and their measurements drawn again on the images they name, as lengths, paths, angles, ovals, rectangles or polygons. Measurements already there are not doubled.
- **Colour Doppler mark on thumbnails**: an ultrasound image with colour flow shows a small "CF" badge in the series list.
- **Dial shortcuts**: a Surface Dial, ASUS Dial or ProArt DialPad (or any keyboard) can step images with Ctrl+Shift+←/→, widen or narrow the window with Ctrl+Shift+↑/↓ and raise or lower the level with Ctrl+Shift+Page Up/Page Down, as in Ruthos.

### Fixed
- Measurement reports and key-image documents saved into a study were not sent with it to a PACS, nor put on a CD/USB export: the library lists only images, and sending used that list. Documents of the study lying beside its images now go too.

## [0.9.25] - 2026-12-15

### Added
- **Your own albums** in the library sidebar (MY ALBUMS): make one with **+**, or right-click a study → **Add to album** (or **New album with this study…**); click an album to see its studies, right-click to delete it, and right-click a study in it to take it out.
- **Study comments**: right-click a study → **Comment…**; the comment shows in the study details under the list.
- **Horos import brings comments and albums**: a Horos library's study comments (where SekhmetX has none) and its albums, with their studies, come over too. Its smart albums (rules rather than lists) are counted but not brought over.
- **Watch folders** (Settings): SekhmetX looks in the chosen folders every half minute while the library is shown and imports new DICOM files, for example from a scanner or a network share. Ported from Ruthos.

### Changed
- The study details pane is translated into every interface language.

## [0.9.24] - 2026-12-15

### Added: ultrasound tools from Ruthos
- **Anatomical M-mode.** Draw a length (straight) or an open polygon (curved) across a moving structure on an ultrasound loop, right-click, and choose **Anatomical M-mode along this line**: a time-and-depth strip is read from every frame of the loop (or its trimmed part) and saved into the study as a new ultrasound image, so the calipers measure depth in millimetres and time in seconds on it. The strip is labelled with the frame rate it was derived at, and warns under 30 frames a second, since a true M-mode samples far faster. The loop must say how long a frame lasts and the line must stay inside a calibrated 2D region.
- **Ultrasound timeline.** In an ultrasound series, each loop is now its own entry ("Loop #3 (45 fr)"), in the order it was recorded, instead of every loop run together as one long stack; the stills of the series stay together.
- **A loop per tile.** With several tiles each showing a different ultrasound loop, Cine plays them all at once, each round its own loop (and its own trim).

### Fixed
- **Opening one new file of a study made the library forget its other series.** Saving a scan replaced every series of the study with the ones just scanned, so adding a single file (a measurement report, an M-mode strip, photos added to a study, or a single file opened on its own) dropped the rest of the study from the list; the files stayed on disk. Now only the series in the scan are replaced.

## [0.9.23] - 2026-12-15

### Added
- **Import Photos as DICOM** (Open menu): JPEG or PNG pictures, such as clinical photos or scanned films, become a DICOM series for a patient, as Horos does. A short form asks for the patient (filled in from the open study, with the choice to add the pictures to it); colour pictures stay colour, grey ones become ordinary greyscale images that take window/level. Ported from Ruthos.
- **Export Study for CD / USB (DICOMDIR)** (Export menus): copies the study into a folder in the standard disc layout, with a DICOMDIR index, so it opens in other viewers and disc players. Ported from Ruthos.

### Changed
- **Anonymized DICOM export blanks burned-in ultrasound text.** When an ultrasound file describes its image areas, everything outside them, where scanners print the patient's name, ID and date, is blanked in the copy, which then says it has no burned-in text. Other images keep the warning to check them. Ported from Ruthos. The export's messages are now translated into every interface language.

## [0.9.22] - 2026-12-15

### Added
- **Horos's 29 volume-rendering presets** in the 3D preset menu, under Horos's own groups (Basic, Bone CT, Soft Tissue CT): Bone + Skin, Soft + Skin, Vascular, Airways, Glossy, Gold Bone and the rest, with their colours and opacity as Horos draws them. Choosing one loads it into the curve editor, so it can be adjusted and shifted like the others. Ported from Ruthos, with its tests.
- **3D surface export as 3MF, OBJ or PLY** as well as STL: pick the type in the save dialog. 3MF is what most current 3D-printing software prefers, OBJ suits 3D programs, and PLY and 3MF carry a bone colour. Ported from Ruthos.

## [0.9.21] - 2026-12-15

### Added
- **Save Measurements to Study (DICOM SR)** in the Export menus: the study's lengths, path lengths, angles, Cobb angles and areas are written as a DICOM measurement report (the standard TID 1500 template, with each outline and the image it was drawn on), and its key images as a DICOM key-image document, into the study's folder. They then go with the study when it is sent to a PACS or opened in another viewer. Values use the same pixel spacing as on screen, including a hand calibration. Ported from Ruthos (writing only; reading such reports back into measurements is not included).

## [0.9.20] - 2026-12-14

### Added
- **Loop trimming** for cine series (ultrasound clips, cardiac runs): under the Cine button, **Start** and **End** set where the loop begins and ends at the image shown, for example to keep one cardiac cycle. Cine playback goes round inside the trim, and GIF and video export use only the trimmed images; the toolbar shows "Loop 5–10" and ✕ plays the whole series again. The trim is remembered in the library and never changes the files. Ported from Ruthos (its "save a trimmed copy" is not included).

## [0.9.19] - 2026-12-10

### Added
- **Import a Horos or OsiriX library** (Open → Import Horos / OsiriX Library…). Choose the "Horos Data" folder (or the folder that holds it). SekhmetX reads a copy of Horos's database, so Horos's own files are never changed, opens the library's images where they are, and marks the images Horos had as key images. Horos's own measurement and report files are left out. Study comments and albums are counted in the summary but not brought over, because SekhmetX has no comments or user albums yet. Ported from Ruthos, with its tests.
- **Open polygon** in the measurement menu and the right-click palette: click points along a structure (a ureter, a curved vessel, a spine) and double-click or press Enter to finish; it shows the length along the whole path, with the same scale marks as other lengths.

### Changed
- The corner text ("Image size", "KEY IMAGE", "Filter", "Zoom", "Inverted") and "No CLUT" now follow the interface language.

## [0.9.18] - 2026-12-10

### Added: more from Ruthos
- **Damaged files can no longer crash the viewer.** Before any image is decoded, SekhmetX checks that its size, frame count and bit layout make sense, that uncompressed data is long enough, and that the compressed data (JPEG, JPEG 2000, JPEG-LS, RLE) describes the same image as the file. A file that fails is not shown and the message says why; the rest of the study opens normally. Some decoders are C libraries, and a mismatch inside one used to close the whole program. All 976 test images still open; three deliberately damaged files are refused. Ported from Ruthos with its tests.
- **Measurements say what their millimetres rest on.** On a radiograph whose only pixel size is the detector's, lengths read typically 5–15% larger than the structure; such values are now marked `†`, and the bottom-left corner says "Scale: at the detector (lengths read ~5–15% large)". A pixel spacing with no stated calibration is marked `?`; hand calibration, ultrasound regions and declared calibration are named too. CT, MR and PET show nothing new. The values themselves are unchanged (Horos's), unlike Ruthos, which also corrects for magnification.

## [0.9.17] - 2026-12-10

### Added: from Ruthos
- **12-bit JPEG images open.** Some X-ray machines and older CT and angiography systems store images as 12-bit JPEG ("JPEG Extended"), which SekhmetX could not read ("unsupported JPEG feature"). These now go through libjpeg-turbo, and JPEG files whose scan header a modality wrote wrongly are repaired on the fly. The usual decoder is still tried first, so images that already opened are unchanged. Ported from Ruthos, with its tests and a new 12-bit test image.
- **Measurement magnifier.** While placing a measurement or dragging one of its handles, a square beside the pointer shows the pixels underneath four times larger, with a pixel grid and a crosshair, so a point can be put exactly on an edge. Hold `Alt` with a measuring tool to see it without clicking. It can be turned off in Settings. Ported from Ruthos.

### Fixed
- The security check on GitHub failed because three newly published problems were found in `serde_json`, a library the app uses to read settings and server replies. It is updated (1.0.157), along with a few libraries their authors had withdrawn (`serde`, `pin-project-lite`, `async-executor`, `clipboard-win`).

## [0.9.16] - 2026-12-10

### Added: more languages
- The interface can now be shown in **Portuguese, French, German, Russian, Chinese, Japanese, Hindi, Bengali and Indonesian**, besides English and Spanish (Settings → Language, or the first-run window). These are machine translations, marked "beta" in the list; corrections from native speakers are welcome (`assets/i18n/<code>.tsv`, one line per text).
- Chinese, Japanese, Hindi and Bengali use the fonts already on the computer. Arabic and Urdu are not offered yet: the interface library cannot lay out right-to-left text.

### Changed
- Interface texts are looked up through one translation function instead of an English/Spanish choice at each place; `tools/i18n.py` reports which texts a language still lacks.

## [0.9.15] - 2026-12-10

### Added: HTJ2K
- **HTJ2K** (High-Throughput JPEG 2000, transfer syntaxes 1.2.840.10008.1.2.4.201, .202 and .203), the newer, faster JPEG 2000 that some PACS and cloud archives now send, opens like any other image. The OpenJPEG library the app already uses (2.5.3) decodes it; this version checks it: a lossless HTJ2K test image decodes pixel for pixel (new test), and lossless and lossy files made from the phantom open and render. Images received from a PACS in HTJ2K are accepted too.

## [0.9.14] - 2026-12-10

### Added: report editor
- **Write Report** (viewer right-click menu → Export, and the toolbar Export menu) opens a report window: pick a template on the left, edit the text, and **Export PDF** or **Copy text**. The patient, ID, birth date, study, date and accession are filled in from the study (editable; patient lines can be left out), and the study's key images are added at the end with their series and image number.
- 25 normal-study templates built in, in English and Spanish: CT (head, chest, abdomen and pelvis, lumbar spine, sinuses, pulmonary angiography), ultrasound (abdomen, kidneys and bladder, female pelvis, thyroid, breast, scrotum, soft tissue, lower-limb venous and carotid Doppler) and X-ray (chest, abdomen, cervical and lumbar spine, shoulder, hand, pelvis and hips, knee, foot, sinuses). The CT templates are adapted from ThalesMMS/Radiology-Templates (MIT); none names a person or institution.
- **Your own templates** are listed first: save the current text as a template, or **Import Word/RTF** (`.docx`, `.rtf`, `.txt`; text and bold only, following ThalesMMS/reports-to-llm). Right-click one of your templates to delete it or open its folder.
- The PDF is written by the app itself (A4, Arial where the system has it, accents and ñ included), with no extra program needed.

## [0.9.13] - 2026-12-10

### Changed: housekeeping
- Toolbar button groups take their fill from the theme (`theme::recessed_fill`) instead of fixed colours; the lumen-area curve in the curved MPR window uses the accent colour.
- The lesion-name hint in the TotalSegmentator window is translated to Spanish.
- **Library:** the study shown in the preview under the list is now highlighted in the list, also before you click one (it used to show the first study's series with no row marked).
- **Series list:** a small triangle before the MPR-A/C/S and AX/COR/SAG chips shows they can be clicked to show the reconstructions (▸ folded, ▾ open).
- **Toolbar:** captions under the buttons and groups are one size larger and brighter; the **Library** button in the viewer is a plain button (it looked pressed, like the Sidebar toggle beside it).
- **Selection** in lists (library rows, albums) is a little stronger, easier to see in a dark room.
- Removed `docs/ui-reference/`: OsiriX demo screenshots that showed real clinic names and demo patient details.

### Fixed: review of the 0.9.8–0.9.12 integrations
- **3D Slicer presets now use Slicer's real curves.** "CT Bone", "CT AAA", "CT Chest" and "MR Angio (Slicer)" were look-alike curves; they now carry the colour and opacity points of 3D Slicer's `presets.xml` (`CT-Bone`, `CT-AAA`, `CT-Chest-Contrast-Enhanced`, `MR-Angio`), mapped onto each preset's window. "CT Bone (Slicer HQ)" is renamed "CT Bone (Slicer)".
- **Vessel stenosis is labelled an estimate.** It was described as a port of IsiX, but IsiX's method (`StenosisMeasurement`: calcium exclusion, coronary reference, NASCET grades) was not ported; the tool takes everything above one HU threshold as lumen, so calcium counts as lumen. A note under the result says so, and `DEVIATIONS.md` records the port still to do.
- **Teaching slides warn about burned-in text** (ultrasound, screen captures), like the anonymized DICOM export: the slides carry no patient details from the header, but text drawn into the pixels stays.
- Checked after 0.9.8–0.9.12: clippy clean on Linux, tests and Windows; 179 tests pass; every IsiX file is in the porting map; the MCP server only talks over standard input/output (no network port); the C-STORE receiver opens a port only when started by hand.

## [0.9.12] - 2026-12-05

### Fixed & Improved
- **Large Multi-Study 3D Volume Assembly & Sagittal/Coronal Switching** (`src/app/mod.rs`, `src/app/mpr_sync.rs`, `src/ui/toolbar.rs`, `src/volume.rs`):
  - Fixed a slice-cache eviction deadlock where opening two large multi-GB studies side-by-side split `keep_radius` across both studies and all `mpr_group` siblings, shrinking the retained window to `256–384` slices and evicting slices of long stacks (e.g., 1,500–3,000+ slice leg CTs) before `Volume3D` could assemble.
  - `Volume3D` assembly now completes **one priority series at a time** without evicting its own slices mid-assembly, immediately frees non-visible `f32` frames from `self.cache` once `Volume3D` (`i16`) is built, and logs a clear `[WARN]` (`VolumeError::TooLargeForMemory`) if a single series exceeds the `6 GB` assembly frame ceiling.
  - `Ax` / `Cor` / `Sag` buttons are now shown whenever a series is MPR-capable or has multi-plane `mpr_group` siblings (even while loading), `A` / `C` / `S` switch immediately between native siblings at the nearest anatomical slice or queue `pending_plane_switch` cleanly until `Volume3D` finishes, and reslicing from a thick/incomplete sibling falls back to the group's primary full volume.

## [0.9.11] - 2026-12-05

### Fixed & Improved
- **Linked MPR Comparison Return-to-Axial & Scroll Sync Fix** (`src/app/mpr_sync.rs`):
  - Switching a linked viewport from Coronal or Sagittal back to Axial (or any target plane) now snaps to the linked peer's anatomical LPS coordinate (transformed via reliable registration when available) and skips cross-axis `delta_mm` propagation so followers stay pinned at the active comparison level.
  - `set_viewport_slice` now maps slices via `vol.voxel_to_lps` on native-aligned planes and accounts for reversed slice polarity (`1.0 - frac` when `dot3 < 0`) on oblique planes, making slice stepping an exact inverse of `sync_slice_index_from_mpr_plane` and eliminating slice jumps on subsequent scrolling.
- **CT Reconstruction Kernel Separation (`lung` vs `soft`)** (`src/dicom_index.rs`):
  - Blocked `"lung"` ↔ `"soft"` kernel pairings in `find_reconstructions` so soft-tissue mediastinal reconstructions (`Mediastino`) never group under a lung volume (`Pulmón`), while keeping bone/soft spine pairing intact when only one full volume exists.
- **Clearer Single-Image & Document Series Badges (`RX` / `DOC`)** (`src/dicom_index.rs`):
  - Non-stack 2D images, radiographs, and scouts now show an **`RX`** badge (replacing `2D`), while dose reports, protocol sheets, and structured documents (`SR`, `OT`, `PR`, `KO`, `DOC`, or dose/protocol/report descriptions) show **`DOC`**.

## [0.9.10] - 2026-12-05

### Added (3D Slicer Clinical Pack — 100% Cross-Platform Rust + WGSL for Windows, macOS & Linux)
- **Transfer Function Shift Slider, Curated 3D Slicer VR Presets & Directional Crevice Shading** (`src/imaging/vr_presets.rs`, `src/gpu_view.rs`, `src/ui/toolbar.rs`, `src/app/viewport.rs`):
  - Added a 3D Slicer-style **Shift** (`Despl.`) HU slider right in the 3D VR strip to smoothly shift any preset's transfer function curve up/down in HU without altering colors (plus 1-click reset `0`).
  - Added curated Slicer-inspired clinical presets: **CT Bone (Slicer HQ)**, **CT AAA (Slicer)**, **CT Chest (Slicer)**, and **MR Angio (Slicer)**.
  - Added 1-tap directional crevice occlusion in the VR shader so cranial sutures, rib interspaces, and subtle fractures gain crisp depth while keeping ~0% idle GPU usage.
- **One-Click "Remove Table (Keep Largest Island)" in 3D VR Scissors** (`src/sculpt.rs`, `src/app/cpr_view.rs`, `src/ui/toolbar.rs`):
  - 3D 6-connected component analysis over the sculpt grid keeps the largest connected body/skull component (dilated by 2 cells to protect bone edges) and automatically cuts away floating CT tables, headrests, and cables, with full Undo support.
- **Interactive 3D Lesion Volumetry ("Grow from Point ROI")** (`src/imaging/grow_seeds.rs`, `src/app/mod.rs`, `src/app/modals.rs`, `src/ui/toolbar.rs`):
  - Place a Point (`T`) or Arrow (`Y`) ROI inside a tumor, hematoma, cyst, or aneurysm and click **Grow 3D Volume** in the Study Mode panel (or ROI menu) with adjustable `± HU` tolerance and max radius to compute exact 3D volume (`cm³`), Mean/Min/Max HU, 3D bounding dimensions (`mm`), and live 2D colored overlay.
- **3D-Linked Clinical Landmarks / Markups across 2D, MPR & 3D VR** (`src/app/mod.rs`, `src/app/modals.rs`, `src/app/viewport.rs`, `src/ui/toolbar.rs`):
  - Right-click any 2D/MPR slice → **Add 3D Landmark here** (persisted in SQLite). Landmarks project live onto 2D slices, Orthogonal/Oblique MPR, and orbiting 3D Volume Rendering, with a **3D Landmarks** manager offering one-click **Jump** across all open viewports.
- **3D Slicer NRRD (`.nrrd`) & NIfTI (`.nii.gz`) Segmentation Interoperability** (`src/imaging/totalseg.rs`, `src/app/modals.rs`):
  - Pure-Rust `.nrrd` (`NRRD0004`/`NRRD0005`, raw & gzip) importer alongside `.nii`/`.nii.gz`, plus **Export .nii.gz** and **Export .nrrd** buttons for exchanging segmentations with 3D Slicer, TotalSegmentator, ITK-SNAP, and MONAI.
- **TotalSegmentator Live Progress & Universal GPU Setup (NVIDIA CUDA · AMD ROCm · Intel Arc XPU · Apple Metal)** (`src/imaging/totalseg.rs`, `src/app/modals.rs`, `src/app/mod.rs`):
  - Automatically selects a PyTorch-compatible Python (3.10–3.13), rebuilds incompatible venvs seamlessly, and streams live `pip` / model download / prediction progress inside the Study Mode window.
  - Auto-detects **NVIDIA CUDA 12.8** (RTX 30/40/50-series), **AMD ROCm** (Linux ROCm 6.2/6.3 & Windows RX 7000/9000 preview), **Intel Arc XPU** (Alchemist & Battlemage on Windows/Linux), and **Apple Silicon Metal (MPS)** with safe automatic CPU fallback.
- Credited **3D Slicer** (`https://www.slicer.org`) in `README.md` and `NOTICE`.

### Changed (Sleek Modern Pro UI Refresh)
- **Clean, flat, Antigravity-inspired chrome** (`src/ui/theme.rs`, `src/ui/icons.rs`, `src/ui/toolbar.rs`, `src/app/browser.rs`, `src/app/mod.rs`):
  - Replaced chunky raised gray pill buttons and solid bright-blue active blocks with a sleek deep carbon-slate palette (`#0b0d11` / `#111318` / `#15181f`), crisp `1 px` hairline dividers, slimmer toolbar height, ghost buttons at rest, and restrained translucent accent selection washes with a thin accent indicator bar on selected Library albums and study rows (across Dark, OLED, and Light themes).

## [0.9.9] - 2026-12-05

### Added
- **Interactive Teaching Slides Exporter (`View → Export → Export Interactive Slides (.html)…`)** (`src/export_slides.rs`, `src/app/modals.rs`, `src/ui/toolbar.rs`, inspired by `dicom-slides`):
  - Choose whether to export the **Current Image Only**, a custom **Slice Range** (e.g. just the liver — with *"Set = Current"* buttons to bracket the start and end slice), or the **Full Series**.
  - Optionally include **Coronal MPR** and **Sagittal MPR** planes resliced for the selected region alongside the native plane.
  - Produces a single self-contained, offline, anonymized `.html` slide viewer with live 16-bit Window/Level dragging, clinical presets, scroll/slider, cine play, zoom, invert, and plane switcher tabs.
- **TotalSegmentator AI Anatomy / Study Mode (`Study Mode` toolbar button next to `3D MPR` & `3D VR`)** (`src/imaging/totalseg.rs`, `src/app/modals.rs`, `src/app/viewport.rs`, `src/ui/toolbar.rs`, inspired by `TotalSegmentator-OsiriX-Horos-Plugin`):
  - One-click isolated Python venv setup + background `TotalSegmentator` runner (CT/MR whole body, vessels, coronary arteries, vertebrae; optional fast 3 mm mode & GPU CUDA support).
  - Pure-Rust NIfTI (`.nii` / `.nii.gz`) importer supporting both single multilabel files and multi-file organ mask folders.
  - Semi-transparent colored 2D anatomical overlay with per-organ visibility toggles, opacity slider, calculated organ volumes (`cm³`), and live cursor hover identification pill (**Study Mode**).
- **AI Agent DICOM Toolkit / MCP Server (`sekhmetx --mcp`)** (`src/cli_mcp.rs`, `src/main.rs`, inspired by `dicom-skill` & `dicom-viewer-mcp-app`):
  - Standard stdio JSON-RPC 2.0 Model Context Protocol (MCP) server exposing `list_studies`, `render_slice`, `dicom_metadata`, `pacs_echo`, and `anonymize_study` for AI coding/clinical agents.
- **Vessel Stenosis Analysis & Interactive Chart in Curved MPR** (`src/imaging/stenosis.rs`, `src/app/cpr_view.rs`, ported from IsiX `StenosisChart.swift`, reviewed up to commit `80e66801`):
  - Toggle **Stenosis** (`Estenosis`) inside the Curved MPR window with an adjustable contrast HU threshold to compute lumen cross-sectional area along the vessel centerline, Minimum Lumen Area (MLA), proximal/distal reference area, `% Area Stenosis`, and `% Diameter Stenosis`.
  - Click or drag anywhere on the interactive area curve (or click **Jump to MLA**) to jump the perpendicular cross-section view directly to that vessel segment.
- **Multi-Study Batch Delete in Library & Quick Delete Study Button in Sidebar** (`src/app/browser.rs`, `src/app/modals.rs`, `src/app/mod.rs`):
  - Added checkboxes (plus `Ctrl+Click` / `Shift+Click` and a header Select All toggle) to the Library study table and a **Delete Selected (N)** button to remove or trash multiple studies in one confirmation.
  - Added a quick **Delete current study** trash icon button right next to the collapse/expand sidebar button at the top-left of the study sidebar (both expanded and compact views) so you can delete a finished study immediately before closing it.

### Fixed & Improved
- **Smooth, Fracture-Ready 3D Volume Rendering (eliminates concentric rings & surface speckling)** (`src/gpu_view.rs`):
  - Replaced the fixed 144-step lockstep ray march with adaptive sub-voxel stepping (`~0.55` voxel/step) plus Interleaved Gradient Noise ray jittering, removing the concentric "wood-grain" contour rings on curved bone surfaces.
  - Restored continuous trilinear central-difference surface normals scaled by true physical voxel spacing (fixing Z-axis normal distortion on non-isotropic CT scans and eliminating speckled voxel dots) with studio key + headlight Phong shading and a 1440 px offscreen VR cache (idle GPU usage remains ~0%).

## [0.9.8] - 2026-12-05

### Fixed & Improved
- **Dramatically lower 3D Volume Rendering GPU usage** (`src/gpu_view.rs`):
  - Cached the 3D VR ray-cast into an offscreen 2D render target (capped at 1024 px max side) that only re-renders when the 3D camera, window/level, transfer function, clip box, scissors mask, or viewport size actually changes — idle/hover/UI repaints now blit the cached frame in 1 quad draw (**~0% GPU usage**, keeping GPU fans quiet).
  - Optimized Phong shading gradients from 48 trilinear fetches down to 6 direct voxel lookups (**8× less GPU memory bandwidth** during 3D rotation) and tuned ray steps from 192 → 144.
- **Clean study & viewport unloading (no patient bleed-over)** (`src/app/mod.rs`, `src/app/mpr_sync.rs`, `src/app/browser.rs`):
  - Returning to the Library (`return_to_library`), opening a new study from the Library, or deleting/trashing a study now completely closes all viewports and unloads frames, volumes, GPU textures, links, and background decode jobs (deleting a study returns cleanly to the Library instead of loading another patient).
  - Shrinking the viewport layout (e.g. `2×2 → 1×2` or `1×2 → 1×1`) completely unloads the closed viewports and prunes unreferenced frames/volumes from memory, while double-clicking to maximize/restore a viewport keeps the other viewports loaded as expected.
- **Stable Reference / Comparison Lines on Axial + Sagittal + Coronal MPR** (`src/app/overlays.rs`): reference lines now read each MPR viewport's live `MprPlane3D` geometry directly from `Volume3D::mpr_plane_geometry` instead of falling back to stale CPU caches or native axial slices, eliminating jumping reference lines.

## [0.9.7] - 2026-12-05

### Fixed
- **Windows: still no start on Intel graphics in 0.9.6** (GitHub issue #1). 0.9.6 chose Direct3D 12 on Intel, but Intel's Vulkan driver (`igvk64.dll`) was still loaded, and crashed, because the graphics card was identified through Vulkan and wgpu's default also starts Vulkan next to Direct3D 12. The card is now identified through Direct3D 12, and only the chosen graphics system is started, so Intel's Vulkan driver is never loaded.
- **Graphics fallback goes one step further.** A start that never draws its first frame now steps down Vulkan → Direct3D 12 → OpenGL, remembered in `graphics.txt` in the data folder (delete it to let SekhmetX choose again). The `use-direct3d12.txt` file from 0.9.6 is read and replaced. The log names the graphics cards found and the system used.

### Docs
- README: installing on Arch Linux from the community AUR package `sekhmetx-bin` (contributed by lcd1232), with a note to add `vulkan-icd-loader` for the fastest 3D.

## [0.9.6] - 2026-12-05

### Fixed
- **Windows: no start on some Intel graphics** (GitHub issue #1). Since 0.5.13 SekhmetX used Vulkan whenever a Vulkan driver existed; older Intel drivers advertise Vulkan and then crash inside the driver (`igvk64.dll`) before the window opens, so the app closed silently. Vulkan is now used only on NVIDIA and AMD graphics; Intel and everything else get Direct3D 12, the Windows default.
- **Self-healing graphics start.** A start with Vulkan is remembered until the first frame is on screen. If the app crashed before that, the next start turns Vulkan off for good on that PC (file `use-direct3d12.txt` in the data folder; delete it to try Vulkan again), so a driver crash cannot repeat on every start.
- **A message instead of a silent exit** when the graphics cannot start at all, in English and Spanish, with advice to update the graphics driver. The cause is written to the log.
- Setting `WGPU_BACKEND` (`dx12`, `vulkan`, `gl`) still overrides the choice.

## [0.9.5] - 2026-11-26

### Changed: code clean-up and speed
- **Faster series list on big studies.** Each series' badge (MPR, MPR-A, AX…) and whether it is a complete volume are now worked out once when the library loads (`Study::refresh_derived`), not on every screen frame; before, every frame sorted every series' slice positions and compared every series with every other, also while typing a search. Studies that gain series while open (DWI split, maps, subtraction) refresh them at once.
- **Faster scrolling on turned planes.** The map of where the body is now keeps only the two ends of each row (the only points a scroll range can depend on), about 30× fewer points for the same result.
- **One 3D camera.** The orientation cube in the 3D view uses the same camera calculation as the renderer and the scissors (`sculpt::vr_camera`), instead of its own copy that could drift.
- **Removed unused code:** an unused plane-mapping function, an unused library query, an unused volume field, an unused layout table and a duplicate badge helper; helpers only the tests use are now marked as test code. The ported IsiX libraries are kept whole, with their tests, as the porting rules ask. Two needless image copies per frame removed. The unused `bytemuck` dependency removed.
- No change in behaviour: clippy clean, the same 169 tests pass, and the series list and 3D view were checked on the synthetic study.

## [0.9.4] - 2026-11-22

### Added
- **Automatic & Manual `.zip` Renaming** (`src/dicom_index.rs`, `src/settings.rs`, `src/app/mod.rs`, `src/app/modals.rs`, `src/ui/toolbar.rs`):
  - New Settings toggle (disabled by default): **Auto-rename opened `.zip` files (`Patient - ID - Study - Date.zip`)**. When enabled, opening a `.zip` archive automatically renames it in-place using sanitized Patient Name, Patient ID, Modality/Study Description, and Study Date (avoiding collisions with `(2)`, `(3)`, …).
  - Manual **Rename Study `.zip` File…** (`Renombrar archivo .zip del estudio…`) in the View menu (pre-filled with the suggested name, editable); manually renamed studies are remembered in SQLite so auto-rename will never overwrite your custom name.

### Security
- Updated transitive dependencies `url` (`2.5.8` → `2.5.9`, fixing `RUSTSEC-2026-0592`) and `rustix` (`1.1.5` → `1.1.6`, fixing `RUSTSEC-2026-0486`) so `cargo audit` passes in CI.

## [0.9.3] - 2026-11-22

### Fixed & Improved
- **Measurements on non-native / reconstructed MPR planes** (`src/app/mod.rs`): fixed `viewport_measure_key()` returning `None` when a reconstructed Coronal/Sagittal/Oblique MPR plane had more slices than the source acquisition, and gave non-native MPR planes their own slice measurement keys so ROIs work on every slice without colliding with native slices.
- **Approximate measurements on irregular 3D geometry** (`src/app/overlays.rs`, `src/app/viewport.rs`): instead of blocking measurements when 3D MPR is forced on an acquisition with irregular slice spacing or missing geometry, SekhmetX now computes the best available measurement, tags callouts with `(~approx.)` / `(~aprox.)`, and shows a bilingual warning banner (`⚠ Irregular 3D geometry — measurements are approximate`).

## [0.9.2] - 2026-11-21

### Fixed & Improved (Housekeeping & UI Alignment)
- **Light / Dark / OLED theme contrast & accent consistency** (`src/ui/theme.rs`, `src/app/browser.rs`, `src/app/metadata.rs`, `src/app/mod.rs`, `src/app/modals.rs`, `src/app/cpr_view.rs`, `src/ui/toolbar.rs`): added theme-aware `warn_color`, `ok_color`, and `error_color` helpers and replaced hard-coded light-on-white panel colours across the Library, Metadata Inspector, Status Bar, Update/Settings dialogs, CPR window, and Tiling Picker.
- **Complete Spanish translations in the Update dialog** (`src/app/modals.rs`): translated previously English-only update status messages, unsigned-binary note, and *"Check for updates on startup"* checkbox.
- **Anonymized DICOM export status & burned-in text warning** (`src/app/mod.rs`, `src/export.rs`): anonymized DICOM export now reports success/error in the status bar and warns (EN/ES) when pixel data may contain burned-in patient text (e.g. ultrasound, secondary capture, or `BurnedInAnnotation = YES`).
- **Settings persistence & dead-code cleanup** (`src/app/modals.rs`, `src/settings.rs`, `src/db.rs`, `src/imaging/us_region.rs`): routed all Settings writes through typed `AppSettings` setters, removed unused `#[allow(dead_code)]` wrappers, and fixed a Rust 1.100 `--all-targets` clippy lint in `us_region.rs`.
- **Docs refreshed** (`HANDOFF.md`, `README.md`): updated project handoff and feature list to reflect `v0.7.6`–`v0.9.2`.

## [0.9.1] - 2026-11-21

### Fixed
- **Large (>4 GB) ZIP archive support** (`src/dicom_index.rs`, `src/app/mod.rs`): raised ZIP extraction caps to **32 GB total**, **4 GB per file**, and **200,000 entries** (previously capped at 4 GB total / 20,000 entries, which rejected 5 GB+ study archives), added 256 KB buffered writes for faster extraction, and surfaced any ZIP extraction error directly in the status bar.

## [0.9.0] - 2026-11-21

### Added
- **Classic PACS Receive (`C-MOVE` SCU + local `C-STORE` SCP listener) & TLS config** (`src/net/dimse.rs`, `src/app/modals.rs`, `src/app/mod.rs`):
  - Start/stop a built-in pure-Rust DICOM `C-STORE` SCP listener on any local port (default `11112`) that accepts incoming studies, writes Part-10 `.dcm` files, and opens them automatically.
  - Added Study-Root `C-MOVE` retrieve button on `C-FIND` results, plus a `TLS` flag in the DIMSE PACS node editor.
- **2D Region Growing, ROI Interpolation & CSV Export** (`src/roi/mod.rs`, `src/app/mod.rs`, `src/ui/toolbar.rs`):
  - **ROI → Grow Region (from Point ROI)** (`Crecer Región`): 4-connected flood-fill segmentation around a placed Point/Probe ROI producing a closed polygon contour.
  - **ROI → Interpolate ROIs Between Slices** (`Interpolar ROIs entre Cortes`): linearly interpolates closed ROIs across intermediate empty slices for fast 3D volumetry.
  - **ROI → Export ROIs (.csv)…**: exports all study ROIs and statistics to a CSV spreadsheet.
- **4D Dynamic / Cardiac Phase Controls** (`src/app/mod.rs`, `src/ui/toolbar.rs`): automatic detection of multi-phase 4D stacks sharing Z positions, with **4D Phase ◀ / ▶** stepping in the View menu preserving anatomical slice position.
- **Library Smart Albums** (`src/app/browser.rs`): added **Today**, **Last 7 Days**, **Last 30 Days**, and **Key Images** smart albums in the Database Library sidebar.
- **MP4 / AVI Video Export** (`src/export.rs`, `src/app/mod.rs`, `src/ui/toolbar.rs`): added **Export Series (MP4 / AVI Video)…** using `ffmpeg` (H.264 `.mp4`) when available, with a zero-dependency pure-Rust 24-bit RGB `.avi` fallback.
- **Editable DICOM Metadata** (`src/app/metadata.rs`): inline **Edit DICOM Tag** panel inside the Metadata Inspector to update and save `StudyDescription`, `SeriesDescription`, `PatientName`, `AccessionNumber`, and `InstitutionName` directly to the `.dcm` file.
- **Multi-Monitor Detached Library Window** (`src/app/mod.rs`, `src/ui/toolbar.rs`): **View → Detach Library Window (Multi-Monitor)** opens the Study Library in an independent OS window for dual-monitor setups.
- **3-Plane Orthogonal MPR PET-CT Fusion** (`src/ui/toolbar.rs`, `src/app/viewport.rs`): toggling PET-CT Fusion while Orthogonal MPR is active now syncs the LPS-resliced PET overlay across all 3 orthogonal planes (Axial, Coronal, Sagittal) simultaneously.

## [0.8.0] - 2026-11-21

### Added
- **Classic PACS (DIMSE C-FIND & C-STORE) + DICOMweb STOW-RS** (`src/net/dimse.rs`, `src/net/dicomweb.rs`, `src/app/modals.rs`):
  - Pure-Rust Study-Root **C-FIND SCU** for searching studies on classic DICOM PACS peers.
  - Pure-Rust **C-STORE SCU** and **DICOMweb STOW-RS** for sending the active study directly to a PACS peer or DICOMweb server.
- **Digital Image Subtraction & Agatston Calcium Scoring UI** (`src/imaging/subtraction.rs`, `src/roi/statistics.rs`, `src/app/mod.rs`, `src/ui/toolbar.rs`):
  - **Subtract Series (Mask)** (`Sustraer Serie (Máscara)`) in the View menu computes a live `[SUB]` (`post - mask`) series for DSA and contrast-enhanced CT/MR.
  - **Agatston Calcium Score (≥ 130 HU)** (`Puntaje de Calcio Agatston`) in the ROI menu computes total Agatston score, calcified volume (`mm³`), and approximate mass (`mg`) across closed ROIs on the active CT series.
- **Expanded 3D Volume Rendering Presets & 3D Surface STL Export** (`src/imaging/vr_presets.rs`, `src/imaging/stl.rs`, `src/app/mod.rs`, `src/ui/toolbar.rs`):
  - Added 4 clinical 3D VR presets (**Coronary CTA**, **Muscle / Skin**, **Colon**, **Endoscopy** — 9 total).
  - Added **Export 3D Surface (.stl)…** (`Exportar Superficie 3D (.stl)…`) using Surface Nets iso-surface extraction in patient millimeter (LPS) space to write binary `.stl` meshes.
- **Customizable Report Templates & Keyboard Shortcuts** (`src/settings.rs`, `src/app/modals.rs`, `src/app/mod.rs`):
  - Configure a custom structured radiology report template in Settings (pre-filled automatically in exported `report.html` Key Images reports).
  - Customize single-key tool & action shortcuts (`wl`, `scroll`, `pan`, `zoom`, `length`, `oval`, `reset`, `key_image`, `pacs`) in Settings with one-click reset to defaults.

## [0.7.6] - 2026-11-21

### Added
- **Auto-apply Hanging Protocols on study open** (`src/app/mod.rs`, `src/app/browser.rs`): opening a study from the Library now automatically checks saved per-modality hanging protocols, sets the configured grid layout (`1×1`–`4×4`), assigns series across viewports, and applies Auto-MPR if enabled.
- **Native DICOMweb & PACS Query/Retrieve client** (`src/net/dicomweb.rs`, `src/net/dimse.rs`, `src/settings.rs`, `src/app/modals.rs`, `src/app/browser.rs`, `src/ui/toolbar.rs`):
  - **DICOMweb (QIDO-RS / WADO-RS)**: add and persist DICOMweb servers (with optional session-only Bearer/Basic token), search studies by patient/ID/modality/date via QIDO-RS, and download & open studies directly via WADO-RS `multipart/related`.
  - **DICOM PACS (DIMSE C-ECHO)**: pure-Rust PS 3.8 DICOM Upper Layer `A-ASSOCIATE-RQ` / `C-ECHO-RQ` SCU connectivity test with round-trip latency measurement, plus persistent PACS node configuration in SQLite (no hardcoded servers or credentials).
  - Accessible from the Database Library bar (**PACS / DICOMweb…**) and the View menu (**PACS / DICOMweb Query & Retrieve…** / **Consultar y Descargar PACS / DICOMweb…**).

## [0.7.5] - 2026-11-21

### Added
- **ADC & T2 Parametric Map generator** (`src/app/mod.rs`, `src/imaging/mr_maps.rs`, `src/ui/toolbar.rs`): added **Generate ADC Map** (`Generar Mapa ADC`, in $10^{-6}\text{ mm}^2/\text{s}$) and **Generate T2 Map** (`Generar Mapa T2`, in `ms`) in the View menu for MR series, building live in-memory map series from multi-b DWI or multi-echo stacks.
- **Hanging Protocols Settings UI** (`src/app/modals.rs`, `src/app/mod.rs`): configure per-modality grid layouts (`1×1`–`4×4`) and auto-MPR preferences in Settings (persisted in SQLite).
- **ROI Undo (`Ctrl+Z` / `Cmd+Z`)** (`src/app/mod.rs`, `src/ui/toolbar.rs`): undo deleting or clearing ROIs via keyboard shortcut or **Undo ROI (Ctrl+Z)** (`Deshacer ROI (Ctrl+Z)`) in the ROI menu.
- **Direct `DICOMDIR` file opening** (`src/dicom_index.rs`): opening or dropping a hospital CD/DVD `DICOMDIR` file now automatically indexes its parent folder while skipping the `DICOMDIR` record file itself.

## [0.7.4] - 2026-11-21

### Added
- **DWI b-value splitting in the viewer** (`src/imaging/mr_maps.rs`, `src/app/mod.rs`, `src/ui/toolbar.rs`): added **Split DWI by b-value** (`Separar DWI por valor b`) in the View menu for MR series, reading standard/Siemens/GE/Philips b-value tags and creating one sub-series per b-value (`b=0`, `b=500`, `b=1000`, …).
- **3D ROI Volume (`cm³`)** (`src/roi/mod.rs`, `src/app/mod.rs`, `src/ui/toolbar.rs`): added **Compute ROI Volume (cm³)** (`Calcular Volumen ROI (cm³)`) in the ROI menu, integrating closed ROI areas (Oval, Rect, Polygon, Pencil) across slices with trapezoidal integration and half-slice end caps.
- **Custom Window / Level presets & Hanging Protocol storage** (`src/settings.rs`, `src/app/modals.rs`, `src/ui/toolbar.rs`): users can now add and delete custom `(Name, WL, WW)` presets in Settings; they persist in SQLite and appear directly in the toolbar W/L preset menu.
- **Virtual Endoscopy / Fly-Through** (`src/imaging/endoscopy.rs`, `src/app/cpr_view.rs`): perspective surface ray-casting camera flying along any Curved MPR centerline with Phong headlight shading and an adjustable HU iso-surface threshold (`-900..400 HU`), toggled via **Fly-through** (`Endoscopia`) inside the Curved MPR window.

## [0.7.3] - 2026-11-21

### Added
- **Structured Report (SR) & GSPS (`PR`) viewer** (`src/app/viewport.rs`, `src/imaging/sr.rs`): selecting a DICOM SR (e.g. CT dose report) or GSPS (`PR`) series now renders a readable, scrollable report/summary inside the viewport with a **Copy text** button, and GSPS adds **Apply to other viewports** (window, rotation, horizontal flip, invert) in English and Spanish.
- **Animated GIF stack / cine export** (`src/export.rs`, `src/app/mod.rs`, `src/ui/toolbar.rs`, `src/i18n.rs`): export any series or cine loop as a looping animated GIF (`Export Series (Animated GIF)…` / `Exportar Serie (GIF Animado)…`) at the active cine FPS with current W/L, CLUT, invert, and convolution (downscaled to at most 512 px per side).
- **Compressed `.zip` library storage** (`src/db.rs`, `src/frame.rs`, `src/app/mod.rs`): wired up the *"Compressed (.zip)"* setting in Settings so studies copied into the library save into `Studies/<uid>/study.zip` and stream directly from the archive without re-extracting.
- **Curved MPR transverse cross-section view** (`src/imaging/cpr.rs`, `src/app/cpr_view.rs`): added a **Cross-section** (`Transversal`) toggle and slider in the Curved MPR window showing the live perpendicular slice along the path with a crosshair and vertical position line.
- **Advanced MR mapping** (`src/imaging/mr_maps.rs`): ported IsiX's `BValueSplit` (Siemens/GE/Philips tags + grouping) and `T2FitMapping` echo grouping, plus log-linear **T2** (ms) and **ADC** ($10^{-6}\text{ mm}^2/\text{s}$) map fitting with unit tests.

## [0.7.2] - 2026-11-21

### Improved
- **Curved MPR thick-slab and saved paths** (`src/imaging/cpr.rs`, `src/app/cpr_view.rs`, `src/db.rs`): added **Thin / MIP / MinIP / Mean** thick-slab projection (2–50 mm, parallelized with `rayon`) along the curve binormal, plus **Save / Load / Delete** named CPR paths per series in the SQLite library (`cpr_paths` table), with English and Spanish labels.
- **Sharper 3D scissors** (`src/sculpt.rs`): raised the sculpting mask resolution from 128³ to **256³** (8× more cells / 2× sharper edges on every axis) and parallelized `SculptMask::cut` across slices with `rayon`.

### Added (P2 / P3 groundwork)
- **Ultrasound region calibration (`USRegion`)** (`src/imaging/us_region.rs`, `src/frame.rs`): ported IsiX's `USRegion.swift` and its 4 unit tests, and wired `SequenceOfUltrasoundRegions` `(0018,6011)` as a spacing fallback when `PixelSpacing` is absent so ultrasound measurements calibrate in millimetres automatically.
- **Structured Report & GSPS groundwork** (`src/imaging/sr.rs`): recursive DICOM `ContentSequence` `(0040,A730)` text tree extraction (`SrNode`) and basic GSPS (`PR`) window/rotation/flip/text-annotation reader (`GspsState`) with unit tests.
- **PACS & DICOMweb groundwork** (`src/net/mod.rs`): typed, serializable `PacsNode`, `DicomWebServer` (with QIDO-RS query URL encoding), `QueryFilter`, and `StudyQueryResult` models with unit tests, ready for `dicom-ul` / `ureq` transport integration.

## [0.7.1] - 2026-11-20

### Removed
- **Code-signing steps.** The owner will not buy signing certificates, so the signing steps in the release workflow (Windows executable and installer, macOS app) and `docs/SIGNING.md` are gone. The **Windows installer stays**, unsigned like the `.zip`; the README explains how to open an unsigned build the first time.

## [0.7.0] - 2026-11-20

Milestone: PET-CT fusion (0.6.0, Antigravity) reviewed and completed, curved MPR, 3D scissors, key-images case report, and an installable, signing-ready app. Built in steps 0.6.2–0.6.6, described below.

### Added: app icon and Windows installer
- **App icon** (`assets/icon/sekhmetx.svg`, an original drawing: an axial chest CT slice inside a golden ring, the scanner's gantry and Sekhmet's sun disc). Shown on the window and taskbar, embedded in `sekhmetx.exe`, as the macOS app icon (`AppIcon.icns`, built in the release workflow) and in the Linux archive with a `sekhmetx.desktop` menu entry.
- **Windows installer** (`packaging/windows/sekhmetx.iss`, Inno Setup): `sekhmetx-vX.Y.Z-windows-x86_64-setup.exe` (and ARM64) beside the `.zip` downloads. Installs for the current user without administrator rights into `%LOCALAPPDATA%\Programs\SekhmetX`, with a Start-menu entry, an optional desktop icon, the licence page and an uninstaller, in English or Spanish; the library and settings are kept on uninstall and the in-app updater keeps working. CI builds the installer on every push to catch problems before a release.
- **Signing-ready releases:** the release workflow signs the Windows executable and installer, and signs and notarizes the macOS app, as soon as certificates are stored as repository secrets; until then builds are published unsigned, as before. `docs/SIGNING.md` explains the options and costs and how to add them.

## [0.6.6] - 2026-11-20

### Added: 3D sculpting (scissors) in volume rendering
- **Scissors** menu in the 3D view's toolbar (Spanish "Tijeras"), or `X` in a 3D view: draw a loop on the 3D image and everything inside it is cut away through the whole depth (**Cut inside the loop**), or everything outside it (**Keep only inside the loop**), to clear the table, ribs or other structures off what you want to see. **Undo last cut** (up to ten steps) and **Restore everything**; the menu shows how much is cut away, and each cut reports it in the status bar. `Esc` leaves scissors mode. Rotating, zooming, window and colour all keep working on the sculpted volume.
- How it works (`src/sculpt.rs`): a keep/cut map over the volume (up to 128 cells per side) is edited on the CPU by projecting each cell through the same camera the renderer uses (now one shared function, `sculpt::vr_camera`) and checking it against the drawn loop; the ray-caster in `src/gpu_view.rs` skips cut cells, in VR and MIP. IsiX does this in its VTK 3D window, which cannot be translated; this is a rebuild for the wgpu renderer.
- Test: a square drawn in the middle of the front view cuts the middle of the volume through its whole depth and leaves the edges; cutting outside the same square removes exactly the rest. Checked in the app on the phantom.

## [0.6.5] - 2026-11-20

### Added: curved MPR (straightened view along a path)
- **Curved MPR path tool** (`U`, ROI menu and right-click palette, own icon): click points along a structure (spine, vessel, ureter) on any 3D MPR view, then `Enter` or double-click. A **Curved MPR** window opens with the structure straightened: columns follow the path, rows step across it, the path runs along the middle row. **Turn** (−90°…90°, with 0° and 90° buttons) turns the cut about the path, 0° across the plane drawn on and 90° within it; **Width** sets how far it reaches to each side (10–120 mm). Drag on the image to measure a length in mm; hovering shows the value and the position along and across the path. The path stays drawn on the view it was made on until the window is closed.
- Ported from IsiX (`src/imaging/cpr.rs`): the path checks of `CPRStraightenedGeneration.swift` (at least three points, no degenerate segment, at least 1 mm; a path that crosses itself is reported, not refused) and the sampling of `CPRStraightenedOperation.swift` (one column per step along the curve, rows along a normal kept at right angles to it). The path is a centripetal Catmull-Rom spline through every clicked point (IsiX smooths a Bézier path), sampled at the volume's finest spacing.
- Tests: IsiX's path decisions, the smooth path passing through the points at even steps, and a path down the phantom's spine straightening into a band that is spine along the middle row and soft tissue 30 mm to the side. Checked in the app: the 30 mm spine measures 29.3 mm across the straightened band.
- Lengths and ROIs already worked on 3D MPR planes (oblique included); the straightened image adds its own length measurement.

## [0.6.4] - 2026-11-20

### Added: key-images case report
- **Snapshot when marking a key image:** pressing `K` (or ★) now also keeps an anonymized snapshot of the image exactly as shown, with measurements, colour table, fusion and zoom, and records its series, image number and the measurement texts on screen (in the app's data folder, `key_images`). Unmarking removes it.
- **"Export key images report…"** (right-click menu, Spanish "Exportar informe de imágenes clave…") writes, into a folder you choose: the key images (`key_01.png`…; rendered from the file when an image was marked before this version), **`report.html`** (opens in any browser: each image with its series, image number and measurement values, a findings box to type into, and a Print / save as PDF button, in English or Spanish), and `case_summary.txt`, now with the measurement values. No patient name, ID or dates.
- The image's slice slider is left out of anonymized captures (copied images and key-image snapshots).

## [0.6.3] - 2026-11-20

### Fixed: empty images at the ends of a turned plane
- A turned (oblique) plane scrolled over the volume's whole projected extent, which for a tilted plane includes the volume's empty corners, so the first and last images showed nothing (seen at the top of a turned chest-abdomen-pelvis study). Each volume now keeps a coarse map of where anatomy is (`foreground_points`), and a turned plane scrolls over the range in which it cuts anatomy (`Volume3D::content_span_mm`), padded by one grid cell and never wider than before, so no anatomy is cut off. On a phantom tilted 20° the range shrank from 298 to 268 mm, and the body edge appears within the first images.
- Test: every voxel holding anatomy lies within the new range, which is narrower than the old one.

## [0.6.2] - 2026-11-20

### Reviewed and fixed: PET-CT fusion (0.6.0)
Checked on a synthetic PET-CT phantom: a PET series (4 mm pixels, 3.27 mm slices, Bq/mL with decay correction to scan start, 70 kg, 370 MBq F-18 one hour before) whose body is SUV 1 and whose hot sphere (SUV 10) sits on the CT phantom's lesion.
- **SUV is right:** the cursor reads 1.00 SUV in the body and 10.00 SUV in the sphere, so the IsiX-ported SUV maths and tag reading work.
- **Fixed: fusion on coronal, sagittal, turned and 3D MPR planes.** The overlay took the stored PET slice nearest to the view and laid it flat over it, which is only right for an axial view. Once the PET series is loaded as a volume (it is now loaded whole when fusion is on), it is resampled along exactly the plane shown, so the overlay lines up on any plane; the sphere sits on the lesion in axial and coronal views, with the right SUV under the cursor. The resampled image is cached until the plane changes. Until the volume is ready, the nearest stored slice stands in as before.
- **Fixed: half a CT pixel offset** in placing the overlay (about 0.35 mm on CT).

## [0.6.1] - 2026-11-19

### Changed: a tidier series list
- **One card for the same reconstruction in several planes.** When a series exists as complete volumes in more than one plane (for example "CEREBRO PB Cabeza 1.000" axial, coronal and sagittal), it shows as a single card with the gold **MPR** badge (the axial volume); the tags in its corner read MPR-A, MPR-C, MPR-S (and AX/COR/SAG for any other reconstructions), and clicking them shows the other volumes, labelled MPR-C / MPR-S, first. Their own reconstructions move into the same card (`twin_volumes`, `twin_parent` in `src/dicom_index.rs`).
- **Extras:** the "Single images / Scouts" group is now "Extras: scouts, dose and single images" (Spanish "Extras: localizadores, dosis e imágenes sueltas"), still folded by default. It now also takes scouts of two or three images (CT/MR/PET series too short to form a stack plane) and dose reports that cannot be placed, numbered 900 or above, of up to 20 pages (a Canon dose report had six).
- **Tag letters centred:** badges and tags centre their letters on the letters' actual ink rather than on the text box, whose trailing spacing pushed them to the right.

## [0.6.0] - 2026-11-19

### Added: PET-CT Fusion and SUV (ported from IsiX)
- **PET SUV calculation** (`src/imaging/suv.rs`, `src/frame.rs`, `src/roi/mod.rs`): reads DICOM radiopharmaceutical tags (injected dose, half-life, decay correction, patient weight, injection/acquisition times, and Philips private SUV scale factor `7053,1000`) following IsiX's `SUVParameters`, `SUVComputation`, `PETSUVConversion`, `PETWindowing`, and `SUVWindowScaling` with translated unit tests. PET images display calibrated **SUV** under the cursor (2D and GPU MPR) and in ROI statistics, histograms, and line profiles.
- **2D PET-CT / multi-modality fusion overlay** (`src/imaging/fusion.rs`, `src/app/viewport.rs`, `src/ui/toolbar.rs`, `src/ui/icons.rs`): ported IsiX's `FusionBlend`, `FusionComparison`, `PETBlendingTable`, and `ViewTransform.alphaTable` (6 alpha curves: Linear, High-Low-High, Low-High-Low, Logarithmic, Inverse Log, Flat). Added a **Fusion** toolbar button and popover (EN/ES) with one-click auto-selection of PET/NM series in the same study, opacity slider (0–100%), alpha curve picker, and fusion CLUT selector (`PET`, `HotIron`, `GEcolor`, `Spectrum`, etc.). Overlays align automatically in 3D patient (LPS) space across different matrix sizes and fields of view, and show the fused PET SUV value under the cursor.

## [0.5.37] - 2026-11-19

### Housekeeping and polish
- Spanish for the last English-only texts: the library Clear button's hint, the grouped-reconstructions hint, the ROI histogram messages and the link-group badge and its hints.
- The compact thumbnail strip takes its plane colours from the theme, so AX/COR/SAG/MPR match the series list (SAG was orange there, red elsewhere).
- Project page: the comparison and series-recognition features rewritten as short points; the comparison screenshot replaced with a two-date comparison in which the later, rolled study is turned upright automatically (synthetic phantom).
- `HANDOFF.md` brought up to v0.5.37 (comparison, series recognition, open threads, the state of the owner's unpushed local build); `BUGS.md` lists the comparison and series-filing fixes.

## [0.5.36] - 2026-11-19

### Improved: series recognition from the real spine study's DICOM tags
The owner's files showed that the coronal reconstructions are Secondary Capture pictures with no position, orientation, frame of reference or slice thickness, and nothing naming their plane; they keep the acquisition time and the kernel.
- **Canon / Toshiba kernel codes** are understood: FC01-FC29 soft tissue, FC30-FC49 and FC80+ bone, FC50-FC59 lung. The recorded kernel now counts before the series name when matching reconstructions to volumes.
- **Acquisition-time cross-check** for pictures that cannot be placed: they keep the time of the acquisition they were made from, so a volume acquired at another moment is rejected and the volume of the same moment (same kernel family first) is used. Lumbar reconstructions (+112.5 s) go under the lumbar volume, thoracic ones under the thoracic volume.
- **Canon dose pages** (a few pictures with no position and no pixel size, or numbered 900 and above, described only as "4") go into Single images / Scouts.
- The plane of these pictures still comes from their block (AX and SAG present, so this one is COR); no tag names it. Reading the plane from the picture itself is left for later, as the block rule covers every case in this study.

## [0.5.35] - 2026-11-19

### Fixed
- **Lumbar coronals were filed under the thoracic volume** because thoracic and lumbar reconstructions share names ("BLANDO Columna 2.000", "OSEO Hueso 2.000") and the coronals carry no image position. A series that cannot be placed in 3D now joins only its own block: the run of neighbouring same-named series in series-number order (`name_runs`), e.g. #28 AX, #29 SAG, #30 COR. It goes under the volume that block belongs to; a block with no volume keeps it under its first series that can be placed.
- **The plane of those series:** when a block already has two planes (AX and SAG), its series without a recorded plane is the missing one (COR) and is tagged so (`infer_missing_planes`, also for studies already in the library). It still cannot be used for 3D.

### Changed
- Lettered volume badges read `MPR-A`, `MPR-C`, `MPR-S`.

## [0.5.34] - 2026-11-19

### Improved: recognising reconstructions in spine studies (from a real whole-spine CT)
- **Series without image positions** (straightened or curved reconstructions saved as pictures, which showed as "2D") take their plane from the image orientation when it is recorded (`refine_plane`, also applied to studies already in the library), and are filed with the volume whose series carry exactly the same name, e.g. "BLANDO Columna 2.000" coronal with the "BLANDO Columna 2.000" axial and sagittal reconstructions.
- **Spanish kernel names:** BLANDO / blandas count as soft tissue, OSEO / óseo / HUESO as bone, so soft-tissue and bone reconstructions go under the matching volume.
- **Dose reports, protocol pages, topograms and localizers** (up to five images with such a name, or SR/OT/PR/KO/DOC series) go into "Single images / Scouts" (`is_auxiliary`).
- **MPR A / MPR C / MPR S:** when the same reconstruction exists as complete volumes in several planes (same MPR group or same name), each badge names its plane, in the MPR gold leaning towards the plane's colour: coral for sagittal, olive-green for coronal, and a warm sky blue for axial (gold and blue mix to grey, so axial leans further towards blue). One complete volume alone keeps plain MPR (`study_cut_badge`).
- Test built on the spine study's layout (bone and soft-tissue volumes, same-named reconstructions, position-less coronals, dose report, cervical volumes in two planes).

## [0.5.33] - 2026-11-19

### Changed
- The reconstruction tags (AX, COR, SAG) sit in the bottom-right corner of the volume's card.

## [0.5.32] - 2026-11-19

### Changed
- The reconstruction tags (AX, COR, SAG) sit directly under the "CT · #4 · 300 images" line, and the volume's card keeps its normal size (its title stays on one line).
- Unfolded reconstructions are drawn in a lighter tint of the highlight colour, with a thin line in the indent tying them to their volume, so they read as derived from it.

## [0.5.31] - 2026-11-19

### Changed
- **Reconstructions are hidden inside the volume's card.** The plane tags (AX, COR, SAG) of the reconstructions made from a complete volume now sit on a third line inside its card, and the separate "▸ Includes" line is gone. The reconstructions stay hidden at every start; clicking the tags shows or hides them as smaller cards (the tags light up while shown). Hover text in English and Spanish.

## [0.5.30] - 2026-11-19

Numbered 0.5.30 because a local 0.5.29 build exists on the owner's PC that is not on GitHub yet.

### Fixed: comparison starts at different sizes and positions
- **"= mm" zoom matched against the old image size** when a comparison turned the other study: the turned image is resliced at another size (for example 512 → 667 px), but the zoom was matched before it was drawn. The match now waits until every linked viewport has been drawn with its current image (`pending_zoom_match`, `finish_pending_zoom_match` in `src/app/mpr_sync.rs`). On the test phantom the turned image now opens at 125 % instead of 100 %, the same physical size as the reference.
- **Matching anatomy is now at the same place on screen.** A turned image was centred on the middle of its own scan (for a chest-abdomen-pelvis scan compared with an abdomen scan, a different part of the body). It is now centred on the point that matches the reference image's centre, and kept there while scrolling (`recenter_in_plane`); the pan is copied too. The scroll range is unchanged.

### Added: MPR badge and folded reconstructions in the series list
- A series that is a **complete volume** (at least 30 slices, at most 2 mm apart and at most four pixels apart) shows an amber **MPR** badge instead of AX/COR/SAG: it can be viewed in any plane without losing detail. Thicker or single-plane series keep AX, COR or SAG (`Series::is_full_volume`, `cut_badge` in `src/dicom_index.rs`). Also in the compact thumbnail strip, drag preview and search.
- **Reconstructions are folded under the volume they were made from** (`find_reconstructions`): separate axial, coronal or sagittal series that lie inside a complete volume's space, with the same modality and frame of reference, and not acquired at another moment (another contrast phase stays apart). When several volumes qualify, the same kernel family wins (soft tissue; lung and bone count as one sharp family, as Siemens B70 serves both), then the closest acquisition time and the most similar name. The volume's card shows "▸ Includes AX COR SAG (n)" (Spanish "Incluye"); clicking it unfolds smaller cards for the reconstructions.
- Tests: badges for 1, 2 and 5 mm series and short stacks; filing of soft-tissue, lung and later-phase reconstructions, and nothing from another frame of reference or moment.

## [0.5.28] - 2026-11-18

### Added
- **Hidden shortcut to the data folder:** a faint "⋯" in the bottom-right corner of **Settings** opens the folder holding the settings, library database and log (`sekhmetx.log`), for troubleshooting. Hovering it says what it does (English and Spanish). The visible **Open folder** button under "Local data" stays. Both use one helper, `open_in_file_manager` in `src/app/modals.rs`.

## [0.5.27] - 2026-11-18

### Improved: alignment level by level along the body
Between two dates the patient breathes differently, lies a little twisted or with the pelvis tilted, so one alignment for the whole scan is a compromise: on a real chest-abdomen-pelvis against abdomen comparison the chest came out lower than the other date and the pelvis turned differently from the abdomen.
- **Alignment per level** (`fit_local` in `src/volume.rs`): after the whole-scan fit, the alignment is fitted again over overlapping 8 cm stretches every 3 cm, starting from the whole-scan fit. Each stretch may move up to 30 mm in height (breathing), 15 mm sideways and 6° in any direction, and only when that clearly improves the match there (each millimetre and degree has to pay for itself, so changed organs cannot pull it off). Neighbouring stretches are smoothed, and positions between them are blended, so the linked image follows smoothly while scrolling: slice position and turn change gradually from level to level.
- Finer and longer final search for the whole-scan fit (more steps, 0.3 mm / 0.2° last step).
- `sekhmetx.log` records "Local alignment: N of M stretches refined".
- Tested on a synthetic patient lying twisted (roll changing 10° along the scan) and bent (14 mm): average error 4 mm per level against 7 mm with one fit; the earlier tests (roll, part overlap, table, changed organs) still pass.

## [0.5.26] - 2026-11-18

### Added: automatic rotation between two dates
- **The other image now turns by itself.** When the automatic alignment between two studies is trusted and **Cut** is linked, the linked viewports are turned and moved to match the viewport the comparison started from (the one active when the link was switched on, or the Compare leader), not whichever image was touched last (`link_master` in `src/app/mod.rs`). Before, a good alignment only moved the slice position, and the roll had to be corrected by hand.
- **Alignment by the body outline** (`register_by_body` in `src/volume.rs`), tried alongside the earlier whole-volume method; the better one is used. It finds the body on each axial slice (above −350 HU, the CT table removed), matches the two studies along their length by the body's cross-section, air and bone, measures the patient's roll from the outline's shape, and then refines on body voxels only. This handles scans that cover different lengths (chest-abdomen-pelvis against abdomen) and a rolled patient. When the fine match stays weak but the outline evidence agrees across slices, the outline result is used and the status says "Aligned by the body outline (approximate)" / "Alineado por el contorno del cuerpo (aprox.)". Tested on synthetic two-date phantoms with a 17° roll, part overlap, a table, and changed interior.
- **Log lines for troubleshooting:** `sekhmetx.log` records each alignment ("Body registration: profile …, height shift …, outline roll …" and "Registration finished: score …, trusted …").

## [0.5.25] - 2026-11-18

### Fixed
- **"= mm" zoom link showed the two images at different scales** when one plane was turned (3D MPR): it compared the source slices' field of view, but a turned plane is shown as a resliced image of another size. It now matches the scale actually on screen (millimetres per screen pixel, measured each time a viewport is drawn). On the test phantom a 20 cm ruler measured 331 px and 370 px before, and 331 px in both after.

### Added
- **Ctrl (Cmd on Mac) = this viewport only, for everything:** while held, scrolling (Scroll tool, arrow keys, slider), zoom, pan, window/level, 2D rotation and 3D rotation change only the viewport you are working in. After moving or turning one viewport alone with **Cut** linked, its new offset is locked automatically when Ctrl/Cmd is released, so the viewports stay linked with that difference. Zooming one alone switches the zoom link from "= mm" to "Rel" so the sizes stay as set. (`Ctrl`+wheel, which zooms, now zooms only that viewport.)
- **The viewport you start from leads when you switch a link on:** turning on **Cut** makes the other linked viewports take the active viewport's plane, position, rotation and flips (through the registration or manual lock when there is one); **WL/WW** gives them its window; **Zoom "= mm"** its scale. To make the first look like the second, start from the second. Shared with **Compare** (`align_plane_to`, `align_linked_to` in `src/app/mpr_sync.rs`).

## [0.5.24] - 2026-11-18

### Fixed: rotation could not be matched between two studies of a patient lying rotated
When the automatic 3D alignment between two dates fails (score below 0.45; for example a thorax-abdomen-pelvis scan compared with an abdomen-only scan, with the patient rolled), rotation sync could not be made to work:
- Rotating either image with **3D Rotate** or **Rotate** copied its exact orientation onto the linked image, so a correction for the patient's roll could never exist between the two; **Lock 3D Sync** then recorded "no difference".
- A background alignment that finished after **Lock 3D Sync** silently replaced the lock with its own low score, so the lock was ignored.

Now:
- **Rotation follows as a change, not a copy** (`MprPlane3D::rotation_since` / `rotate_axes` in `src/volume.rs`, `sync_mpr_orientation_from` and `sync_rotation_from` in `src/app/mpr_sync.rs`): rotating one image turns the linked one by the same amount, keeping any difference set between them. Tested.
- **Ctrl+drag (Cmd on Mac) with Rotate or 3D Rotate turns only that image**, to correct one date's roll; then **Lock 3D Sync** keeps that alignment.
- **A manual lock is never replaced** by a background alignment (`locked_pairs` in `src/app/mod.rs`).
- **Clear status text**, in English and Spanish: "Alignment locked by hand", or, when automatic alignment fails, what to do ("Ctrl+rotate this image to match, then Lock 3D Sync"). The text is wrapped below the patient details instead of running into them. The bottom-left "Sync Locked (NCC …)" readout, which appeared even when nothing was locked, now says "locked" only for a real lock.
- Rotation readout shows 0° instead of 360°.

## [0.5.23] - 2026-11-18
- 2D rotation (toolbar and right-click menu) synced to linked viewports; registration rotation applied only when reliable; registration search widened for partial overlap and patient roll (Z sweep and ±24° roll).

## [0.5.18] - 2026-11-17

### Fixed
- **Windows with no Vulkan driver could not start the app (since 0.5.13).** Vulkan is now used only when the PC has a Vulkan graphics driver; otherwise Direct3D 12 is used as before. This matters for many Intel graphics, virtual machines and Windows-on-ARM laptops. The check is also exercised in the tests.
- **Dragging an ROI's corner onto its opposite corner left an empty "0 px" ROI** that was saved. The ROI now snaps back to its shape before the drag.
- **Double-clicking a viewport in a multi-viewport layout reset its zoom and pan** as well as enlarging it. It now only enlarges it; double-click still resets the view in a single viewport.
- **Wrong shortcut letters:** the Angle and Cobb angle tools were labelled `A` and `C`, but those keys switch to axial and coronal.
- Lint error (`clippy::drop_non_drop`) that newer Rust reports in `src/app/overlays.rs`, which would fail CI once GitHub's Rust is updated.

### Improved (interface)
- Right-click tool palette: drawn icons for Arrow and Cobb angle (they reused the Length and Angle icons), Pencil added, full tool descriptions as tooltips.
- Menu items no longer carry decorative emoji (★ kept for key images); the 3D item reads "3D MPR" as in the toolbar.
- The cursor readout no longer stays in the status bar while the library is shown.
- Spanish for the remaining English text: "files missing" note, update badge and tooltips, transfer-function stop removal.

### Documentation
- `CHANGELOG.md` entries for 0.5.6–0.5.17 (they were not recorded at the time), README features and shortcuts brought up to date.

## [0.5.17] - 2026-11-16
- Patient age next to the date of birth; double-click a viewport to enlarge it; 2D/3D orbit rotation kept in sync; scrubber direction fix; Ax/Cor/Sag buttons recentre the image.

## [0.5.15] - 2026-11-16
- Fixed an `unused_mut` lint on macOS/Linux.

## [0.5.14] - 2026-11-16
- **Clear Library** asks for confirmation and only empties the library list, never folders on disk. Removing a study can move its image files to the Recycle Bin / Trash (new `trash` dependency) instead of deleting them.

## [0.5.13] - 2026-11-16
- Vulkan preferred on Windows (see the 0.5.18 fix); long/short MPR sync fallback; sharper ROI handles; phases of one orthogonal MPR acquisition grouped.

## [0.5.12] - 2026-11-16
- ROI editing: move by the centre dot, reshape by handles, delete the selected ROI. Cobb angle and Arrow (with text) tools. ROI histogram and line profile. OLED (pure black) theme. Removing a study's files from disk. Separation of acquisition phases.

## [0.5.11] - 2026-11-16
- Key-image filter and anonymized case-summary export; live ratio between two lengths; calibration of pixel spacing from a known length.

## [0.5.10] - 2026-11-16
- Key images (stored in the library database; `K` key and ★ button; export). ROI mean/SD on GPU-reconstructed MPR planes. ROI callouts can be dragged.

## [0.5.6] - 2026-11-16
- Right-click quick-tool palette, maximise a viewport, "images only" toggle that hides the annotations. CI security audit switched to `cargo audit`.

## [0.5.5] - 2026-11-16

### Ported from IsiX 6.0.4 (review in `porting/reports/2026-11-16-isix-6.0.4-review.md`)
- **VOI LUT fixes (`src/imaging/voi_lut.rs`, `src/frame.rs`):** a VOI LUT is now applied to every image, including one whose pixels all fall outside the table (previously treated as a corrupt table and ignored); images with a rescale slope/intercept now use their VOI LUT, entered by the rescaled value; a one-entry table is valid. Affects mainly CR, DX and mammography. IsiX's tests translated.
- **Cine is not a volume (`src/volume.rs`):** a series whose images all sit at the same position is no longer accepted as a 3D volume.
- **Exponential slab-thickness slider (`src/imaging/slab_scale.rs`, `src/ui/toolbar.rs`):** fine steps for thin slabs and whole millimetres in between, with the thickness shown and editable beside it. The thick end stays at 50 mm (see `DEVIATIONS.md`).

### Improved (interface)
- **Library table sorts** by any column: click a header, click again to reverse. Default is patient name; the choice is remembered.
- **Settings and first-run dialogs:** section headings, button-style choices, paths in boxes; update status messages translated to Spanish.
- **Viewport slice slider** sits above the bottom ruler instead of on top of it, and follows the accent colour.
- **Metadata inspector** translated to Spanish (it was English-only).
- **Slab mode names** translated (`Fino`, `Media`).

### Project
- **IsiX tracking restored:** `porting/upstream.toml` is back (IsiX only) and marked reviewed up to IsiX 6.0.4; 11 new IsiX files assigned in the porting map.
- **`AGENTS.md` / `GEMINI.md` rewritten** for the current layout, commands and the owner's standing rules.

## [0.5.4] - 2026-11-16

### Removed
- **Web-portal PACS login** (`src/pacs_web/`, the `--pacs-login` helper, the Institution Login / Search PACS / Refresh buttons and their dialogs). It did not work reliably and showed one institution's name to every user. It will come back later in a different form. Nothing ported from IsiX is affected.
- The embedded web-browser components it needed (`wry`, `tao`, and on Linux WebKitGTK), so the app is smaller and Linux no longer needs WebKitGTK installed.

### Added
- **One-time clean-up of the old portal's data (`src/legacy_cleanup.rs`):** on first start, the saved portal password and session cookies are deleted from the system keychain, the portal settings are deleted from the local database, and the web-browser profile folder is removed.
- **Ax / Cor / Sag buttons light up** for the plane on screen in 3D MPR. A series' own acquisition plane counts even with gantry tilt; any other plane must be within about 3° of a patient axis, otherwise it is treated as oblique and none lights up.
- **Accent colour in Settings:** eight presets or a custom colour, plus an option to tint the toolbar and status bar with it. Remembered between sessions.

### Documentation and licensing
- **README rewritten** as the project's landing page: what SekhmetX is, that it is a port of IsiX DICOM Viewer by Thales Matheus M Santos (ThalesMMS) and how the port works, features, downloads, shortcuts (the `A` key is Axial, not Angle), building, and licence and credits. Screenshots from a synthetic phantom in `docs/screenshots/`, plus a social preview image.
- **Licence files added:** `LICENSE` (GNU LGPL v3), `COPYING` (GNU GPL v3) and `NOTICE` (credits to IsiX, Horos, OsiriX and third-party libraries). They are now included in every release download.

## [0.5.3] - 2026-11-16

### Improved (Interface look — pass 2, second toolbar row / status bar / library details)
- **3D VR and link controls (`src/ui/toolbar.rs`):** emoji labels replaced by plain text buttons that show their on/off state; a `Link` caption precedes the Zoom / WL/WW / Cut toggles. All of these controls, their tooltips and menus are now translated to Spanish (they were English-only).
- **View menu:** on/off items are checkboxes.
- **Status bar (`src/app/mod.rs`):** drawn gear icon for Settings; PACS, refresh and crash-log buttons without emoji.
- **Library details pane (`src/app/browser.rs`):** the selected study's patient, ID, birth date, description, date, accession and contents are shown beside the series thumbnails, with `Open study` and `Open tiled` buttons.
- **Light theme:** buttons and drop-downs have a visible body.

## [0.5.2] - 2026-11-16

### Improved (Interface look — pass 1, toolbar / sidebar / library)
- **One theme for the whole app (`src/ui/theme.rs`):** a single palette, spacing and text sizes replace the per-screen colours; the toolbar and status bar get their own darker chrome.
- **Drawn toolbar icons (`src/ui/icons.rs`, `src/ui/toolbar.rs`):** mouse tools and ROI tools are icon buttons in segmented groups; Library, Sidebar, Open, layout, Ax·Cor·Sag, 3D MPR, 3D VR, View, Meta-Data and Cine are icon tiles with their own caption. The icons are our own vector drawings and stay sharp at any display scale. Emoji and text-only buttons are gone from the toolbar and slice strip.
- **Series cards in the sidebar (`src/app/browser.rs`):** each series shows its thumbnail, description, a coloured plane badge (`AX` / `COR` / `SAG`) and modality, number and image count, instead of a monospaced text row.
- **Library table (`src/app/browser.rs`):** left-aligned columns, numeric columns right-aligned, striped rows, accent-coloured selection, row actions (open, tile, remove) as icons that no longer run off the right edge; albums list with counts; headers translated to Spanish.

### Fixed
- `cargo clippy -- -D warnings` failed on Rust 1.97 (`needless_range_loop` in `src/imaging/convolution.rs`).

## [0.5.1] - 2026-11-16

### Added
- **Dark mode by default with a Theme setting** (`Dark` / `Light` / `System`) in Settings and the first-run notice.
- **Compare popover:** choose which viewports to compare; WL/WW linking is opt-in; disabled with fewer than two loaded viewports.
- **Windows file metadata** embedded in the executable (`build.rs`) and symbols no longer fully stripped, to reduce antivirus false positives.

## [0.5.0] - 2026-11-16

### Added (3D Volume Rendering — Stage 5)
- **3D Clipping / Crop Box (`src/gpu_view.rs`, `src/ui/toolbar.rs`, `src/app/mod.rs`):** Added `✂ Clip` sliders (`X / Y / Z` min/max bounds) to intersect 3D rays against the cropped sub-volume, plus **Reset Clip**.
- **3D Background Color Controls (`src/gpu_view.rs`, `src/ui/toolbar.rs`):** Added `🎨 BG` presets (`Black`, `Dark Slate`, `Deep Navy`, `White`) and custom RGB picker.
- **3D Anatomical Orientation Cube Widget (`src/app/viewport.rs`):** Added live `L/R`, `A/P`, and `S/I` axis widget in the bottom-right corner of 3D VR/MIP viewports.

## [0.4.10] - 2026-11-16

### Added (3D Volume Rendering — Stage 4)
- **Interactive Histogram & 1D Transfer-Function Curve Editor (`src/app/modals.rs`, `src/imaging/vr_presets.rs`, `src/gpu_view.rs`):**
  - Added cached 128-bin log-scaled HU histogram behind a draggable piecewise-linear opacity/color curve (`📈 TF`).
  - Supports dragging control points, double-clicking to add stops, right-clicking (or `🗑`) to remove interior stops, RGB color editing, and dirty-hashed GPU LUT uploads.

## [0.4.9] - 2026-11-16

### Added & Fixed (Comparison Linking & Zoom Modes)
- **Two Zoom-Link Modes (`src/app/mpr_sync.rs`, `src/ui/toolbar.rs`):** Added **`= mm`** (same physical FOV size across viewports) vs **`Rel`** (preserve relative zoom at moment of link) when `🔗 Zoom` is active.
- **Fixed `⚓ Lock 3D Sync`:** Now automatically ensures a default link pair and turns on `🔗 Cut` (`link_cut = true`).
- **`⚖ Compare` / `⚖ Comparar` Mode (`src/app/mpr_sync.rs`, `src/ui/toolbar.rs`):** One-click comparison links Zoom (`= mm`), WL/WW, and Cut, matches WL/WW/pan/zoom, enables 3D MPR on linked volumes, and aligns 3D XYZ planes via `RigidTransform3D`.

## [0.4.8] - 2026-11-15

### Added (Productivity & Clipboard)
- **`Ctrl+C` / `Cmd+C` Anonymized HD Screenshot (`src/app/mod.rs`, `src/app/overlays.rs`):** Captures the active 2D/MPR/VR viewport at full display resolution with patient PHI stripped and copies it to the OS clipboard via `arboard`.
- **Right-Click Viewport Context Menu (`src/app/viewport.rs`):** Clean right-click menu with Copy Anonymized Image, Export, 3D MPR/VR/Ax-Cor-Sag toggles, WL/WW Presets, Transform, Clear ROIs, and Reset Viewport.
- **Drag-and-Drop Series / Cuts (`src/app/browser.rs`, `src/app/viewport.rs`):** Drag any series or compact thumbnail directly onto any empty or loaded viewport.

## [0.4.7] - 2026-11-15

### Added & Fixed (3D Volume Rendering — Stage 3)
- **3D Gradient Normals & Blinn-Phong Shading (`src/gpu_view.rs`, `src/ui/toolbar.rs`):** Added physical-aspect central-difference gradient estimation and studio key-light Blinn-Phong shading with **`☀ Shading`** toggle and **Ambient / Diffuse / Specular** sliders.
- **Centered Settings Cog (`src/app/mod.rs`):** Custom painted `24×18` pill in the status bar centering `⚙`.

## [0.4.6] - 2026-11-15

### Added (3D Volume Rendering — Stage 2)
- **1D RGBA Transfer Function LUTs & OsiriX-Style 3D Presets (`src/imaging/vr_presets.rs`, `src/gpu_view.rs`, `src/ui/toolbar.rs`):** Added `Default`, `Bone`, `Angio / Vascular`, `Soft Tissue`, and `Lung / Airway` presets with linearly interpolated LUT sampling and exponential opacity correction.

## [0.4.5] - 2026-11-15

### Improved (Toolbar & Settings)
- Moved Settings (`⚙`) and update indicator to the bottom-right status bar; removed the `App` toolbar group.
- Added **Updates** mode controls (`Check on startup` / `Manual only` + `Check now`) in Settings and a **Language** selector to the first-run notice modal.

## [0.4.4] - 2026-11-15

### Improved (Non-Fullscreen Layout)
- Inlined the slice scrubber & MPR/VR strip onto the second toolbar row when wrapped groups leave room, eliminating the mostly-empty third row.

## [0.4.3] - 2026-11-15

### Improved (Responsive Toolbar, Library Unload & Compact Sidebar)
- Replaced the `»` overflow popup with dynamic multi-row toolbar wrapping and mode-specific group/button hiding (Library vs 2D/MPR vs 3D VR).
- Moved highlighted **`← Library`** / **`← Biblioteca`** to the top-left toolbar (unloading decoded frames/volumes on return).
- Added **Compact Sidebar Mode** (`96 px` thumbnail strip of the current patient's acquisitions with `AX`/`COR`/`SAG` cut badges).

## [0.4.2] - 2026-11-15

### Fixed (3D VR Orientation & Rotation)
- Derived the 3D VR camera basis (`v_left`, `v_sup`, `v_ant`) from `Volume3D`'s DICOM patient-LPS vectors so Superior/head is always up and Inferior/pelvis is always down.
- Wired View-menu `Rotate 90° CCW/CW` and `Flip H/V` into `VolumeVrCallback`.

## [0.4.1] - 2026-11-15

### Added (3D Volume Rendering — Stage 1)
- Added WGSL GPU 3D ray-caster (`VR` alpha-compositing & `3D MIP`), `🧊 VR` toolbar toggle, `VR | MIP | Front | Left | Top` strip, and interactive 3D orbit/zoom/WL.

## [0.4.0] - 2026-11-15

### Added (OsiriX-Inspired UI Overhaul)
- Full-screen Database Library view, OsiriX-style grouped toolbar, multi-viewport link groups (`1–4`) with colored badges, and side-by-side DICOM Meta-Data Inspector.

---

## [0.2.7] - 2026-11-14

### Improved (Default Scroll, Auto-3D MPR & Plane Hotkeys)
- **Default Scroll Tool (`src/app.rs`):** SekhmetX now opens with the **Scroll** tool active instead of Window/Level.
- **Auto-3D on MPR-Capable Series (`src/app.rs`):** Opening an MPR-capable series automatically enables 3D MPR once its volume finishes assembling (while still allowing manual toggle-off).
- **`A` / `C` / `S` Plane Hotkeys (`src/app.rs`, `README.md`):** Bound **`A`** (Axial), **`C`** (Coronal), and **`S`** (Sagittal) to switch planes (using native sibling series in the MPR group when available).

---

## [0.2.6] - 2026-11-14

### Improved (Native-Resolution MPR Plane Switching & Version Badge)
- **Native High-Definition `Ax` / `Cor` / `Sag` Switching (`src/app.rs`, `src/ui/toolbar.rs`):**
  - Clicking `Ax`, `Cor`, or `Sag` (or opening `⊞ Ax·Cor·Sag` 3-pane Orthogonal MPR) now automatically switches to the matching native Axial / Coronal / Sagittal sibling series in the MPR group when available, preserving WL/WW, CLUT, invert, convolution, and anatomical slice position — delivering full native scanner resolution instead of reslicing a thicker axis.
- **Status Bar Version Badge (`src/app.rs`):**
  - Added the build version (`v0.2.6`) at the bottom-right corner of the status bar, and localized the empty-viewport drop hint.

---

## [0.2.5] - 2026-11-14

### Added (P2 Step 1 — Export & DICOM Anonymization)
- **Image, Series & Anonymized DICOM Export (`src/export.rs`, `src/ui/toolbar.rs`, `src/app.rs`):**
  - Added **Export Image (PNG)**, **Export Series (PNGs)**, and **Export Anonymized DICOM** under `View ▾ -> Export` (localized in English & Spanish).
  - De-identification strips private tags (odd DICOM groups), removes sensitive address/telephone/comment tags, replaces patient/institution/accession identifiers, clears study/birth dates, and remaps `StudyInstanceUID`, `SeriesInstanceUID`, `SOPInstanceUID`, and `FrameOfReferenceUID` consistently across exported series.

---

## [0.2.4] - 2026-11-14

### Added & Improved (P1 Hardening & Parity)
- **Managed Library & Persistent ZIP Studies (`src/db.rs`, `src/app.rs`):**
  - Added `CopyToLibraryPolicy` (`Ask` / `Always` / `Never`) with an inline prompt when opening `.zip` archives to copy studies into `<data dir>/SekhmetX/Studies/<StudyUID>/`.
  - Added library disk usage readout (MB), `"Clear"` library button, and managed-copy cleanup on `"Remove from library"` / `"Clear"`.
- **SQLite Schema v2 & Missing-File Handling (`src/db.rs`, `src/dicom_index.rs`):**
  - Added `PRAGMA user_version = 2` migration adding `modality`, `image_count`, `comments`, `date_added`, `last_opened`, `managed_dir` columns and the `rois` table.
  - Studies whose source files moved on disk now remain visible with a `⚠ [files missing]` badge instead of disappearing silently.
- **Persistent ROIs (`src/db.rs`, `src/app.rs`, `src/ui/toolbar.rs`):**
  - ROIs (`Length`, `Angle`, `Oval`, `Rect`, `Polygon`, `Pencil`, `Point`) are automatically saved to and restored from SQLite per `(path, frame)` key.
- **Complete Bilingual UI (`src/i18n.rs`, `src/ui/toolbar.rs`, `src/app.rs`):**
  - Routed remaining toolbar, view menu, ROI, and ZIP copy prompt strings through `Strings` (`EN` / `ES`) with zero unused-field warnings and an EN/ES non-empty parity test.
- **CLI ROI Comparison Mode & Documentation (`src/main.rs`, `DEVIATIONS.md`, `porting/map.toml`, `PORTING_MAP.md`):**
  - Added `sekhmetx --roi` to compute area, mean, SD, min, max (for `ellipse`/`rect`) and length in mm (for `length`) for direct comparison with Horos.
  - Added `DEVIATIONS.md`, ported additional IsiXROI edge-case tests, and updated `porting/map.toml` + `PORTING_MAP.md`.

---

## [0.2.3] - 2026-11-14

### Fixed & Hardened (Correctness Pass)
- **Native-Plane MPR & Sibling Blending (`src/volume.rs`, `src/app.rs`):**
  - Native-plane MPR (`SlabMode::Thin`) now returns exact bit-identical source slice voxels and source slice thickness (`Thk`), eliminating resampling blur ("3D loses detail").
  - Oblique MPR now samples only the viewport's own volume by default; multi-series sibling blending moved behind an explicit off-by-default `Blend Siblings` toggle that displays `"Blended from N series (ROI stats disabled)"` and disables ROI pixel statistics while active.
- **On-Screen Readouts & GPU Interpolation (`src/app.rs`, `src/gpu_view.rs`, `src/frame.rs`):**
  - Fixed duplicate `"HU HU"` suffix in status bar cursor readout and shifted the `AXIAL`/`CORONAL`/`SAGITTAL` plane badge below the top orientation letter.
  - Restored Horos-style post-windowing bilinear interpolation in the WGSL fragment shader with a View-menu toggle (`Smooth Interpolation (Bilinear)`).
  - Kept 2D spatial convolution presentation-only so cursor readouts and ROI statistics always read the unconvolved source pixels (matching IsiX `DCMPix+DisplaySource`).
- **3D Volume Validation & Tilted Gantry (`src/volume.rs`, `src/app.rs`):**
  - Ported IsiX `SliceIntervalRegularity` into `Volume3D::from_series_checked` (`Result<Arc<Self>, VolumeError>`) to detect missing slices, duplicates, variable intervals, dimension mismatches, and missing geometry while allowing regular tilted-gantry stacks.
  - Inverted the full 3×3 `(row·dx, col·dy, slice·dz)` basis matrix in `Volume3D::lps_to_voxel` for exact round-trip accuracy under gantry tilt.
  - Surfaced exact irregularity reasons in the Force-3D warning dialog, added `"Geometry not verified: measurements disabled"` banner when forced on unverified geometry, and kept uncalibrated (`PixelSpacing`-less) images in `px` rather than `mm`.
- **Non-Blocking Cross-Study Registration (`src/app.rs`, `src/volume.rs`):**
  - Moved `RigidTransform3D::register` onto a worker thread (`"Aligning…"` status), short-circuited matching `FrameOfReferenceUID` to identity, computed one transform + exact inverse, and displayed alignment score / position-sync fallback banners.
- **Hardened Auto-Updater & ZIP Import (`src/updater.rs`, `src/dicom_index.rs`, `.github/workflows/release.yml`):**
  - Added `SHA256SUMS` generation in CI and streaming-to-disk SHA-256 verification before `self_replace`, plus a startup-check toggle and unsigned-build notice in the Update modal.
  - Replaced the hand-written ZIP parser and `tar` fallback with streaming `zip::ZipArchive` (`enclosed_name()`, ZIP64, entry/size caps, per-process temp dir, and stale cache cleanup).

---

## [0.2.2] - 2026-11-14

### Added
- Rebranded project, binary (`sekhmetx`), and GitHub repository (`CosmicTaco22/SekhmetX`) to **SekhmetX**.
- Added crash-safe SQLite database (`src/db.rs`, WAL mode) for study/series indexing and user settings.
- Added English / Spanish (`EN` / `ES`) localization (`src/i18n.rs`).
- Added in-app GitHub Releases auto-updater (`src/updater.rs`).

---

## [0.2.1] - 2026-11-14

### Fixed
- Fixed 686-image Angio stack missing 3D MPR & jumping slices (`max_focus_len.max(512)` queue radius, native normal alignment).
- Locked native-aligned MPR to exact native dimensions and in-plane spacing.
- Separated MIP vs non-MIP stacks in Study Browser MPR grouping.

---

## [0.2.0] - 2026-11-14

### Added
- **In-Place Single-Viewport 3D MPR & 3D Trackball Rotation (`src/volume.rs`, `src/app.rs`):**
  - Load and slice a 3D volume directly inside any single viewport cell (`🧊 3D MPR`) without opening three separate orthogonal sub-windows.
  - Interactive **3D Trackball Rotation (`3D Rotate` / `O`)**: drag horizontally or vertically to orbit the 3D slicing plane through any oblique angle; hold `Shift` while dragging to roll/tilt in-plane.
  - One-click **Axial (`Ax`)**, **Coronal (`Cor`)**, **Sagittal (`Sag`)**, and **Native (`Nat`)** plane buttons.
  - **Thick-Slab Projections (`Slab: Thin / MIP / MinIP / Mean`)** with an interactive `1.0–50.0 mm` slab thickness slider and parallel ray-marched slab integration.
- **Computational Cross-Study 3D Synchronization & 6-DOF Rigid Registration (`src/volume.rs`):**
  - Automatic 3D foreground anatomical centroid detection (filtering background air) and multi-scale 6-DOF (3D translation + 3D rotation) **Normalized Cross-Correlation (NCC)** rigid registration (`RigidTransform3D`).
  - Automatically locks two comparison studies (e.g., longitudinal brain CT/MRI scans from different dates or scanners) to the same anatomical height and 3D cut angle across Axial, Coronal, Sagittal, and Oblique 3D rotations.
  - Manual **`⚓ Lock 3D Sync`** button in the toolbar to lock or fine-tune any custom 3D slice/angle alignment between comparison viewports.
- **Automatic Plane Classification & Acquisition-Time MPR Auto-Grouping (`src/dicom_index.rs`):**
  - Automatically identifies the dominant anatomical plane (`[AX]`, `[COR]`, `[SAG]`, `[OBL]`) of every series from `ImageOrientationPatient` cosines and flags 3D-capable stacks with `·MPR`.
  - Automatically detects separated Axial, Coronal, and Sagittal reconstructions acquired at the same time (`AcquisitionTime` / `ContentTime` / `SeriesTime`) and groups them under a **`🧊 MPR [AX·COR·SAG]`** entry in the Study Browser with quick `AX`, `COR`, `SAG` buttons.
  - **Hybrid Multi-Series Tri-Planar Resolution Fusion**: blends high-resolution in-plane data from sibling Axial, Coronal, and Sagittal stacks weighted by $\cos^4(\theta)$ during 3D oblique MPR slicing.
- **Full Horos / IsiX Regions of Interest (`IsiXROI`) & Interior Pixel Statistics (`src/roi/`):**
  - Ported `IsiXROI` (`ROIPlanarGeometry`, `ROIBoundingBox`, `ROIDragConstraint`, `ROISpline`, `ROIPixelStatistics`, `ROIValueStatistics`, `CalciumScoring`, `ROILengthRatio`, `ROIRasterConversion`, `ROIScanline`, `ROIPolygonClip`, `ROIPolygonFill`, `ROIMasks`) with 20 unit tests.
  - Interactive ROI tools & shortcuts:
    - **`Length` (`L` / `M`)**: click-drag or 2-click calibrated distance in `mm` / `cm`.
    - **`Angle` (`A`)**: 3-click or drag-then-click angle measurement in degrees.
    - **`◯ Oval` (`E`)** & **`▭ Rect` (`B`)**: calibrated Area ($\text{cm}^2 / \text{mm}^2$), Perimeter, Mean, SD, Min, and Max (`HU`).
    - **`⬠ Poly` (`G`)**: multi-vertex closed polygon ROI (`Enter` or click start vertex to close).
    - **`✏ Pencil` (`F`)**: freehand ROI with Numerical Recipes cubic spline smoothing.
    - **`⌖ Point` (`T`)**: 2D point probe displaying calibrated intensity (`HU`) and 3D patient `XYZ` (`mm`) coordinates.
  - Horos-style dark translucent ROI callout boxes and `🗑 Clear ROIs` toolbar action.
- **31 Horos Colour Lookup Tables (`CLUT`) & 22 Horos 2D Spatial Convolution Filters (`src/imaging/`):**
  - Ported `ColorLookupTable`, `ColourTableState`, `ColourTableBook`, and all **31 factory Horos CLUTs** (`PET`, `HotIron`, `NIH`, `Jet`, `Spectrum`, `Rainbow`, `BlackBody`, `French`, `Perfusion`, `GEcolor`, `PPU Viridis`, `PPU Inferno`, `PPU Magma`, `PPU Plasma`, `VR Bones`, `VR Muscles-Bones`, `VR Red Vessels`, etc.) on both GPU (`wgpu` WGSL shader) and CPU pipelines.
  - Ported `ImageConvolution`, `SeriesConvolution`, `ConvolutionKernelBook`, and all **22 factory Horos 2D convolution presets** (`Bone Filter 3x3`, `Sharpen 3x3`, `Sharpen 5x5`, `Basic Smooth 5x5`, `Gaussian blur`, `Blur 3x3`, `Blur 5x5`, `Lowpass`, `Highpass 5x5`, `Edge 3x3`, `Laplacian`, `Hat`, `Emboss`, etc.).
- **Multi-Series Visual Layout Picker, Navigation Controls & Horos Study Browser (`src/navigation.rs`, `src/app.rs`):**
  - Interactive **`4 × 4` visual square-grid layout selector (`⊞ Layout`)** (`1×1` up to `4×4` / 16 viewports).
  - Non-wheel slice & series navigation: `Scroll` drag tool (`S`), toolbar **`◀ Se` / `Se ▶`**, **`⏮ ◀ [Slice Slider] ▶ ⏭`**, and an on-viewport floating bottom scrubber bar.
  -Ported `IsiXGeometry` (`Vector3`, `Line3`, `Plane3`, `AffineTransform3D`, `PlanarGeometry`, `PackedVectors`, `BezierCore`) and `IsiXImaging` geometry (`ImagePlaneGeometry`, `ImagePlaneCoordinates`, `PlaneGeometry`, `LineGeometry`, `ViewTransform`, `ViewportState`, `OrientationLetters`, `SliceSynchronizer`, `ReferenceLines`) with 3D cross-reference scout cut lines and `A/P/R/L/S/I` edge orientation letters.
  - Study Browser **Search bar (`🔍`)**, **Modality filter pills (`All`, `CT`, `MR`, `US`, `DX/CR`, `PT/NM`)**, and **live rendered 38×38 DICOM series mini-thumbnails**.
- **Non-Destructive `.zip` Archive Support (`src/dicom_index.rs`):**
  - Open or drag-and-drop `.zip` patient archives directly; extracts into an isolated temporary folder (`%TEMP%\rdicom-zip-cache\zip-<hash>`) without modifying the original `.zip` and cleans up automatically on exit.

---

## [0.1.0] - 2026-11-13

### Added
- Initial release of **RDicom Viewer** for Windows (`eframe`/`egui` + `wgpu` + `dicom-rs`).
- Recursive DICOM folder and file indexing grouped by Patient, Study, and Series (splitting sub-series by geometry/orientation).
- Ported IsiX window/level pipeline (`window`, `voi_lut`, `defaults`, `photometry`, `drag`, `presets`) with GPU (`wgpu`) and CPU rendering paths.
- Support for uncompressed, JPEG baseline/lossless, JPEG 2000 (OpenJPEG), JPEG-LS (CharLS), RLE, and Deflate transfer syntaxes.
- Command-line utilities (`--list`, `--check`, `--render`) and synthetic DICOM test fixture generator (`tools/make_test_dicom.py`).
- Upstream IsiX/Horos porting map and tracker (`porting/map.toml`, `PORTING_MAP.md`, `tools/upstream.py`).
