# IsiX review, 15 Dec 2026

From `80e66801` (8 Dec) to `a62f0a30` (14 Dec), 5 commits (IsiX 6.1.5),
about 16,000 lines in many areas. 53 new files were assigned to areas in
`porting/map.toml` (coverage passes). Nothing was ported in this review; the
items below are for the owner to choose.

## Corrections in areas SekhmetX has (check first)

1. **Radiograph calibration** (`4ee74f85`): calibrated spacing is used as is
   for unpositioned projection radiographs, magnification only when deriving
   from detector spacing; detector calibration kept in 16-bit export.
   SekhmetX's optional correction (0.9.32) already applies only to detector
   spacing; the export side is unchecked.
2. **Image grid alignment** (`4ee74f85`): DICOM picture positioning from the
   centre of the first pixel; reconstructed planes, reference lines, brush
   placement and capture aligned with their grids. Worth checking SekhmetX's
   MPR export and reference lines for a half-pixel offset.
3. **Cross-slice measurements** keep the clicked patient-space positions
   through editing and saving (`4ee74f85`).
4. **ROIs copied between series with different spacing** keep physical size
   and position for images in patient space (`4ee74f85`).
5. **Derived images** (secondary capture) marked as derived, lossy history
   kept, overlays/shutters that no longer apply dropped (`4ee74f85`).
6. ROI overlays redrawn safely after batch removal; a plugin ROI batch
   undone as one edit (`a62f0a30`, mostly AppKit-specific).

## New features

- Automatic CT structure segmentation with a brush, using locally run
  models downloaded on demand; whole-structure volume and 3D diameters on
  the images and in the ROI Manager (`84d2e8c1`). Needs painted (mask)
  ROIs, the same prerequisite as the brush and repulsor tools, and a model
  runtime (the ONNX question).
- Undoable bone removal on planar CT (`84d2e8c1`).
- Progressive cinematic volume rendering (`4ee74f85`).
- JPEG XL transfer syntaxes (`4ee74f85`): would need a JPEG XL codec in
  dicom-rs or a bundled decoder.
- Separate precision (mouse sensitivity) for measurements and zoom; ROI
  label visibility control; volume crop handles easier to grab; previous-
  study colour on lone windows.
- Plugin catalog, plugin access to MPR planes, plugin toolbar commands,
  bundled AnySeg (`61d02aff`, `4ee74f85`, `a62f0a30`): SekhmetX has no
  plugin system yet (the owner's plugin plan comes last).
- Database: copied-files journal, related/same-patient studies, recent
  studies, study opening rules (`61d02aff`, with tests).

## Suggested order

Corrections 1-4 first (with IsiX's tests), then the precision and ROI label
options, then segmentation together with mask ROIs when the owner starts the
brush tools.
