# CONTINUE: owner's batch of 10 Dec 2026

Done: report editor (0.9.14), HTJ2K (0.9.15), translations (0.9.16), Ruthos
pieces: 12-bit JPEG and magnifier (0.9.17), decode guard and scale basis
(0.9.18), Horos library import, open polygon and translated corner text
(0.9.19), loop trimming (0.9.20). Released: v0.9.18 (10 Dec). 0.9.19 and
0.9.20 are only on the work branch
`claude/fervent-johnson-ekq5ps` (not on master, not released): 208 tests, clippy (Linux,
tests, Windows) and build green, cargo audit clean.

## Next (owner, 10 Dec: "I'll do 1 and 3 tomorrow")

1. **Port IsiX StenosisMeasurement** to replace the temporary estimate in the
   curved MPR (`DEVIATIONS.md`, "Vessel stenosis"), with IsiX's tests.
2. **IsiX sync**: the bug-first workflow in `AGENTS.md` (BUGS.md, `upstream.py
   fetch/report isix`, port fixes, report, mark-reviewed, coverage --strict).

## Left from item 4 ("smaller items") of the same request

- Ultrasound loop tools from Ruthos (timeline, one loop per tile, anatomical
  M-mode); trimming done in 0.9.20.
- Measurements and key images saved into the study as DICOM SR / KOS.
- See `porting/reports/2026-12-10-ruthos-review.md` for the full list.

## Waiting on the owner

- Their own report templates (neutralize, list first).
- Whether radiograph lengths should be corrected for magnification (Ruthos
  rule 5); now only marked `†`.
- ONNX explanation for TotalSegmentator without Python.

Later, by the owner's choice: PACS ideas from rusty-dicom-node, plugin
template, OsiriX-Backup and dcmtag2table ideas. Dictation (AZIG Speak) waits
for its author to add a licence.
