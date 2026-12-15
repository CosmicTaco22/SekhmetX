# Ruthos review, 10 Dec 2026

Source: https://github.com/Ruthos/Ruthos64 at `2f9aaa5` (0.1.16-alpha), LGPL-3.0-only,
"The Ruthos contributors". Same stack as SekhmetX (egui/eframe 0.37, wgpu,
dicom-rs 0.10), about 83,000 lines in a Cargo workspace. A Horos-like viewer
for veterinary practice, research and teaching, Windows first.

Licence: Ruthos is LGPL-3.0-only, SekhmetX LGPL-3.0-or-later. Ported files say
`SPDX-License-Identifier: LGPL-3.0-only` (or name the Ruthos source in a
comment) and are listed in `NOTICE`.

## Ported in 0.9.17

| Ruthos | SekhmetX | What |
|---|---|---|
| `crates/ruthos-dicom/src/jpeg.rs`, `pixels.rs` (`decode_jpeg_frame`) | `src/jpeg_turbo.rs`, fallback in `src/frame.rs` | 12-bit JPEG Extended and repaired sequential scan headers through libjpeg-turbo 3 (feature `jpeg12`, default). Tests ported, plus `jpeg_12bit_extended_decodes`. |
| `crates/ruthos-ui/src/loupe.rs` | `draw_loupe`, `loupe_placement` in `src/app/viewport.rs` | Measurement magnifier (4x, pixel grid, Alt to preview, Settings switch). Placement test ported. Fixed 4x / 160 pt; Ruthos also offers 2-8x and three sizes. |

## Ported in 0.9.18

| Ruthos | SekhmetX | What |
|---|---|---|
| `crates/ruthos-dicom/src/guard.rs` | `src/decode_guard.rs`, called first in `load_frame` | Size, layout, length and codec-header checks before decoding. Tests ported. Accepts over-long native data, any bits allocated, and JPEG precision below Bits Stored (Ruthos refuses these), so no image that opened before is refused; fixed limits. |
| `crates/ruthos-dicom/src/scale.rs` (`SpacingBasis`) | `src/scale_basis.rs`, `Frame::scale_basis`, `effective_scale_basis` | Basis of the spacing SekhmetX uses, mark on callout values, corner line. Values not changed (no magnification correction); see `DEVIATIONS.md`. |

## Ported in 0.9.19

| Ruthos | SekhmetX | What |
|---|---|---|
| `crates/ruthos-core/src/horos.rs` | `src/horos_import.rs`, `import_horos_library` in `src/app/mod.rs` | Locate a Horos/OsiriX library, read a copy of `Database.sql`, resolve image files, mark key images (frame from `ZFRAMEID`). Comments, status and albums are counted only: SekhmetX has no place for them yet. Smart-album predicate conversion not ported. |
| Open polygon tool (`crates/ruthos-ui/src/roi.rs`) | `Tool::OpenPolygon`, `Measure::OpenPolygon` | Length along a path. "Angle between two lines" and "text" were not added: Cobb angle and arrow-with-text already cover them. |

## Ported in 0.9.20

| Ruthos | SekhmetX | What |
|---|---|---|
| `crates/ruthos-core/src/trim.rs` (`LoopTrim`) | `src/loop_trim.rs`, `loop_trims` table, Cine group buttons | Trim per series UID: cine wraps inside it, GIF/video export use it. Buttons instead of `[`/`]` (those switch series in SekhmetX, as in Horos). Trimmed DICOM copy not ported. |

## Ported in 0.9.21

| Ruthos | SekhmetX | What |
|---|---|---|
| `crates/ruthos-dicom/src/sr.rs` (writing), `crates/ruthos-core/src/structured.rs` (`build`, `outline`) | `src/sr_write.rs`, `src/app/sr_export.rs` | TID 1500 measurement report (lengths, path lengths, angles, Cobb, areas, with SCOORD outlines) and TID 2010 KOS, written into the study folder. `decimal` keeps whole numbers plain (Ruthos writes 3 as 3.000000e0). Reading reports back and the private "as drawn" item are not ported. |

## Ported in 0.9.22

| Ruthos | SekhmetX | What |
|---|---|---|
| `crates/ruthos-dicom/src/vr_presets.rs` | `src/imaging/horos_vr_presets.rs`, preset menu | The 29 Horos presets, converted once from their `.plist` files into a Rust table (no plist reader at run time); classic presets use SekhmetX's Horos colour tables. Loaded into the curve editor's stops over the window the points span. End values hold beyond the points (Horos fades advanced presets to clear at the volume's range). Tests ported. |
| `crates/ruthos-segment/src/mesh_io.rs` | `src/imaging/mesh_io.rs` | OBJ, binary PLY and 3MF writers, after merging shared corners of SekhmetX's triangle list. Ruthos's decimation and smoothing are not ported. |

## Not ported yet (for the owner to choose)

Most useful for a radiologist first:

1. Magnification correction of radiograph lengths (Ruthos rule 5): would
   change values from Horos's; for the owner to decide.
2. Horos/OsiriX comments, study status and albums: the import (0.9.19)
   counts them, but SekhmetX needs study comments and user albums first.
3. Reading DICOM measurement reports back into editable measurements
   (writing them is done in 0.9.21).
4. **Ultrasound loops** (trimming done in 0.9.20): a timeline
   of stills and loops, colour-flow badge, one loop per tile, anatomical M-mode
   (`ruthos-core/src/mmode.rs`).
5. **More ROI tools**: brush, repulsor (open polygon done in 0.9.19) (`ruthos-ui/src/roi.rs`).
6. **Share on CD/USB**: DICOMDIR writer and a package with a viewer page
   (`ruthos-dicom/src/dicomdir.rs`, `ruthos-core/src/package.rs`).
7. **Teaching anonymiser** with pixel masking of burned-in text and an
   independent verification pass (`ruthos-dicom/src/deid/`, `teaching.rs`).
8. **3D**: segments as DICOM SEG, mesh decimation (`ruthos-segment`); the
   presets and OBJ/PLY/3MF export are done (0.9.22).
9. Photos (JPEG/PNG) imported as DICOM; catalogue a drive; watch folders.
10. PACS extras (C-GET, worklist, storage commitment, routing): waits for the
    owner's PACS plan.
11. Surface Dial / ASUS Dial support (Windows hardware).

Not wanted: veterinary calculations (VHS, Teichholz), the guided-review relay.
