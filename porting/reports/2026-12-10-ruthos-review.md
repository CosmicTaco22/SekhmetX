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

## Ported in 0.9.23

| Ruthos | SekhmetX | What |
|---|---|---|
| `crates/ruthos-dicom/src/sc.rs` | `src/photo_import.rs`, `src/app/photo_view.rs` | JPEG/PNG to Secondary Capture (EXIF orientation, greyscale detection), without the veterinary fields; a form prefilled from the open study. Worklist lookup not ported. |
| `crates/ruthos-dicom/src/dicomdir.rs` (writing) | `src/dicomdir_write.rs` | DICOMDIR bytes with record offsets; `export_study` copies a study into `DICOM/PT000001/ST000001/SE…/IM…`. SekhmetX keeps its dicom-rs reader. The share package (viewer page, renamed app copy) is not ported. |
| `crates/ruthos-dicom/src/deid/mask.rs` | `src/deid_mask.rs`, `crate::export::anonymize_dicom_file` | Ultrasound: keep only the image regions, blank the rest, write uncompressed, BurnedInAnnotation NO. Device templates, review screen and verification pass not ported. |

## Ported in 0.9.24

| Ruthos | SekhmetX | What |
|---|---|---|
| `crates/ruthos-dicom/src/amm.rs` | `src/amm.rs`, `src/app/amm_view.rs` | Anatomical M-mode along a length or open polygon; frame time from Frame Time / Frame Time Vector / Cine Rate; strip saved as a US image with an M-mode region. The "blend between frames" option is not ported. |
| Echo timeline (`viewer.rs`) | `crate::dicom_index` series key | US multi-frame files each get their own series entry, sorted by instance number; stills stay together. |
| A loop per tile (`viewer.rs`) | cine tick in `src/app/mod.rs` | Other visible tiles showing a US loop advance with the active one. |

## Ported in 0.9.25

| Ruthos | SekhmetX | What |
|---|---|---|
| `crates/ruthos-core/src/horos.rs` (comments, albums, `album_join_table`) | `src/horos_import.rs`, `finish_horos_import` | Comments where SekhmetX has none; ordinary albums with their studies. Smart-album rules (`convert_predicate`) and study status not ported. |
| Albums and comments (`db.rs`) | `albums`, `album_studies`, `study_comments` tables; library sidebar and row menu | Own design on SekhmetX's library. |
| `crates/ruthos-core/src/watch.rs` | `src/app/watch.rs` | A look every 30 s while the library is shown, files changed since the last look. |

## Ported in 0.9.26

| Ruthos | SekhmetX | What |
|---|---|---|
| `sr.rs` (reading), `structured.rs` (`from_outline`) | `crate::sr_write::read_outlines`, `load_measurements_from_reports` | Outlines back into measurements; documents found beside the images (`documents_beside`), also sent to PACS and put on DICOMDIR exports. |
| `thumbs.rs` (`shows_colour_flow`), `widgets.rs` (`doppler_badge`) | `src/imaging/colour_flow.rs` | CF badge on thumbnails. |
| Dial actions (`docs/dial.md`) | `handle_dial_keys` | The keyboard side: images, window width, level. The native Windows RadialController hookup is not ported; dial software maps to these keys. |

## Ported in 0.9.27

| Ruthos | SekhmetX | What |
|---|---|---|
| `horos.rs` (`convert_predicate`, `split_and`, `split_operator`, `quoted`, `date_variable`) | `src/smart_album.rs`, `finish_horos_import` | Horos smart-album rules become SekhmetX smart albums (modality, name, ID, description, accession, study date, comments). Rules on date added/opened, OR, NOT and other fields are counted, not converted. |
| Smart albums (`db.rs`) | `rule` column on `albums`; gear button in MY ALBUMS; "Edit rule…" | Own window: modality, text, study date (today/7/30/365 days), only with a comment. |

## Ported in 0.9.28

| Ruthos | SekhmetX | What |
|---|---|---|
| `ruthos-dicom/src/deid/verify.rs` (`collect_context`, `token_hit`, `verify_file`, `check_dataset`, tests) | `src/deid_verify.rs`, `crate::export::anonymize_series` | Every anonymized copy read back and checked; no allowlist check (SekhmetX removes a list of attributes); UIDs/dates/private checked only when the export replaced or removed them. |
| `ruthos-ui/src/anonymize.rs` (findings list, "Blank this attribute", "Verify again") | `src/app/anon_review.rs` | Review window: blank and check again, keep, delete. No written reason to accept a word. |

