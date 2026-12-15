# CONTINUE: owner's batch of 10–15 Dec 2026

Done on the work branch `claude/fervent-johnson-ekq5ps` (not on master, not
released; v0.9.18 is the last release): 0.9.19 Horos import, open polygon;
0.9.20 loop trim; 0.9.21 DICOM SR/KOS; 0.9.22 Horos VR presets, 3MF/OBJ/PLY;
0.9.23 photos as DICOM, DICOMDIR export, US text masking; 0.9.24 anatomical
M-mode, US timeline, loop per tile, library fix; 0.9.25 albums, comments,
watch folders; 0.9.26 reports read back, CF badge, dial keys; 0.9.27 smart
albums; 0.9.28 check of anonymized copies; 0.9.29 mesh decimation; 0.9.30 share package; 0.9.31 scanner blanking templates; 0.9.32 magnification correction (setting, off); 0.9.33 teaching cases. 261 tests, clippy (Linux, tests, Windows), build and cargo audit
green at 0.9.33.

## Waiting on the owner

- Push 0.9.19–0.9.33 to master and release?
- Their own report templates;
  ONNX explanation; PACS plan.

## Next (owner, 10 Dec)

1. Port IsiX StenosisMeasurement (replace the temporary estimate).
2. IsiX sync (bug-first workflow in `AGENTS.md`).

## Ruthos items left (see `porting/reports/2026-12-10-ruthos-review.md`)

Brush and repulsor ROIs and DICOM SEG (both need painted/mask ROIs, which
SekhmetX lacks), the viewer program inside a share package (needs a portable
mode; the owner said the app already runs portably, so dropped).
(Smart albums, reading SR back, colour-flow badge and dial keys are done;
"catalogue a drive" is covered by indexing folders in place.)
