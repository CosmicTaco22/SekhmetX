# CONTINUE: owner's batch of 10 Dec 2026

Owner approved, in this order:

1. **Report editor**: DONE in 0.9.14 (committed on the work branch, not yet
   on master). Still to come: the owner's own templates (neutralize them, list
   them first).
2. **HTJ2K decoding**: DONE in 0.9.15 (already decoded by OpenJPEG 2.5.3; test added).
3. **Translation project** (IN PROGRESS, uncommitted until it builds green):
   - Done: `src/i18n.rs` has 11 languages (`Lang::ALL`), a global current
     language (`set_current`/`current`), `l(en, es)` / `lf(en, es, &[(name, &val)])`
     lookups, tables `assets/i18n/<code>.tsv` (English<TAB>translation);
     ~400 inline `if es`/`match lang` sites converted to `crate::i18n::l/lf`;
     language picker (`language_picker` in modals.rs, Settings + first run);
     `tools/i18n.py status|missing|keys|stale`. Fonts: eframe's system-font
     fallback already draws CJK/Devanagari/Bengali (no code needed). Arabic and
     Urdu left out: egui has no right-to-left layout yet.
   - Tables: pt fr de ru zh ja done (644/644). Still to write: hi bn id.
     Method: `python3 tools/i18n.py keys > keys.tsv`, write numbered
     `N|translation` lines in the scratchpad, build with the zip script
     (checks count, placeholders, \n), or write the TSV directly.
   - Then: screenshot under Xvfb in pt, version 0.9.16, CHANGELOG/README/HANDOFF,
     AGENTS rule update (new text: Spanish beside English with `l()`; other
     languages via tables, run `tools/i18n.py missing <code>`).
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
