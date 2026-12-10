# CONTINUE: owner's batch of 10 Dec 2026

Owner approved, in this order:

1. **Report editor**: DONE in 0.9.14 (committed on the work branch, not yet
   on master). Still to come: the owner's own templates (neutralize them, list
   them first).
2. **HTJ2K decoding**: DONE in 0.9.15 (already decoded by OpenJPEG 2.5.3; test added).
3. **Translation project**: the 10 most-spoken languages. About 400 inline
   `if es {…}` sites; plan a lookup keyed by the English text with per-language
   tables, English fallback. egui has no complex text shaping, so Arabic, Hindi,
   Bengali and Urdu need checking before promising them; Chinese, Japanese,
   Korean need system fonts loaded at runtime.
4. **Ruthos** (github.com/Ruthos/Ruthos64, LGPL-3.0, Rust Horos-like viewer for
   Windows): list what it has that SekhmetX lacks (colour Doppler loops, …),
   port with credit.

Later, by the owner's choice: TotalSegmentator without Python (explain ONNX to
the owner), PACS ideas from rusty-dicom-node, plugin template, OsiriX-Backup and
dcmtag2table ideas. Dictation (AZIG Speak) waits for its author to add a
licence.

Last released: v0.9.13 (10 Dec 2026). 0.9.14 (report editor) is on branch
`claude/fervent-johnson-ekq5ps`: 189 tests, clippy (Linux, tests, Windows) and
build green. 0.9.15 (HTJ2K) also on the branch. Next: translations.
