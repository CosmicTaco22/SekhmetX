# SekhmetX Bug & Error Log

This file tracks known bugs, user-reported issues, and runtime errors.
Per `AGENTS.md`, before updating SekhmetX or fixing any bug:
1. Check this log (`BUGS.md`) for open or recurring issues.
2. Check `.upstream/isix` (`git log` / `python3 tools/upstream.py report isix`) to see if IsiX (`ThalesMMS/IsiX-DICOM-Viewer-macOS`) encountered and fixed the same or a similar issue.
3. Port/adapt the fix, add a regression test, mark the item `[x]` here, and release.

## Resolved
- [x] **Multi-GB leg CT comparison blocked Sagittal/Coronal switching** (`v0.9.12`): dividing `keep_radius` across multiple open studies and all `mpr_group` siblings shrank the retained slice cache to 256–384 slices, evicting slices of long stacks before `Volume3D` finished assembling; now assembles one priority volume at a time without mid-assembly eviction, frees `f32` frames immediately after `Volume3D` builds, and queues/handles `A` / `C` / `S` switches cleanly during loading or from partial siblings.
- [x] **Linked MPR slice jump when changing axial level, returning coronal to axial, and scrolling** (`v0.9.11`): switching a linked coronal/sagittal viewport back to axial now snaps to the linked peer's anatomical LPS level without propagating a cross-axis `delta_mm`, and `set_viewport_slice` uses `vol.voxel_to_lps` on native-aligned planes and reverses fraction when `dot3 < 0`, matching `sync_slice_index_from_mpr_plane`.
- [x] **Soft-tissue mediastinum reconstructions grouped under lung volume** (`v0.9.11`): `find_reconstructions` now rejects `"lung"` ↔ `"soft"` kernel pairings while preserving bone/soft spine pairings.
- [x] **Windows: app closes at start on Intel graphics** (`v0.9.6`, GitHub issue #1): the Intel Vulkan driver (`igvk64.dll`) crashed while the window was created. Vulkan only on NVIDIA/AMD; a start that never reaches its first frame switches the PC to Direct3D 12 for good; a visible message if graphics cannot start. Workaround for older versions: set `WGPU_BACKEND=dx12`.
- [x] **Same crash in 0.9.6** (`v0.9.7`): the Vulkan driver was still loaded (Vulkan used to identify the card, and wgpu also starting Vulkan beside Direct3D 12). Card identified through Direct3D 12, only one graphics system started, fallback Vulkan → Direct3D 12 → OpenGL. Confirmed by the owner's Windows 10 PC (Intel UHD Graphics 750): Windows' crash record named `igvk64.dll` with 0.9.6 on Direct3D 12.
- [x] **Comparison opened at different sizes and positions** (`v0.5.30`): "= mm" zoom was matched before the turned image was redrawn at its new size, and a turned image was centred on the middle of its own scan. Zoom now matches after the redraw; the matching anatomy is centred.
- [x] **Reconstructions filed under the wrong volume** (`v0.5.34`–`v0.5.36`): coronal spine reconstructions saved as Secondary Capture (no position or orientation) showed as "2D", and same-named lumbar ones went under the thoracic volume. Now filed by their block of neighbouring series and their acquisition time, plane inferred from the block; Canon FC kernel codes and Canon dose pages recognised.
- [x] **Two-date alignment off by a few millimetres or degrees** (`v0.5.26`–`v0.5.27`): one rigid fit for the whole body could not match breathing, twist and pelvic tilt; body-outline alignment plus per-level refinement added.
- [x] **Rotation sync between two studies could not be made to work** (`v0.5.24`): with automatic 3D alignment failing (patient rolled, partial overlap), rotating either image copied its orientation onto the other and a later background alignment replaced a manual lock. Rotation now follows as a relative change, `Ctrl`/`Cmd`+drag turns one image alone, and manual locks are kept.
- [x] **In-app Auto-Update** (`v0.2.2`–`v0.2.3`): Checks GitHub Releases (`CosmicTaco22/SekhmetX`), streams downloads to disk, verifies `SHA256SUMS` before `self_replace`, exposes startup-check toggle, and notes unsigned builds.
- [x] **3D loses detail / lung dots in MPR** (`v0.2.3`): Native-plane MPR (`SlabMode::Thin`) now returns exact bit-identical source slice voxels; oblique MPR samples only the viewport's own volume by default, with sibling blending moved behind an explicit off-by-default `Blend Siblings` toggle that disables ROI stats while active.
- [x] **Double `"HU HU"` in status bar & plane badge overlapping orientation letter** (`v0.2.3`): Removed duplicate `"HU"` suffix in `cursor_info` and shifted the `AXIAL`/`CORONAL`/`SAGITTAL` badge below the top orientation letter.
- [x] **686-image Angio stack missing 3D MPR & jumping slices** (`v0.2.1`): Fixed dynamic background queue radius (`max_focus_len.max(512)`), native normal alignment with `vol.slice_dir`, and `disable_viewport_mpr` slice mapping.
- [x] **3D axial resampling blur (`547×547` vs `512×512`)** (`v0.2.1`): Locked `reslice_plane` to exact native `width × height` and in-plane spacing when aligned with the native acquisition plane.
- [x] **Study Browser AX/COR/SAG grouping & MIP contamination** (`v0.2.0`–`v0.2.1`): Separated MIP vs non-MIP stacks and grouped multi-plane reconstructions into inline Horos-style blocks.

## Open / Backlog
- [ ] **UI alignment with IsiX / Horos** (`v0.3.0`): Continue refining toolbar, study browser, and viewport chrome to match IsiX/Horos.