## Ported in 0.9.29

| Ruthos | SekhmetX | What |
|---|---|---|
| `ruthos-segment/src/decimate.rs` (`Quadric`, `Mesh::decimate`, `Detail`, tests) | `src/imaging/decimate.rs`, `write_mesh`, Export 3D Surface submenu | Quadric edge collapse on SekhmetX's own iso-surface; Ruthos's tests run on a ball from `extract_isosurface_triangles`. |

## Ported in 0.9.30

| Ruthos | SekhmetX | What |
|---|---|---|
| `ruthos-core/src/package.rs` (`folder_name`, `escape`, `link`, `read_me`, `free_name`, `write_folder`, `write_zip`, tests) | `src/share_package.rs`, `src/app/share.rs`, Export → Share Study | DICOMDIR copy (`dicomdir_write::export_study`), key-image snapshots, the page, folder or zip. Not ported: the program in the package (needs a portable mode), the notes file (SR reports go instead), the owner-name option. |

## Ported in 0.9.31

| Ruthos | SekhmetX | What |
|---|---|---|
| `deid/mask.rs` (`MaskPlan::Combined`, `MaskTemplate`, tests), `teaching.rs` (`load_templates`, `save_template`, `find_template`) | `src/deid_mask.rs`, `anonymize_dicom_file`, `src/app/anon_review.rs` (save/remove) | Templates from Rectangle ROIs; applied with the ultrasound regions. Ruthos's per-series classification and review step are not ported. |

## Ported in 0.9.32

| Ruthos | SekhmetX | What |
|---|---|---|
| `ruthos-dicom/src/scale.rs` row 5 (`MagnificationEstimated`, test `row_5_magnification_estimate`) | `crate::scale_basis::magnification_corrected`, `crate::frame` | Behind a setting, off by default (owner, 15 Dec). |

## Ported in 0.9.33

| Ruthos | SekhmetX | What |
|---|---|---|
| `deid/dates.rs` (`DateShift`, tests), `deid/uid.rs` (`derive_uid`, tests incl. the fixed HMAC vector), `teaching.rs` (register, `random_offset_days`, `valid_label`), `deid/verify.rs` (`is_expected_shift`, test) | `src/teaching.rs`, `src/app/teaching_view.rs`, `crate::export::TeachingCopy`, `crate::deid_verify` | Teaching copies through SekhmetX's anonymizer. Not ported: sidecar with measurements, export log, answer-key option, animal names. |

## Ported in 0.9.34

| Ruthos | SekhmetX | What |
|---|---|---|
| `ruthos-net/src/dimse.rs`, `error.rs`, `scu.rs`, `workflow.rs`, parts of `scp.rs`; `tests/pacs.rs`, `tests/workflow.rs` | `src/net/rnet/`, `src/net/pacs_ops.rs`, PACS window | Client on dicom-ul; explanations translated and naming SekhmetX. Not yet: Ruthos's listener (with its commitment-later test) and its DICOMweb client; the two `scu` tests that need pydicom's JPEG 2000 sample. |

## Not ported yet (for the owner to choose)

2. Study status from Horos (SekhmetX has no study status).
3. **More ROI tools**: brush and repulsor need painted (mask) ROIs, which
   SekhmetX does not have yet (`ruthos-ui/src/roi.rs`). Open polygon done (0.9.19).
4. Putting the viewer program itself in a share package (Ruthos ships its
   unchanged program with an ini file that opens the package): SekhmetX would
   need a portable mode first. The package itself is done (0.9.30).
5. Teaching copies: the sidecar carrying measurements and the export log.
   Date shifting and the case register (0.9.33), ultrasound masking (0.9.23),
   the verification pass (0.9.28) and device templates (0.9.31) are done.
6. **3D**: segments as DICOM SEG (`ruthos-segment`; SekhmetX has no
   segments to save yet). Presets and OBJ/PLY/3MF export (0.9.22) and mesh
   decimation (0.9.29) are done.
7. PACS: Ruthos's listener (allow list, commitment reports arriving
   later) and DICOMweb client. The client side is done (0.9.34).
8. The native Windows RadialController hookup for dials (the keys are done).

Done since this list was first written: reading measurement reports back and
the colour-flow badge (0.9.26), smart albums (0.9.27). "Catalogue a drive" is
covered by indexing folders in place.

Not wanted: veterinary calculations (VHS, Teichholz, LV M-mode), the guided-review relay.
