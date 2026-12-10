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

## Not ported yet (for the owner to choose)

Most useful for a radiologist first:

1. Magnification correction of radiograph lengths (Ruthos rule 5): would
   change values from Horos's; for the owner to decide.
3. **Horos/OsiriX library import** (`ruthos-core/src/horos.rs`,
   `ruthos-ui/src/horos_import.rs`): albums, smart albums, comments, status
   and key images from a Horos database.
4. **Measurements saved into the study** as DICOM SR (TID 1500) and key images
   as KOS (`ruthos-dicom/src/sr.rs`, `ruthos-core/src/structured.rs`), so
   they travel to PACS and other viewers.
5. **Ultrasound loops**: loop trimming (`ruthos-core/src/trim.rs`), a timeline
   of stills and loops, colour-flow badge, one loop per tile, anatomical M-mode
   (`ruthos-core/src/mmode.rs`).
6. **More ROI tools**: open polygon, text, angle between two lines, brush,
   repulsor (`ruthos-ui/src/roi.rs`).
7. **Share on CD/USB**: DICOMDIR writer and a package with a viewer page
   (`ruthos-dicom/src/dicomdir.rs`, `ruthos-core/src/package.rs`).
8. **Teaching anonymiser** with pixel masking of burned-in text and an
   independent verification pass (`ruthos-dicom/src/deid/`, `teaching.rs`).
9. **3D**: Horos's 29 volume-rendering presets (`vr_presets.rs`), segments as
   DICOM SEG, mesh export OBJ/PLY/3MF with decimation (`ruthos-segment`).
10. Photos (JPEG/PNG) imported as DICOM; catalogue a drive; watch folders.
11. PACS extras (C-GET, worklist, storage commitment, routing): waits for the
    owner's PACS plan.
12. Surface Dial / ASUS Dial support (Windows hardware).

Not wanted: veterinary calculations (VHS, Teichholz), the guided-review relay.
