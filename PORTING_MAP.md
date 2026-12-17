# Porting map: IsiX / Horos → RDicom

Generated from `porting/map.toml` by `python3 tools/upstream.py render-map isix`. Edit the TOML, not this file.

Sizes counted on IsiX [`a62f0a30`](https://github.com/ThalesMMS/IsiX-DICOM-Viewer-macOS/commit/a62f0a30e16b) (2026-12-14): 6398 files, all assigned to an area.

**Decisions:** *Port* = translate the logic to Rust, with its tests. *Rebuild* = recreate the screen or behaviour to match Horos. *Replace* = use an existing Rust library. *Reuse* = copy the data files. *Skip* = not planned.

## Size by priority

| Priority | Areas | Source files | Lines of IsiX code |
|---|---|---|---|
| P1 · daily core | 8 | 1,295 | 273,312 |
| P2 · next | 8 | 620 | 130,780 |
| P3 · later | 5 | 269 | 83,600 |
| P4 · maybe | 1 | 22 | 5,609 |
| Not ported | 8 | 2,651 | 565,953 |

Lines count all IsiX code in the area, including headers and tests; Rust versions are usually shorter, and *Replace* areas mostly use existing libraries.

## P1 · daily core

| Area | Decision | RDicom | Source files / lines | In RDicom | Rust crates | Notes |
|---|---|---|---|---|---|---|
| **Colour tables, 3D presets, DICOM dictionaries**<br>`data-assets` | Reuse data | started | 69 data files | src/imaging/clut.rs, src/imaging/clut_tables.rs | plist | All 31 Horos 2D colour lookup tables (26 .plist CLUTs + 5 procedural tables) ported and wired into GPU/CPU pipelines. 3D presets still to port. |
| **DICOM files: parsing, datasets, character sets, transfer syntaxes, DICOMDIR, codecs**<br>`dicom-core` | Replace with crate | started | 118 / 23,212 | src/dicom_index.rs, src/frame.rs, src/decode_guard.rs | dicom-object, dicom-pixeldata (jxl-oxide, OpenJPEG, CharLS), dicom-dictionary-std | dicom-rs covers most of this, including JPEG XL (1.2.840.10008.1.2.4.110-.112) and HTJ2K (1.2.840.10008.1.2.4.201-.203) transfer syntaxes with codestream/container signature guards in src/decode_guard.rs. Port IsiX's import rules and edge-case fixes on top. |
| **Geometry: vectors, planes, patient coordinates, Bezier paths**<br>`geometry` | Port | started | 38 / 6,621 | src/geometry/ (vector3, line3, plane3, transform3d, bezier, orientation, image_plane) | — | Ported IsiXGeometry (Vector3, Line3, Plane3, AffineTransform3D, PlanarGeometry, PackedVectors, BezierCore) and IsiXImaging geometry (ImagePlaneGeometry, ImagePlaneCoordinates incl. first-pixel-centre alignment, PlaneGeometry, LineGeometry, ViewTransform, ViewportState, OrientationLetters, MprPlaneRules, MprPlaneAlignment) with unit tests. |
| **Pixel pipeline: frame loading, rescale, window/level, VOI LUT, overlays, image maths**<br>`imaging` | Port | started | 117 / 21,710 | src/imaging/ (window, voi_lut, defaults, photometry, clut, clut_tables, convolution, radiograph_spacing), src/frame.rs, src/loader.rs | — | Ported with IsiX's tests: requested/full window, linear and colour windowing, VOI LUT tables, default-window order, MONOCHROME1, ColorLookupTable, ColourTableState, ColourTableBook, 31 factory CLUTs, ImageConvolution, SeriesConvolution, ConvolutionKernelBook, 22 factory 2D convolution presets, RadiographSpacing calibration rules, and series mini-thumbnails. |
| **2D viewer: viewport, tools, scrolling, cine, annotations, layouts, sync, toolbar**<br>`viewer-2d` | Rebuild | started | 388 / 83,474 | src/app/ (mod, viewport, overlays, modals, mpr_sync), src/study_marks.rs, src/gpu_view.rs, src/navigation.rs, src/imaging/drag.rs, src/imaging/presets.rs | egui, wgpu | Multi-series visual square-grid tiling picker (1x1..4x4), SliceSynchronizer (3D position, slice location, relative) + cross-study 6-DOF 3D rigid sync, ReferenceLines (3D scout/cut lines), OrientationLetters (A/P/R/L/S/I), GPU/CPU CLUTs, 22 Horos convolution filters, rotation/flip, calibrated scale bar, scrubber bar, Horos presets, separate precise-mouse settings for measurements and zoom, ROI label visibility controls (hide all / selected only), and previous-study lone-window colour framing + Previous badge (`src/study_marks.rs`). |
| **ROIs and measurements: length, angle, ellipse, polygon, brush, statistics, ROI manager**<br>`roi-measurements` | Port | started | 207 / 47,359 | src/roi/ (geometry, statistics, raster, patient_space, association, undo, brush, mod), src/app/ (mod, viewport, overlays, sr_export) | — | Ported IsiXROI (ROIPlanarGeometry incl. spacing translation, ROIBoundingBox, ROIDragConstraint, ROISpline, ROIPixelStatistics, ROIValueStatistics, CalciumScoring, ROILengthRatio, ROIRasterConversion, ROIScanline, ROIPolygonClip, ROIPolygonFill, ROIMasks, ROIPatientPositionRevision, ROIImagePlane, ROIPlaneCrossing, ROIPatientSpaceLength, ROIPatientSpacePath, ROIAssociation spacing-aware paste rules, ROIUndoQueuePolicy with atomic multi-slice batch undo/redo, ROIBrushMask, BrushROIOperations, ROIRepulsor, ROIMaskVolume, and ROIFromMask), SQLite ROI persistence (`rois` table), `--roi` CLI comparison mode, cross-slice 3D Length & Open Polygon, painted Brush ROIs with morphology/3D volume/diameters, Repulsor, and interactive planar ROIs. |
| **Local database and import: indexing, folders, archives, incoming, storage**<br>`database-import` | Port | started | 307 / 63,392 | src/dicom_index.rs, src/db.rs, src/db_rules.rs | rusqlite, zip | SQLite WAL v2 database with schema migrations, persistent managed library (`SekhmetX/Studies/<uid>/`) with Ask/Always/Never ZIP copy policy, disk usage reporting, missing-file flagging (`⚠ [files missing]`), Clear/Remove study, temporary non-destructive .zip archive extraction, dominant anatomical plane classification (AX/COR/SAG/OBL), acquisition-time auto-grouping of multi-plane reconstructions, and IsiX 6.1.5 database rules (`src/db_rules.rs`: `StudyOpening`, `RecentStudies`, `CopiedFilesJournal` crash-safe recovery, and `SamePatientStudies`). |
| **Study browser: study list, series thumbnails, previews, albums, search, comparison**<br>`browser` | Rebuild | started | 120 / 27,544 | src/app/browser.rs, src/dicom_index.rs, src/db_rules.rs, src/study_marks.rs | — | Horos-style study browser and full-window Library view with search filter bar, modality pills (All/CT/MR/US/DX/PT), Recent toggle pill and Smart Albums (Today, Last 7 Days, Last 30 Days, Recent, Not Opened, Key Images), unread accent dot with manual Mark as Opened/Not Opened, live rendered 38x38 DICOM series mini-thumbnails, auto-detected MPR acquisition groups (AX/COR/SAG), and quick multi-series comparison tiling buttons. |

## P2 · next

| Area | Decision | RDicom | Source files / lines | In RDicom | Rust crates | Notes |
|---|---|---|---|---|---|---|
| **PACS networking: echo, query/retrieve, send, listener, TLS, worklist**<br>`network-pacs` | Port | done | 224 / 46,699 | src/net/mod.rs, src/net/dimse.rs, src/net/rnet/ (from Ruthos, with sync-tls), src/net/tls.rs, src/net/send_queue.rs, src/net/retrieve.rs, src/net/ris.rs, src/net/pacs_ops.rs, src/net/routing.rs, src/net/routing_app.rs, src/net/query_window.rs, src/net/qr_scp.rs, src/net/auto_query.rs, src/net/rnet/scp.rs, src/app/modals.rs, src/app/routing_view.rs | dicom-ul 0.10 (sync-tls + rustls/ring: C-ECHO, C-FIND, C-GET, C-MOVE, C-STORE, MWL, storage commitment, SCP receiver) |  |
| **DICOMweb and WADO (QIDO/WADO/STOW, OAuth)**<br>`dicomweb` | Port | done | 18 / 6,623 | src/net/mod.rs, src/net/dicomweb.rs, src/net/wado_rules.rs, src/app/modals.rs | ureq, base64 |  |
| **MPR: orthogonal and oblique reslicing, thick slab MIP/MinIP**<br>`mpr` | Rebuild | started | 75 / 20,147 | src/volume.rs, src/geometry/image_plane.rs, src/app/viewport.rs, src/app/mpr_sync.rs | wgpu, rayon | In-place single-viewport 3D MPR (Axial/Coronal/Sagittal/Oblique 3D trackball rotation), first-pixel-centre grid alignment (MprPlaneRules, MprPlaneAlignment), hybrid multi-series (AX/COR/SAG) tri-planar resolution fusion, and Thick-Slab MIP/MinIP/Mean ray-marched projections. |
| **PET-CT fusion and SUV**<br>`fusion-pet` | Port | started | 20 / 6,194 | src/imaging/suv.rs, src/imaging/fusion.rs, src/frame.rs, src/app/viewport.rs, src/ui/toolbar.rs | — | Ported SUVParameters, SUVComputation, PETSUVConversion, PETWindowing, SUVWindowScaling, FusionBlend, FusionComparison, PETBlendingTable, and ViewTransform.alphaTable with unit tests; wired SUV cursor/ROI readouts and LPS-aligned 2D PET-CT fusion overlay + toolbar popover. |
| **Presentation states (GSPS), key images, structured reports**<br>`annotations-sr` | Port | started | 9 / 1,671 | src/imaging/sr.rs, src/db.rs (key_images), src/app/mod.rs (case report) | — | Key images + HTML case report export done; SR ContentSequence tree parser and GSPS PR reader groundwork added in src/imaging/sr.rs. |
| **Anonymization and export (DICOM, images, movies)**<br>`anonymize-export` | Port | started | 48 / 10,983 | src/export.rs, src/secondary_capture.rs, src/ui/toolbar.rs, src/app/mod.rs | — | PNG/GIF/video export, 16-bit & derived DICOM export (SecondaryCaptureExport: radiograph detector calibration preservation/rescaling, DERIVED\SECONDARY ImageType, lossy compression history preservation, stale shutter/overlay/collimator/slice-geometry removal), and DICOM de-identification. |
| **Preferences, presets, shortcuts**<br>`preferences` | Rebuild | started | 125 / 21,330 | src/settings.rs, src/app/modals.rs, src/imaging/presets.rs | — | Typed SQLite AppSettings (`src/settings.rs`) covering window presets, shortcuts, language, radiograph calibration, precise mouse (measurement & zoom), ROI label visibility, previous-study lone-window colour/badge, and study-opening/recent-studies persistence. |
| **App shell: startup, menus, activity/progress, logging, updates, keychain**<br>`app-shell` | Rebuild | started | 101 / 17,133 | src/main.rs | — |  |

## P3 · later

| Area | Decision | RDicom | Source files / lines | In RDicom | Rust crates | Notes |
|---|---|---|---|---|---|---|
| **3D: volume rendering, MIP/VR, surface rendering, 3D presets**<br>`volume-3d` | Rebuild | started | 137 / 40,873 | src/gpu_view.rs, src/imaging/cinematic.rs, src/app/viewport.rs (3D VR + crop-box handles + progressive cinematic), src/imaging/vr_presets.rs, src/imaging/stl.rs, src/sculpt.rs | wgpu | IsiX renders 3D with VTK and Metal. Rebuilt as a wgpu ray caster with Horos/3D Slicer presets, progressive single-scattering Cinematic volumetric shadows (`CinematicSequence`, up to 64 samples), interactive 3D crop-box wireframe and 6 draggable face handles (`Crop Box` toggle), sculpt scissors with undo, and orientation cube. |
| **Curved MPR (CPR) and straightened views**<br>`cpr` | Rebuild | started | 48 / 21,480 | src/imaging/cpr.rs, src/imaging/stenosis.rs (IsiX StenosisMeasurement + StenosisPlaque + StenosisSummary), src/app/cpr_view.rs | — | Straightened Curved MPR with thick-slab projections, saved paths, perpendicular cross-sections, virtual endoscopy, and ported IsiX 6.1.5 `StenosisMeasurement` + `StenosisPlaque` (calcium & stent-strut exclusion, Carotid NASCET / Coronary proximal-distal interpolated reference, plaque HU bands, lumen contour overlay, and copyable summary). |
| **Segmentation, registration, subtraction, SEG objects**<br>`segmentation-registration` | Port | started | 53 / 12,562 | src/imaging/dicom_seg.rs (IsiX MaskSegmentationExchange + DicomSEG), src/imaging/bone_removal.rs, src/roi/brush.rs (MorphologyKernel), src/imaging/totalseg.rs, src/volume.rs (RigidTransform3D), src/app/mod.rs, src/app/modals.rs | — | Automatic 6-DOF 3D rigid registration (foreground centroid + multi-scale Normalized Cross-Correlation), manual 3D lock, TotalSegmentator AI anatomy segmentation, IsiX 6.1.5 undoable planar-margin 3D CT Bone Removal (`CTBoneRemoval`, `MorphologyKernel`), and IsiX DICOM SEG reading & writing (`MaskCIELab`, `MaskSliceMatcher`, `MaskSegmentLayering`, `MaskLabelMapAssembly`, BINARY/FRACTIONAL/LABELMAP reader & BINARY writer). |
| **MR maps: T1/T2 fitting, synthetic DWI, b-value split**<br>`advanced-mr` | Port | started | 11 / 2,819 | src/imaging/mr_maps.rs | — | Ported IsiX BValueSplit and T2FitMapping echo grouping, plus log-linear T2 (ms) and mono-exponential ADC fitting with unit tests. |
| **Reports (Word/Pages/RTF templates linked to studies)**<br>`reports` | Rebuild | started | 20 / 5,866 | src/app/mod.rs (report_html), src/settings.rs (report_template) | — | Decide later: may be replaced by your own dictation workflow. |

## P4 · maybe

| Area | Decision | RDicom | Source files / lines | In RDicom | Rust crates | Notes |
|---|---|---|---|---|---|---|
| **Virtual endoscopy and fly-through**<br>`endoscopy-flythru` | Rebuild | started | 22 / 5,609 | src/imaging/endoscopy.rs, src/app/cpr_view.rs | — | Perspective surface ray-caster with Phong headlight shading flying along Curved MPR centerlines, with adjustable HU threshold and unit test. |

## Not ported

| Area | Decision | RDicom | Source files / lines | In RDicom | Rust crates | Notes |
|---|---|---|---|---|---|---|
| **Build system, docs, scripts, test harnesses, release tooling**<br>`meta` | Not app code | done | 1854 / 418,400 | — | — |  |
| **Translations, icons, help pages**<br>`translations-icons` | Not app code | done | 921 data files | — | — | Icons are Horos artwork: draw our own. Spanish UI text can be added later. |
| **Bundled third-party code (OpenSSL, libarchive, VTK/ITK helpers, codecs)**<br>`third-party` | Replace with crate | done | 11 / 3,048 | — | rustls, zip/tar, dicom-pixeldata (OpenJPEG, CharLS) |  |
| **Swift/Objective-C bridges and adapters**<br>`glue` | Skip | done | 194 / 39,487 | — | — | Glue between IsiX's old and new code. Rust needs none of it, but read it to find which module does the real work. |
| **Cocoa widgets and helpers (Nitrogen, custom cells, NS categories)**<br>`ui-toolkit` | Replace with crate | done | 294 / 37,242 | — | egui | Generic AppKit building blocks. Replaced by egui widgets; only copy their look where Horos users would notice. |
| **OsiriX/Horos plugin system**<br>`plugins` | Skip | not started | 164 / 29,079 | — | — | Plugins are Objective-C bundles and cannot load in a Rust app. |
| **Web portal, HTTP/XML-RPC servers, shared databases, Bonjour sharing**<br>`web-sharing` | Skip | not started | 90 / 27,160 | — | — |  |
| **DICOM printing, CD/DVD burning, e-mail, Photos, iCloud**<br>`print-burn-mail` | Skip | not started | 44 / 11,537 | — | — |  |

## Upstreams tracked

| Upstream | Branch | Reviewed up to | Reviewed on |
|---|---|---|---|
| IsiX (https://github.com/ThalesMMS/IsiX-DICOM-Viewer-macOS) | `horos` | [`a62f0a30`](https://github.com/ThalesMMS/IsiX-DICOM-Viewer-macOS/commit/a62f0a30e16b) | 2026-12-15 |
