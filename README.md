<div align="center">

<img src="assets/icon/sekhmetx-256.png" alt="SekhmetX icon" width="128">

# SekhmetX

**A fast, native DICOM viewer for Windows, macOS and Linux.**<br>
The Horos way of reading studies, rebuilt in Rust from [IsiX DICOM Viewer](https://github.com/ThalesMMS/IsiX-DICOM-Viewer-macOS).

[![Latest release](https://img.shields.io/github/v/release/CosmicTaco22/SekhmetX?label=download&sort=semver&style=flat-square)](https://github.com/CosmicTaco22/SekhmetX/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/CosmicTaco22/SekhmetX/total?style=flat-square&label=downloads)](https://github.com/CosmicTaco22/SekhmetX/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/CosmicTaco22/SekhmetX/ci.yml?branch=master&style=flat-square&label=build)](https://github.com/CosmicTaco22/SekhmetX/actions/workflows/ci.yml)
[![License: LGPL v3](https://img.shields.io/badge/license-LGPL--3.0--or--later-blue?style=flat-square)](LICENSE)
![Platforms](https://img.shields.io/badge/Windows%20·%20macOS%20·%20Linux-informational?style=flat-square&label=runs%20on)
![Made with Rust](https://img.shields.io/badge/made%20with-Rust-dea584?style=flat-square&logo=rust)

[**Website**](https://cosmictaco22.github.io/SekhmetX/) · [**Download**](#download) · [Features](#features) · [Mouse and keyboard](#mouse-and-keyboard) · [Build from source](#build-from-source) · [Changelog](CHANGELOG.md)

</div>

![Three-plane MPR with linked crosshairs](docs/screenshots/ortho.png)

> [!IMPORTANT]
> **Not a medical device.** SekhmetX is for personal use, teaching, research and
> second opinions. It is not certified for primary diagnosis.

## Why SekhmetX

[IsiX](https://github.com/ThalesMMS/IsiX-DICOM-Viewer-macOS), by
**Thales Matheus M Santos ([@ThalesMMS](https://github.com/ThalesMMS))**, is an
independently maintained fork of [Horos](https://github.com/horosproject/horos),
which is itself derived from OsiriX. All three are macOS-only. SekhmetX rebuilds
IsiX piece by piece in Rust so the same layout, shortcuts and behaviour run
natively on Windows, macOS and Linux from a single executable.

It is written by a radiologist who reads on both a Mac and a Windows PC, for
people who want a light, responsive viewer that feels like the one they already
know.

<table>
<tr>
<td width="33%" valign="top">

**⚡ Light and fast**<br>
One small program, GPU drawing (Direct3D 12, Metal or Vulkan), a library that opens instantly.

</td>
<td width="33%" valign="top">

**🧭 Horos at heart**<br>
The same layout, shortcuts, window presets, colour tables and filters, on every system.

</td>
<td width="33%" valign="top">

**🧊 MPR, curved MPR and 3D**<br>
Linked three-plane MPR, smooth thick slabs beyond 50 mm, curved MPR with NASCET stenosis & plaque analysis, progressive Cinematic 3D, crop box, CT bone removal, DICOM SEG, RTSTRUCT and `.glb` export.

</td>
</tr>
<tr>
<td valign="top">

**📏 Honest & guided measurements**<br>
2D & 3D ROIs (with mirror & clone), Brush masks, Repulsor, **23 guided clinical calculators** (Dual-Energy / Spectral CT, MRPI, Evans, L3, liver PDFF/R2*, Couinaud I–VIII, Dental CBCT OPG, PI-RADS v2.1, Fleischner/Lung-RADS, Coronary Calcium CAC-DRS, Cath-Lab QCA, Orthopaedics, Ellipsoid/CTR, CT emphysema, Genant, aorta, nodes, A/N, VDT/RECIST, PET MTV/TLG/SUL, Breast MR, Nuclear Med, DWI/DTI/DSC/Tofts), BI-RADS/LI-RADS/TI-RADS, Film Composer & DICOM Print, DICOM SR, SEG & PDF.

</td>
<td valign="top">

**🌐 PACS and DICOMweb**<br>
Search, retrieve, **automatic prior-study prefetch**, retryable send (with DICOM TLS, JPEG XL & HTJ2K), worklist, autorouting, RIS links, Guided Direct Modality Receive, Open Study from URL, DICOM Print SCU/SCP and a TLS-capable receiver, with errors in plain words.

</td>
<td valign="top">

**🔒 Privacy built in**<br>
Anonymized copies re-checked for leftovers, pixel-verified lossless RLE archive compression, teaching cases, share packages and offline teaching slides.

</td>
</tr>
</table>

## How the port works

IsiX is about 380,000 lines of Swift and Objective-C built on AppKit, Metal and
Core Data, so it cannot simply be recompiled for other systems. SekhmetX takes a
different route:

- **Logic is ported, file by file.** Window/level rules, VOI LUTs, geometry,
  ROI statistics, colour tables and convolution filters are translated from the
  IsiX sources, keeping their rounding and edge cases. Ported files name the
  IsiX file they follow.
- **IsiX's tests come along.** The expected results in IsiX's test suites are
  translated into Rust tests next to the ported code, so the port is checked
  against the original's own answers.
- **Screens are rebuilt.** The interface is rebuilt with
  [egui](https://github.com/emilk/egui) and the GPU drawing with
  [wgpu](https://wgpu.rs), laid out to match Horos and IsiX.
- **Every IsiX file has a place.** [`PORTING_MAP.md`](PORTING_MAP.md) assigns
  all IsiX files to an area with a decision, a priority and its progress, and
  [`tools/upstream.py`](tools/upstream.py) reports what changed upstream since
  the last review so new IsiX work can be followed.

SekhmetX is not made, sponsored or endorsed by IsiX, the Horos Project, Purview
or Pixmeo. It does not use their names or icons in the application.

## Features

Click a group to open it.

<details>
<summary><b>📚 Library and import</b> &nbsp;·&nbsp; folders, zips, URLs, JPEG XL, Saved Reading Sessions, Lossless RLE, Horos import</summary>

- Opens folders, single DICOM files, `DICOMDIR` media records, `.zip` / ZIP64 archives (streamed, up to 32 GB), and **Open Study from URL** (`Ctrl/Cmd+Shift+U`, auto-rewriting Google Drive & Dropbox share links).
- Imports JPEG/PNG photos as a DICOM series, and exports a study with a DICOMDIR for a CD or USB stick.
- Imports a Horos or OsiriX library folder: its images are opened where they are and its key images marked (Horos's own files are not changed).
- Reads uncompressed, RLE, JPEG (baseline, 12-bit extended and lossless), JPEG 2000, HTJ2K (High-Throughput JPEG 2000), JPEG-LS and JPEG XL (lossless, JPEG recompression and lossy) images; JPEG files with a scan header written wrongly by some modalities are repaired on the fly.
- **Saved Study Reading Sessions ("Reopen where you left off"):** automatically saves and restores your layout, active viewport, series, slice, W/L, invert, colour map, and zoom per study (plus manual Save / Restore from the Study Browser menu).
- **Pixel-Verified Lossless Archive Recompression (DICOM RLE):** right-click any study to recompress uncompressed DICOM files to standard DICOM RLE Lossless (`1.2.840.10008.1.2.5`) and verify every single pixel bit-for-bit before replacing, with a copyable space-saved audit report.
- Damaged or impossibly large images are refused with a message before decoding, instead of crashing the viewer.
- Local SQLite library that opens instantly on later launches; studies grouped
  by patient, with manual linking of the same patient under different name
  spellings.
- Your own albums, smart albums filled by a rule (modality, text, study date, comments), study comments, and watch folders that import new files by themselves.
- Full-window library view (and optional detached multi-monitor Library window with saved multi-monitor window layout memory) with modality albums, Smart Albums (Today, Last 7 Days, Last 30 Days, Recent, Not Opened, Key Images), study status (`Unread / In Progress / Dictated / Finalized / Teaching`), AI status badges (`✦` ready/reviewed, `⚙` running), worklist priority (`STAT / Urgent / Routine`) & deadlines, delete protection (`🔒`), hidden series drawer, prior-studies quick-compare bar, attached external PDFs, additional Library storage folders, a sortable study table with **Patient Age** and native Finder/Explorer multi-selection (Click, `Ctrl/Cmd+Click`, `Shift+Click`, `Ctrl/Cmd+A`, plus 1-click **Compare**), series thumbnails and a study details pane; search by patient, ID, accession, study or series.
- Series are recognised the way a reader thinks of them: a complete thin-slice
  volume is marked **MPR**; the same reconstruction in other planes and the
  separate axial, coronal and sagittal reconstructions made from it are tucked
  inside its card and shown by clicking their MPR-A/C/S and AX/COR/SAG tags. This also works for reconstructions saved as
  plain pictures, matched by acquisition time, kernel (including Canon FC
  codes) and their place in the series list. Non-stack radiographs and scouts show **`RX`**, and dose reports or protocol pages show **`DOC`**.
- MIP series and incompatible kernels (such as lung vs soft-tissue mediastinum, or brain vs bone) are kept apart; dose reports, protocol pages
  and scouts are gathered under a folded "Extras" group.
- Optional compressed `.zip` storage for studies copied into the local library, with crash-safe recovery if an import is interrupted.
- Clearing the library only empties SekhmetX's own list and never touches your
  folders; removing a study can also move its image files to the Recycle Bin /
  Trash, after asking.

</details>

<details>
<summary><b>🖼️ 2D viewing</b> &nbsp;·&nbsp; window/level, presets, mosaic lightbox, mammography 4-view + density mask, bounce cine, PET-CT fusion</summary>

- GPU window/level with optional bilinear smoothing and a CPU fallback.
- Horos window presets (keys `1`–`9`), 31 Horos colour tables and 22 Horos
  convolution filters.
- Corner annotations, orientation letters, rulers, reference lines, and an **`F1` Quick-Start & Keyboard Shortcuts** modal.
- Dial-friendly shortcuts (Ctrl+Shift with arrows and Page Up/Down) for images, window width and level.
- Separate **Precise mouse** sensitivity options for measurements and for zoom.
- Cine playback with a trimmable loop (keep one cardiac cycle of an ultrasound clip), **Bounce (ping-pong) cine (`⇄`)**, and simultaneous **Runs Grid Overview (`Runs`)**; GIF and video export follow the trim. Ultrasound loops are listed one by one in recorded order, several tiles can play different loops at once, and an anatomical M-mode strip can be read along a line drawn on a loop.
- Layouts from 1×1 to 4×4, **GPU In-Viewport Mosaic / Lightbox mode** (`2×2`, `3×3`, `4×4` with page-step wheel scrolling and double-click to enlarge), drag-and-drop of series onto any viewport, colour-coded link groups for zoom, window/level and slice position, and study-rank framing with a **Previous** badge even on a single viewport when viewing an older exam;
  double-click a viewport to enlarge it and again to go back.
- **Mammography / Tomosynthesis 4-view hanging (`RCC / LCC / RMLO / LMLO`)** with chest-wall orientation, ACR BI-RADS `A–D` breast density estimation, and a direct **fibroglandular density mask preview**; **2D Stack Motion Correction** for rigid slice-to-slice alignment.
- Right-click menu with a palette of every mouse and measurement tool.
- Patient age shown beside the date of birth.
- **PET-CT / multi-modality fusion and SUV/SUL:** fusion overlay aligned in 3D patient space across different matrix sizes and fields of view, on axial, coronal, sagittal and turned planes, with opacity slider, six alpha curves and PET colour tables; calibrated `SUVbw`, **PERCIST 1.0 `SUL`** (Janmahasatian / James lean body mass), and glucose-corrected **`SUVglc`** readouts under the cursor and in ROI statistics.
- A DICOM metadata inspector beside the image with inline tag editing.
- **Customizable Mouse Buttons & Hospital PACS Profiles:** 1-click workstation presets (**SekhmetX / Horos**, **Philips IntelliSpace**, **Sectra**, **Carestream / Vue**, and **GE Centricity**), per-button drag assignment (Left, Right, Middle, Side Back/Forward), configurable scroll wheel, and auto-switch back to **Scroll** whenever opening a new study.
- **Smart Hanging Protocols & Per-Modality Rules:** automatically arranges Multi-Phase CT (`Non-Contrast → Arterial → Venous → Delayed`), Brain/Body MR (`T1 / T2 / FLAIR / DWI+ADC / T1+C / SWI`), and Multi-Kernel CT (`Soft Tissue | Lung | Bone`) with linked slices, alongside custom per-modality hanging rules, W/L presets, report templates, and keyboard shortcuts.

</details>

<details>
<summary><b>🧊 MPR and 3D</b> &nbsp;·&nbsp; three-plane MPR, >50 mm smooth MIP, 3D Pick, Angio &amp; 3D Subtraction CTA, curved MPR &amp; stenosis, Cinematic 3D</summary>

- In-place 3D MPR and a three-pane Ax·Cor·Sag view with linked crosshairs, plus **3D Pick (`Shift+Click` on 3D VR / 3D MIP)** to jump MPR crosshairs straight to any clicked 3D surface point.
- Native planes return the original pixels unchanged; when the scanner already
  produced coronal or sagittal series, those are shown instead of a
  reconstruction.
- **Smooth thick-slab MIP, MinIP and Mean beyond 50 mm:** two-stage thickness slider with a marked **50 mm main stop** and extra stops up to full volume thickness, **4-corner Global Shear-Warp (`project-before-interpolate`) + overshoot-safe Keys-cubic peak recovery** across GPU MPR, GPU 3D MIP, CPU MPR, and Curved MPR to eliminate concentric contour rings on curved ribs, clavicle, scapula, and thin vessels (at 5–12× fewer texture fetches), oblique planes with a 3D rotate tool, gantry-tilt support and slice-spacing checks.
- Curved MPR: click along the spine or a vessel and see it straightened, turn
  the cut about the path, inspect perpendicular cross-sections & virtual endoscopy fly-through, measure on it, and run **Vessel Stenosis** analysis (**Carotid** distal NASCET or **Coronary** proximal/distal interpolated reference with calcium & stent-strut exclusion, minimum Feret diameter, outer-wall plaque HU composition bands, live lumen contour overlay, and copyable summary).
- **Automatic CTA & MRA Angio Mode & True 3D Digital Subtraction CTA (Beta):** 1-click toolbar **Angio (Beta)** mode with regional profiles for **CT Brain (Circle of Willis)**, **CT Neck & Carotids**, **CT Abdomen & Pelvis**, **CT General / Runoff**, **MR Brain (TOF / CE-MRA)**, and **MR Neck & Body (CE-MRA)** — automatically removes cortical/trabecular bone on contrast CT or runs **3D Digital Subtraction CTA (`Pre-Contrast − Post-Contrast`)** via 3D rigid registration to erase skull base, spine, ribs, pelvis, and calcifications while preserving contrast arteries; on MRI, strips scalp/subcutaneous fat rinds and isolates vessel trees, switching straight into **3D MIP**, **3D VR Angio**, or **Thick-Slab MPR MIP** with 1-click **Restore Bone / Undo**.
- **Dental CBCT / Panoramic (OPG) Suite:** curved dental-arch panoramic thick-slab projection, perpendicular transaxial cross-section scrubber, Metal Artifact Reduction (MAR), ISO 3950 / FDI tooth numbering (`11–48` & `51–85`), and IAN canal / sinus safety clearance calculator.
- **Unified Local AI Models Manager & Study Mode:** install and run optional offline Python/ONNX model packs on demand — **TotalSegmentator** (117+ organs), **SynthSeg (Brain)** (33 regions + TIV/BPF/VBR/hippocampal asymmetry), **MedSAM2** (Point-ROI prompted 3D segmentation), **autoPET** (PET-CT lesion count & MTV), **BraTS** (RANO 2.0 `ET`/`TC`/`WT` + 3D diameters), and **Custom Local AI Models (ONNX / CLI)** — with automatic GPU acceleration (**NVIDIA CUDA**, **AMD ROCm**, **Intel Arc XPU**, **Apple Metal**, or CPU), 3D Seeded Lesion Volumetry, **Reviewable AI Findings (Confirm / Correct / Discard)**, and standard **DICOM SEG**, **DICOM RTSTRUCT**, NIfTI, and 3D Slicer NRRD import/export.
- **3D-Linked Landmarks (Markups):** right-click any 2D or MPR slice to place persistent named 3D landmarks visible simultaneously across 2D slices, Orthogonal/Oblique MPR, and orbiting 3D Volume Rendering, with one-click Jump across all open viewports.
- Smooth GPU volume rendering (`~0%` idle GPU cache, up to 1,536-step sub-voxel marching, smooth cubic slice interpolation on body CTs, and cortical surface-crossing refinement for stripe-free skull and torso bones) and 3D MIP with Horos & 3D Slicer-inspired clinical presets (**CT Bone**, **CT AAA**, **CT Chest**, **Airways**, **Renal Calculi**, **Dental / Maxillofacial**, and **MR Angio**) and Horos's 29 presets, a Transfer Function **Shift** slider, directional crevice shading, progressive **Cinematic** single-scattering volumetric shadows, a transfer-function editor, clipping with draggable 3D **Crop Box** face handles directly on the volume, scissors with 1-click **Remove Table (Keep Largest Island)** (with undo), undoable 1-click **CT Bone Removal** (planar-margin 3D connected threshold synced across 2D, MPR and 3D), and an orientation cube.
- Side-by-side comparison of studies from different dates:
  - automatic 3D alignment that matches the body outline, so a patient lying
    rolled, or a scan covering a different stretch of the body, still lines up;
  - refined level by level along the body for breathing and posture
    differences, followed smoothly while scrolling and switching planes;
  - the other images turn, centre and zoom to match the viewport the
    comparison started from, at the same physical scale ("= mm");
  - manual alignment when needed: hold `Ctrl`/`Cmd` to move or turn one image
    alone, and lock 3D sync with that offset.

</details>

<details>
<summary><b>📏 Measurements, key images and reports</b> &nbsp;·&nbsp; 23 guided calculators, Dual-Energy CT, Brush masks, Spine stamp, Film Composer &amp; DICOM Print</summary>

- Length, open polygon (length along a path), angle, Cobb angle, arrow with text, oval, rectangle, polygon, pencil, painted **Brush** mask (with erase, morphology filters, merge, polygon conversion, and multi-slice 3D volume & diameters), **Repulsor** contour pusher, **Spine & Rib Auto-Numbering Stamp** (`C2→C7`, `T1→T12`, `L1→S1`, `Rib 1→12`),
  and point, with area, mean, SD, minimum and maximum from the unfiltered
  pixels (also on reconstructed planes); saved per slice. Lengths and open polygons can also span multiple slices in exact 3D patient space.
- Measurements can be moved, reshaped by their handles, **mirrored horizontally (`L ↔ R`)**, **cloned across linked viewports**, copied and pasted across series (keeping physical size and position in millimetres when pixel spacing differs), undone/redone in single steps (including multi-slice batches), and deleted; callouts
  can be dragged aside, hidden globally, or shown only for the selected ROI. Live ratio between two lengths.
- Each image says what its measurements rest on: values measured at the
  detector of a radiograph (typically 5–15% larger than the structure) are
  marked `†`, and a pixel spacing with no stated calibration `?`.
  Optionally (off by default), radiograph lengths are corrected by the image's stated magnification factor, marked `≈`.
- A magnifier beside the pointer while a measurement is placed or a handle
  dragged (hold `Alt` to preview it), showing the pixels four times larger with
  a pixel grid; it can be turned off in Settings.
- Measurements and key images can be saved into the study as DICOM documents
  (a TID 1500 measurement report and a key-image document), so they travel
  with it to a PACS or another viewer, and read back from such reports.
- ROI histogram and line profile.
- Calibration of an image without pixel spacing from a length of known size (with **5F / 6F / 7F / 8F catheter** and **25 / 100 mm** quick presets), and automatic ultrasound region calibration (`SequenceOfUltrasoundRegions`).
- Structured Report (DICOM SR) and GSPS presentation state viewer inside the viewport, with one-click copy and apply-to-viewports.
- Key images: mark with `K` (the image is kept as shown, measurements
  included), filter a series to its key images, compose multi-page `1×1`–`3×4` dark-film or white-paper sheets in the **Film Sheet Composer** (with direct **DICOM Basic Grayscale & Color Print SCU** output), and export a case report: an
  HTML page with the images, their measurement values and a findings box, ready
  to print or save as PDF, anonymized.
- **23 Guided Clinical Measurements** (ROI menu → **Guided Measurements…**) with reference ranges, **Copy Summary**, direct visual map previews, and one-click **Insert into Report**: **Dual-Energy / Spectral CT (Beta)** (VMI `40–190 keV`, VNC, quantitative Iodine map `mg/mL`, Uric Acid vs. Calcium differentiation), **MRPI & MRPI 2.0**, **Evans Index & Callosal Angle**, **L3 Body Composition**, **MR Liver Fat (PDFF) & Iron ($R_2^*$ / LIC)**, **CT Emphysema** (whole-lung & per-lobe LAA-950% / Perc15), **Genant** vertebral fracture grading, **Aortic diameters**, **Cervical lymph-node levels I–VII**, **Nasopharynx A/N ratio**, **Lesion Follow-Up, VDT & RECIST 1.1**, **PET Tumour Burden** (FDG / PSMA / DOTA MTV, TLG, `SUL`, `SUVglc` & 1-cm³ SUVpeak), **Breast MRI DCE Kinetics, 6-Colour Map & Landmarks**, **Nuclear Medicine Scintigraphy** (Renogram, Tc-99m Gastric Emptying, HIDA GBEF, DMSA, Thyroid RAIU, Parathyroid MIBI, Salivary Gland & ANT/POST Geometric Mean image synthesis), **MR Diffusion / IVIM, DTI (`FA/MD/DEC-FA`), DSC Perfusion (`rCBV` colour map) & Extended Tofts DCE-MRI**, **Ellipsoid Volume & CTR**, **Orthopaedics (LLD / HKA / Böhler)**, **Per-Vessel Coronary Calcium (`CAC-DRS`)**, **Cath-Lab QCA**, **Prostate PI-RADS v2.1**, **Pulmonary Nodule Workup (Fleischner 2017 / ACR Lung-RADS v2022)**, **Couinaud Liver Segments (I–VIII + LI-RADS)**, and **Dental CBCT / Panoramic (OPG) Suite**.
- **Report editor:** write a report from built-in starter templates, all **434 bundled RSNA RadReport structured templates** (radreport.org, across 16 languages with search by title, specialty, or ID), or your own templates — with study details filled in, key images added, reviewable AI findings, and collapsible **ACR BI-RADS · LI-RADS · TI-RADS** structured scoring pickers — then save as **PDF**, **DICOM Encapsulated PDF (`.dcm`)** carrying the study's UID for PACS, or copy text. Word (`.docx`), RTF and text files can be imported as your own templates; your templates are listed first.
- **4-level viewport overlays:** cycle or jump between **Full**, **Minimal**, **Anonymized (no PHI)** (hides patient identity while keeping scan parameters for tumour boards and teaching), and **Off** from the toolbar, View menu, or viewport right-click menu.

</details>

<details>
<summary><b>🔒 Export, sharing and privacy</b> &nbsp;·&nbsp; teaching slides, film sheets, lossless RLE compression, anonymization, share packages</summary>

- **Interactive Teaching Slides (.html):** export a single slice, a chosen slice range (e.g. just one organ), or a full series — optionally with Coronal & Sagittal MPR tabs — into one self-contained, offline HTML5 slide viewer with no patient details (it warns when text may be burned into the images) with live Window/Level, presets, scroll, cine, zoom, and invert.
- PNG export of an image or a whole series, and animated GIF and MP4/AVI video export.
- 16-bit and derived DICOM image export of any 2D slice or MPR plane, keeping radiograph detector calibration and lossy compression history, marking changed or reformatted views as derived, and dropping overlays or shutters that no longer match the pixels.
- 3D surface export (`.stl`, `.3mf`, `.obj`, `.ply`, and smooth-normal binary glTF 2.0 `.glb`; all triangles or a half,
  quarter or tenth of them for smaller files).
- A study copy for CD/USB with a DICOMDIR.
- A share package (folder or zip) with the key images and a page that opens on
  any phone or computer.
- Anonymized DICOM export: private tags removed, identifiers scrubbed, UIDs
  remapped consistently; text outside ultrasound image areas blanked, and a
  warning for other burned-in text. Saved per-scanner templates blank other
  burned-in text (rectangles drawn once over it).
- Teaching cases: a de-identified copy with the case's name and reference,
  dates shifted by the case's own offset (ages and intervals kept) and
  repeatable UIDs, with a register kept only in the library.
- Each anonymized copy is then read back and checked against the originals:
  any name, ID, institution or station word, original UID or date left
  anywhere is listed, and can be blanked and checked again before the copy is
  kept.
- `Ctrl+C` / `Cmd+C` copies the active viewport to the clipboard without
  patient details.

</details>

<details>
<summary><b>🌐 PACS and DICOMweb</b> &nbsp;·&nbsp; auto prior prefetch, DICOM TLS, DICOM Print, Guided Modality Receive, search, retryable send, RIS links</summary>

- **DICOMweb & WADO:** QIDO-RS study search, WADO-RS retrieve and open (with DICOM payload verification and credential hygiene), STOW-RS send, and **Open Study from URL** (`Ctrl/Cmd+Shift+U`).
- **Automatic Prior-Study Prefetch:** automatically queries configured PACS / DICOMweb servers for the active patient's prior studies, surfacing 1-click download chips in the Library Priors bar (or downloading automatically in the background).
- **Classic PACS (DIMSE & DICOM TLS):** echo, study and series search, retrieve by C-GET or
  C-MOVE (with duplicate-retrieve protection and persistent retrieve manifests), retryable C-STORE send with conversion (`No retry`, `5×`, `1 h`, `12 h`), modality worklist, **DICOM Basic Grayscale & Color Print SCU + Print SCP**, and storage commitment — over both plain TCP and encrypted **DICOM TLS** (with fail-closed peer verification and custom hospital CA PEM support).
- Network and TLS certificate problems explained in plain words.
- Autorouting rules that forward incoming studies together with earlier ones,
  with retries.
- A built-in receiver (plain or TLS) with a **Guided Direct Modality Receive** LAN setup card (auto-detected IP, AE Title & Port) that can also answer other machines' searches and
  retrieves of the library, with an allowed-devices list.
- **RIS deep links (`sekhmetx://`, `horos://`, `osirix://`):** launch directly into matching studies or series from a hospital RIS, with query/credential redaction.
- Automatic searches that fetch new studies every few minutes.

</details>

<details>
<summary><b>🤖 AI tools</b> &nbsp;·&nbsp; Unified Local AI Models Manager, Reviewable AI Findings &amp; MCP server</summary>

- **Unified Local AI Models Manager (Offline On-Demand Packs):** install only the local Python/ONNX model packs you want — **TotalSegmentator** (117+ organs), **SynthSeg** (33 brain regions + TIV/BPF/VBR/hippocampal asymmetry), **MedSAM2** (Point-ROI 3D segmentation), **autoPET** (PET-CT lesion count & MTV), **BraTS** (RANO 2.0 `ET`/`TC`/`WT` + 3D diameters), and **Custom Local AI Models (ONNX / CLI)**. Every pack runs completely offline once installed and can be removed anytime to reclaim disk space.
- **Reviewable AI Findings & Library AI Badges (`✦` / `⚙`):** Confirm (`✓`), Correct (`✎`), or Discard (`✕`) each AI finding before inserting confirmed findings into your report, with live status badges in the Study Browser.
- **AI Agent DICOM Toolkit / MCP Server (`sekhmetx --mcp`):** stdio JSON-RPC 2.0 Model Context Protocol server exposing `list_studies`, `render_slice`, `dicom_metadata`, `pacs_echo`, and `anonymize_study` for AI assistants.

</details>

<details>
<summary><b>⚙️ Application</b> &nbsp;·&nbsp; 11 languages, themes, updater, crash reports</summary>

- Interface in English and Spanish, plus Portuguese, French, German, Russian,
  Chinese, Japanese, Hindi, Bengali and Indonesian (machine-translated, beta;
  corrections from native speakers welcome); sleek flat dark carbon-slate, OLED (pure black), light or system
  theme with `1 px` hairline dividers and custom accent colour.
- In-app updater that checks GitHub Releases and verifies the download's
  SHA-256 before installing.
- Opt-in crash reports that you review before anything is sent.

</details>

---

## Download

Download the latest build from
[**Releases**](https://github.com/CosmicTaco22/SekhmetX/releases/latest):

| System | File |
|---|---|
| Windows, x86-64 | `sekhmetx-vX.Y.Z-windows-x86_64-setup.exe` (installer) or `.zip` |
| Windows on ARM | `sekhmetx-vX.Y.Z-windows-arm64-setup.exe` (installer) or `.zip` |
| macOS, Apple Silicon | `sekhmetx-vX.Y.Z-macos-arm64-app.zip` (app) or `.tar.gz` |
| Linux, x86-64 | `sekhmetx-vX.Y.Z-linux-x86_64.tar.gz` |

Each release has a `SHA256SUMS` file. The Windows installer needs no
administrator rights and keeps your library when uninstalling; the `.zip` needs
no installing at all. Builds are not commercially code-signed (macOS `.app`
bundles are ad-hoc signed), so on first launch Windows SmartScreen may say
"Windows protected your PC" (click **More info**, then **Run anyway**) and on
macOS you may need **System Settings → Privacy & Security → Open Anyway** (or
run `xattr -cr /Applications/SekhmetX.app && codesign --force --deep --sign - /Applications/SekhmetX.app`
in Terminal). A graphics card with Direct3D 12, Metal or Vulkan is used when present.

On Windows, SekhmetX uses Vulkan on NVIDIA and AMD graphics and Direct3D 12
elsewhere. If a start ever fails, it switches that PC to the next, more
compatible system by itself (Vulkan, then Direct3D 12, then OpenGL); to choose
yourself, set the environment variable `WGPU_BACKEND` to `vulkan`, `dx12` or
`gl`.

### Package managers (Homebrew, Winget, Chocolatey)

On **macOS (Apple Silicon)** via Homebrew:

```bash
brew tap CosmicTaco22/sekhmetx
brew trust --cask CosmicTaco22/sekhmetx/sekhmetx
brew install --cask --force sekhmetx
```

Release workflows also generate ready-to-publish packages for **Winget** (Windows x64 & ARM64) and **Chocolatey** (Windows x64) — see [`docs/PACKAGING.md`](docs/PACKAGING.md) for details and one-time publishing setup.

### Arch Linux and derivatives

On Arch Linux, Manjaro, EndeavourOS and other Arch-based systems, SekhmetX can
be installed from the AUR package
[`sekhmetx-bin`](https://aur.archlinux.org/packages/sekhmetx-bin), which
repackages the official Linux release archive (checked against its SHA-256)
and adds a desktop entry and icon:

```bash
yay -S sekhmetx-bin      # or paru -S sekhmetx-bin, or any other AUR helper
```

The package is community-maintained. Update it through your package manager
rather than the in-app updater, so pacman keeps track of the installed files.
For the fastest 3D, also install `vulkan-icd-loader` (without it SekhmetX
uses OpenGL).

### Coming from Horos or IsiX

Open your study folders, files or `.zip` exports with **Open**, or drop them on
the window; they are added to the library and open instantly afterwards. A
Horos or OsiriX library folder can also be imported: its images are read where
they are, with its key images, comments and albums, and Horos's own files are
not changed.

---

## Mouse and keyboard

| Action | Control |
|---|---|
| Previous / next image | Mouse wheel, `↑` `↓` `←` `→`, or the slice slider |
| Jump 10 images / first / last | `Page Up` / `Page Down`, `Home` / `End` |
| Previous / next series (or resize Brush / Repulsor) | `[` / `]` |
| Axial / coronal / sagittal | `A` / `C` / `S` (uses the scanner's own series when available) |
| Window / level, zoom | `W`, `Z`; right drag zooms, middle drag pans |
| 3D rotate (oblique MPR) | `O`, then drag; `Shift` + drag to roll |
| Change one linked viewport only (scroll, zoom, pan, window, rotate) | Hold `Ctrl` (`Cmd` on Mac) while doing it; with **Cut** linked, the new offset stays linked when you let go |
| Make the other viewports match this one | Switch a link (**Cut**, **WL/WW**, **Zoom**) on while working in this viewport |
| Window presets | `1`–`9`, `0` for the default |
| Invert | `I` |
| Measurements & masks | `L`/`M` length · `E` oval · `B` rectangle · `G` polygon (`Enter` closes) · `F` pencil · `T` point · `Y` arrow; angle, Cobb angle, **Brush** (`Alt` erases), **Repulsor**, and **Bone Removal** from the ROI menu or right-click palette |
| Copy / paste ROIs across series | `Ctrl+Shift+C` / `Ctrl+Shift+V` (preserves physical size in mm across different pixel spacings) |
| Undo / redo ROI edits | `Ctrl+Z` / `Ctrl+Y` (or `Ctrl+Shift+Z`) |
| Curved MPR | `U`, click along the structure, `Enter` or double-click to straighten |
| 3D scissors | `X` in a 3D view, then draw a loop; Undo and Restore in the Scissors menu |
| Delete selected (or last) measurement | `Delete` / `Backspace` |
| Mark / unmark key image | `K` |
| Cine | `P` or `Space` |
| Flip | `H` / `V` |
| Reset view | `R`, or double-click in a single viewport |
| Enlarge a viewport / back to the layout | Double-click it (with more than one viewport) |
| Copy image without patient details | `Ctrl+C` / `Cmd+C` |

---

## Build from source

You need stable [Rust](https://rustup.rs), a C/C++ compiler and CMake (for
OpenJPEG and CharLS). On Windows, install the Visual Studio C++ Build Tools.
On Linux, install the GTK 3, xkbcommon, Wayland, Vulkan/GL and D-Bus
development packages (see [`.github/workflows/ci.yml`](.github/workflows/ci.yml)
for the exact list).

```bash
git clone https://github.com/CosmicTaco22/SekhmetX.git
cd SekhmetX
cargo test --release
cargo build --release
```

The program is `target/release/sekhmetx` (`sekhmetx.exe` on Windows).
`cargo build --release --no-default-features` drops JPEG-LS support and the
CMake requirement.

### Command-line helpers

```bash
sekhmetx FOLDER_OR_ZIP                       # open the viewer
sekhmetx --list FOLDER_OR_ZIP                # list studies and series
sekhmetx --check FOLDER_OR_ZIP               # decode every image, report failures
sekhmetx --render FOLDER OUT.png [SERIES] [IMAGE] [WIDTH LEVEL]
sekhmetx --roi FOLDER_OR_FILE [SERIES IMAGE] (ellipse|rect|length) X1 Y1 X2 Y2
sekhmetx --mcp                               # run the AI agent DICOM MCP server on stdio
```

`--roi` prints the same statistics as the viewer, for comparing measurements
against Horos or IsiX.

---

## Screenshots

<table>
<tr>
<td width="50%"><img src="docs/screenshots/compare.png" alt="Two dates compared side by side"></td>
<td width="50%"><img src="docs/screenshots/library.png" alt="Library view"></td>
</tr>
<tr>
<td align="center"><sub>Two dates compared, the later one turned upright automatically</sub></td>
<td align="center"><sub>The library: albums, study table, series thumbnails</sub></td>
</tr>
</table>

Screenshots use a synthetic test phantom, not patient data.

---

## Project documents

| File | What it is |
|---|---|
| [`PORTING_MAP.md`](PORTING_MAP.md) | Every IsiX file, its area, decision and progress |
| [`DEVIATIONS.md`](DEVIATIONS.md) | Where SekhmetX knowingly differs from IsiX, and why |
| [`CHANGELOG.md`](CHANGELOG.md) | Release history |
| [`BUGS.md`](BUGS.md) | Known issues |
| [`HANDOFF.md`](HANDOFF.md) | Project history and decisions, for contributors |

---

## License and credits

SekhmetX is free software under the **GNU Lesser General Public License,
version 3 or later** ([`LICENSE`](LICENSE), which supplements the GNU GPL v3 in
[`COPYING`](COPYING)). Parts of it are derived from IsiX, which is distributed
under the LGPL v3, and through it from Horos and OsiriX. SekhmetX is
distributed **without any warranty**; see the licence for details.

Credit for the work SekhmetX ports and draws inspiration from belongs to:

- **Thales Matheus M Santos ([@ThalesMMS](https://github.com/ThalesMMS))**,
  author and maintainer of [IsiX DICOM Viewer](https://github.com/ThalesMMS/IsiX-DICOM-Viewer-macOS)
  and open-source medical imaging projects (`dicom-slides`,
  `TotalSegmentator-OsiriX-Horos-Plugin`, `dicom-skill`, and
  `dicom-viewer-mcp-app`) that inspired SekhmetX's interactive HTML slides,
  Study Mode workflow, and MCP server; the built-in report templates and the
  Word/RTF import are adapted from his `Radiology-Templates` and
  `reports-to-llm` (MIT);
- the **Horos Project** and **Nimble Co LLC d/b/a Purview** ([Horos](https://github.com/horosproject/horos));
- the **OsiriX team** (OsiriX, from which Horos derives);
- **Yves Starreveld**, whose Horos work IsiX incorporates;
- the **3D Slicer** community ([3D Slicer](https://www.slicer.org) / [Slicer/Slicer](https://github.com/Slicer/Slicer), BSD-style licence), whose Volume Rendering Transfer Function Shift, clinical presets, Keep Largest Island sculpting, 3D seeded lesion volumetry (*Grow from Seeds*), 3D Markups, and NRRD labelmap interoperability inspired SekhmetX's 3D clinical toolkit;
- **TotalSegmentator** ([wasserth/TotalSegmentator](https://github.com/wasserth/TotalSegmentator)) for multi-organ CT/MR segmentation models used by Study Mode's optional external Python integration;
- **The Ruthos contributors** ([Ruthos](https://github.com/Ruthos/Ruthos64), a Horos-like DICOM viewer in Rust, LGPL-3.0-only), whose 12-bit JPEG decoding, decode checks, measurement magnifier, scale-basis labels, Horos library import, loop trimming, DICOM measurement reports, Horos 3D presets, 3MF/OBJ/PLY export, photo import, DICOMDIR export, ultrasound masking, anatomical M-mode, the ultrasound timeline and watch folders SekhmetX ports (see [`NOTICE`](NOTICE));
- **lcd1232** for maintaining the Arch Linux [`sekhmetx-bin`](https://aur.archlinux.org/packages/sekhmetx-bin) AUR package;
- and everyone else credited in the IsiX, Horos, and 3D Slicer repositories.

SekhmetX also builds on open-source libraries, each under its own licence:
[dicom-rs](https://github.com/Enet4/dicom-rs) (MIT / Apache-2.0),
[egui / eframe](https://github.com/emilk/egui) and [wgpu](https://github.com/gfx-rs/wgpu)
(MIT / Apache-2.0), [OpenJPEG](https://www.openjpeg.org) (BSD-2-Clause),
[CharLS](https://github.com/team-charls/charls) (BSD-3-Clause) and
[SQLite](https://sqlite.org) (public domain), among others listed in
[`Cargo.lock`](Cargo.lock). See [`NOTICE`](NOTICE) for the full attribution.

OsiriX, Horos and IsiX are names of their respective owners and are used here
only to describe where SekhmetX's design and code come from.

<div align="center"><sub>Made by a radiologist, for people who read images.</sub></div>
