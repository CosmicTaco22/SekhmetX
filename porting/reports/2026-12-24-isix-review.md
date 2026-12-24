# IsiX upstream review — 2026-12-24

Reviewed upstream branch `horos` from [`a62f0a30`](https://github.com/ThalesMMS/IsiX-DICOM-Viewer-macOS/commit/a62f0a30e16b) to [`c8f06a8d`](https://github.com/ThalesMMS/IsiX-DICOM-Viewer-macOS/commit/c8f06a8d2479) (1 commit, 2026-12-16).

## Summary of upstream commit `c8f06a8d`

1. **4D progressive retrieve phase preservation (`DatabaseRefreshPlan.movieOrder`, `ProgressiveRetrieveState.swift`)**
   - **Ported:** Translated `DatabaseRefreshPlan.movieOrder` with both of its unit tests (`late_or_partial_movie_update_keeps_current_movie`, `movie_growth_preserves_phase_identity_and_appends_new_times`) into `src/net/retrieve.rs`.
2. **macOS AppKit shutdown draining & thumbnail scroll bounds (`OrderlyQuit.swift`, `BrowserQuitAgreement.swift`, `SeriesListLayout.swift`)**
   - **Not applicable:** AppKit/CoreData-specific NSCollectionView/NSApplication termination lifecycle; SekhmetX uses egui scroll areas and SQLite WAL with background worker cancellation.
3. **Bundled Swift/Objective-C plugin notices & Plugin SDK export (`Plugins/BuiltIn/*`, `tools/export-isix-plugin-kit.py`)**
   - **Skipped:** Plugin area is out of scope for SekhmetX.
