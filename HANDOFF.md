# Handoff: where the project stands (v0.9.15, 10 Dec 2026)

Written for whoever continues this, human or agent. It records what exists,
the owner's standing rules, what was verified, what is unfinished, and what
comes next. Read this first, then `CONTINUE.md` if it exists.

## The owner and the goal

The owner is a radiologist, not a programmer: explain results in plain
language. He reads on a Windows PC (RTX 5080) and a Mac, and his colleagues who
test the app are native Spanish speakers. He considers the Horos/OsiriX
interface the best there is and wants the same look, behaviour and shortcuts in
a native viewer that runs on Windows, macOS and Linux.

SekhmetX (formerly "RDicom Viewer"; the crate and binary are `sekhmetx`) is a
Rust rebuild that uses IsiX (github.com/ThalesMMS/IsiX-DICOM-Viewer-macOS, the
modern Horos fork) as the reference. Logic is ported file by file with IsiX's
tests; screens are rebuilt with egui + wgpu. Licence LGPL-3.0-or-later. Not a
medical device. Do not use the IsiX/Horos/OsiriX names or icons in the app.

## Standing rules from the owner

These were set over the course of the project and are not all in `AGENTS.md`.

**Versions and releases**
- Every new build bumps the last number (`0.9.8` → `0.9.9` → `0.9.10` → …).
  **Do NOT bump to `1.0.0`** until the owner explicitly approves both the UI and
  overall stability — stay on `0.9.x` (even up to `0.9.100` if needed).
- A milestone bumps the middle number only with owner sign-off. Released versions
  always have three parts.
- `build.rs` appends a fourth number (commits since the last tag) for internal
  builds only; `release.yml` refuses to publish a four-part version.
- A release is published by pushing a `v*` tag; pushing to `master` only runs
  CI. The owner says when *not* to publish. Ask before tagging if unsure.
- Commit each version separately. v0.4.1–v0.4.10 were built locally and
  committed together as v0.5.0, so they exist only as `CHANGELOG.md` entries;
  the owner wanted a per-version log.
- Before pushing, check that the previous GitHub Actions run passed.

**Every change**
- Any new or changed UI text gets its Spanish translation immediately (other languages: `tools/i18n.py missing <code>`)
  (`src/i18n.rs`; a test checks EN/ES parity).
- Update `README.md` Key Features on every push so it describes what exists
  now, without version numbers. Update `CHANGELOG.md` and `BUGS.md` too.
- Verify with `cargo clippy --release -- -D warnings`, `cargo test --release`
  and `cargo build --release` before reporting a build as ready.
- Check `git status` and the staged diff before every commit: no transcripts,
  test files, patient data or credentials on GitHub. Conversation transcripts
  are private and are listed in `.gitignore`.
- On Windows, write source files as UTF-8. Editing through PowerShell's default
  encoding twice corrupted symbols (`·`, `×`, `…`, `🔍`, `●`) into garbage.

**Behaviour the owner has decided**
- Never lose image detail. Native-plane MPR must return the source voxels
  unchanged, and Ax/Cor/Sag switch to the native sibling series when one exists.
- Nothing links between viewports unless the user turns it on. Compare asks
  which viewports to use, and WL/WW linking is an opt-in checkbox.
- MPR grouping must not mix reconstructions: MIP stays apart from source
  stacks, and different kernels (brain vs bone) stay apart.
- The app opens on the Scroll tool; `A` / `C` / `S` switch planes; 3D MPR turns
  on automatically for MPR-capable series and is always available with a
  warning for series that are not.
- `sekhmetx.db` lives only in the app's local data folder and is read first at
  startup. Folder scans happen once (first run or new folder); after that,
  refresh is manual. No background polling.
- Studies in the browser are grouped by patient and collapsed by default, with
  manual link/unlink for the same patient under different name spellings.
- The web-portal PACS login was removed in v0.5.4 at the owner's request. Do
  not bring it back, and never ship a real institution's name or address in
  the app. The owner plans to re-add portal access later as a plugin: a
  written guide people give their own AI, which records how a portal's search,
  patient list, study list and download buttons work and produces a small
  file SekhmetX reads. Wait for the owner's design before starting it.
- Dark theme is the default.

## What exists (v0.7.0)

- **2D viewer:** scroll, zoom, pan, rotate/flip, invert, cine, Horos window
  presets, 31 CLUTs, 22 convolution filters, GPU window/level with bilinear
  interpolation and a CPU fallback (`RDICOM_CPU=1`).
- **ROIs:** length, angle, Cobb angle, arrow with text, oval, rectangle,
  polygon, pencil, point; area, mean, SD, min, max from unfiltered pixels (also
  on GPU-reconstructed planes); saved per slice in SQLite. Editing by handles
  and centre dot, delete, draggable callouts, live length ratios, calibration
  from a known length, ROI histogram and line profile.
- **Key images:** `K` / ★, stored in the `key_images` table, filter and export
  with an anonymized case summary.
- **Library:** SQLite (WAL, schema v2), full-window Database view, patient
  grouping, search, modality filters, thumbnails, managed study folder, opening
  of folders, files and `.zip` archives (streamed, with size caps).
- **MPR:** native-plane and oblique reslicing on the GPU (16-bit 3D texture),
  thick-slab MIP/MinIP/Mean, 3-pane Ax·Cor·Sag with crosshairs, trackball orbit
  with an anchor point, slice-regularity checks, gantry-tilt support.
- **3D volume rendering:** GPU ray-caster (VR and MIP), five presets, shading
  with ambient/diffuse/specular, histogram and transfer-function editor,
  clip box, background colour, orientation cube.
- **Comparison of two dates** (`src/volume.rs` registration, `src/app/mpr_sync.rs`):
  layouts up to 4×4, colour-coded link groups (zoom, WL, cut), Compare popover.
  Registration runs on a worker thread: a whole-volume search and a
  body-outline method (body mask per axial slice without the table, height
  profiles, roll from the outline, refinement on body voxels), the better one
  kept, then refined per level (8 cm stretches every 3 cm, `fit_local`) for
  breathing, twist and pelvic tilt. The viewport where a link is switched on
  is the master (`link_master`); followers are turned, centred on the matching
  anatomy and zoomed "= mm" to it. `Ctrl`/`Cmd` adjusts one viewport alone and
  relocks. `sekhmetx.log` records each registration ("Body registration",
  "Local alignment", "Registration finished").
- **Series recognition** (`src/dicom_index.rs`): complete volumes (≥30 slices,
  ≤2 mm) get an MPR badge (MPR-A/C/S when one reconstruction exists as volumes
  in several planes); reconstructions are folded into their volume's card
  (`find_reconstructions`): by position for placeable series, and for
  Secondary Capture pictures (no position/orientation, typical of Canon spine
  coronals) by their run of same-named neighbouring series and acquisition
  time, with the plane inferred from the run. Canon FC kernel codes, Spanish
  kernel words, dose pages to "Single images / Scouts".
- **PET-CT fusion and SUV** (0.6.0 by Antigravity, reviewed in 0.6.2): SUV from
  the DICOM dose and timing tags (`src/imaging/suv.rs`), overlay resampled from
  the PET volume along whatever plane is shown (`draw_fusion_overlay` in
  `src/app/viewport.rs`). Checked on a synthetic PET phantom: SUV 1 and 10 read
  exactly.
- **Curved MPR** (`src/imaging/cpr.rs` ported from IsiX CPR, window in
  `src/app/cpr_view.rs`): `U`, click a path, Enter; turn, width, measure.
- **3D scissors** (`src/sculpt.rs`, mask in the VR shader): `X` or the Scissors
  menu; cut inside/outside a drawn loop, undo, restore.
- **Key-images case report:** `K` keeps an anonymized snapshot as shown; the
  export writes `report.html` (images, measurement values, findings box, print
  to PDF) and `case_summary.txt`.
- **Packaging:** app icon (`assets/icon/`), Windows installer
  (`packaging/windows/sekhmetx.iss`, built in CI and on release), Linux
  `.desktop` entry, macOS `AppIcon.icns`. Unsigned: the owner decided (0.7.1)
  not to buy signing certificates; the installer stays, unsigned.
- **Other:** PNG and anonymized DICOM export, anonymized `Ctrl+C` screenshot,
  right-click menu with a tool palette, maximise a viewport by double-click,
  drag-and-drop series, metadata inspector, EN/ES interface, OLED theme,
  study files to the Recycle Bin (`trash` crate),
  Settings page, first-run notice, in-app updater with SHA-256 check, opt-in
  scrubbed crash log.

### Code layout

| Path | Role |
|---|---|
| `src/main.rs` | Startup, command-line helpers |
| `src/app/mod.rs` | App state, status bar, shortcuts, background polling |
| `src/app/browser.rs` | Database view, study sidebar, compact thumbnail strip |
| `src/app/viewport.rs` | Viewport grid, 2D/MPR/VR drawing, context menu, drops |
| `src/app/overlays.rs` | HUD corners, rulers, orientation letters, ROI callouts |
| `src/app/mpr_sync.rs` | MPR state, link groups, compare, registration |
| `src/app/modals.rs` | Settings, first-run, crash-log and TF-editor windows |
| `src/app/metadata.rs` | DICOM metadata inspector |
| `src/gpu_view.rs` | wgpu shaders: 2D window/level, 3D MPR, volume ray-caster |
| `src/volume.rs` | Volume assembly, reslicing, slab modes, rigid registration |
| `src/imaging/`, `src/geometry/`, `src/roi/` | Logic ported from IsiX, with its tests |
| `src/dicom_index.rs`, `src/frame.rs`, `src/loader.rs` | Scan and grouping, decoding, background loading |
| `src/db.rs`, `src/settings.rs` | SQLite library and typed settings |
| `src/ui/` | Theme and accent colour, drawn icons, toolbar |
| `src/legacy_cleanup.rs` | One-time removal of the old portal login's keychain entries and settings |
| `src/export.rs`, `src/updater.rs`, `src/crash_log.rs`, `src/i18n.rs` | Export/anonymize, updater, crash log and data folder, strings |
| `docs/UI_SPEC.md` | UI spec (the OsiriX reference screenshots were removed in 0.9.13: third-party images with real clinic names) |
| `porting/map.toml` → `PORTING_MAP.md` | Every IsiX file assigned to an area with progress |

Local data lives in `%LOCALAPPDATA%\SekhmetX` (or beside the exe when a
`portable.txt` file is present); the equivalent user data folder on macOS/Linux.

## What was verified, and what was not

Verified on Windows at v0.9.12: `cargo clippy --release -- -D warnings` clean, release tests passing, `cargo build --release` succeeds (including sequential `Volume3D` assembly without mid-assembly slice eviction and immediate/queued `A`/`C`/`S` plane switching on large multi-GB comparison studies).

Earlier, at v0.5.18:
- `cargo clippy --release -- -D warnings` (Rust 1.97): clean. GitHub's CI used
  an older Rust and passed v0.5.17 even though Rust 1.97 rejected it; expect
  newer lints to appear when CI updates.
- `cargo test --release`: 115 passed, 0 failed. `cargo build --release` succeeds.
- Screens checked by eye (Xvfb + software Vulkan): viewer, right-click menu
  and palette in English and Spanish, library, Settings with OLED, ROI drawing,
  handle editing, histogram.
- Windows-only code (the Vulkan probe in `src/main.rs`) is compiled and run in
  a test on every system. Since 0.9.7 (issue #1: Intel's Vulkan driver
  `igvk64.dll` crashed at start, even beside Direct3D 12) the card is identified
  through Direct3D 12, Vulkan is used only on NVIDIA/AMD, and only the chosen
  backend is started. A start that never draws its first frame leaves
  `graphics-start-pending` in the data folder; the next start steps down
  Vulkan → Direct3D 12 → OpenGL and saves it in `graphics.txt` (`gpu_start` in
  `src/main.rs`). The Windows code can be checked from Linux with
  `cargo clippy --release --target x86_64-pc-windows-gnu --no-default-features`
  (needs the MinGW compiler).

Verified by the owner on Windows: the interface, MPR, volume rendering, compare
by hand, version by version (the PACS portal flow, since removed, too).

Not verified:
- No automated test covers the window or the GPU paths. Screens can be
  checked by eye in a cloud session (Xvfb + software Vulkan); see `CHANGELOG.md`
  v0.5.2–v0.5.4 for what was looked at.
- macOS builds in CI but the owner has not run it on a Mac.
- No side-by-side comparison of measurements against Horos/IsiX on real studies
  (`--roi` exists for that purpose).

## Known gaps and loose ends

- **Keep the credits.** `README.md` and `NOTICE` credit IsiX (Thales Matheus M
  Santos / ThalesMMS), Horos and OsiriX; `LICENSE`, `COPYING` and `NOTICE` ship
  in every release archive. Keep them when changing packaging. README
  screenshots live in `docs/screenshots/` and must only show the synthetic
  phantom (`tools/testdata/`), never patient data.

- **`ROADMAP.md` is stale** (its checkboxes predate most of the work);
  `PORTING_MAP.md` and `CHANGELOG.md` are the current record.
- **IsiX tracking** was restored in v0.5.5: `porting/upstream.toml` records
  IsiX as reviewed up to 6.0.4 (`087f2cd0f721`), and the review is written up
  in `porting/reports/2026-11-16-isix-6.0.4-review.md`, including what was
  left unported and why. The weekly GitHub workflow that opened issues was not
  restored. IsiX's history was rewritten upstream once; old hashes may vanish.
- **Antivirus false positive** (Trend Micro flagged the unsigned exe). v0.5.1
  added Windows file metadata and stopped stripping symbols; code-signing or an
  installer is the lasting fix.
- **Parked features:** automatic crash-report sending (currently a pre-filled GitHub issue the user must
  submit); web-portal login plugin (parked dead last, waiting for the owner's design).
- **Local Windows builds** in the owner's Antigravity folder used the
  `windows-gnu` toolchain; since v0.5.4 no `WebView2Loader.dll` is needed.
- 12-bit lossy JPEG was unsupported at v0.1; not rechecked since.
- `BUGS.md` has one open item: continued UI alignment with IsiX/Horos.

## Next steps

Done in `v0.7.2`–`v0.9.2` (**168/168** release tests passing, `cargo clippy --release --all-targets -- -D warnings` clean):
- **MPR, CPR & 3D:** Curved MPR thick-slab (MIP/MinIP/Mean), saved paths, transverse cross-section, and Virtual Endoscopy / Fly-through; 256³ parallel 3D scissors; 9 clinical 3D VR presets; 3D Surface Nets binary `.stl` mesh export; 3-plane Orthogonal MPR PET-CT Fusion.
- **Clinical tools:** `USRegion` ultrasound calibration; DICOM SR & GSPS viewport viewer; DWI b-value splitting and live ADC/T2 parametric maps; Digital Image Subtraction (`[SUB]`); 2D Region Growing, ROI slice interpolation, 3D ROI volume (`cm³`), Agatston Calcium Scoring (`≥ 130 HU`), ROI Undo (`Ctrl+Z`), and CSV export; 4D dynamic/cardiac phase stepping.
- **Library, export & customization:** Compressed `.zip` library storage; large ZIP (>4 GB, up to 32 GB / 200k entries) extraction; direct `DICOMDIR` opening; Library Smart Albums (Today, Last 7/30 Days, Key Images); Multi-monitor detached Library window; animated GIF and MP4/AVI video export; editable DICOM metadata tags; anonymized DICOM export with burned-in pixel text warning; auto-applied per-modality Hanging Protocols; custom W/L presets, report templates, and custom keyboard shortcuts.
- **Networking:** Native DICOMweb client (QIDO-RS search, WADO-RS retrieve & open, STOW-RS send) and classic DIMSE PACS client (C-ECHO, C-FIND, C-MOVE, C-STORE SCU, plus built-in local C-STORE SCP listener).

Done in `v0.9.14`: **report editor** (`src/report/`, `src/app/report_view.rs`):
templates (25 built-in normal studies, CT/US/X-ray, English and Spanish; CT
adapted from ThalesMMS/Radiology-Templates, MIT), the user's own templates first
(saved or imported from `.docx`/`.rtf`/`.txt`), study details and key images,
and the app's own PDF writer (embedded TrueType, no external tool). The owner
will send their own templates later: neutralize them (no names, institutions or
registration numbers; the bundle test checks for these words) and give them
priority over the adapted ones.

Done in `v0.9.15`: HTJ2K decoding confirmed (OpenJPEG 2.5.3 already decodes
it; test `htj2k_lossless_decodes_exactly` in `src/frame.rs`).

Done in `v0.9.16`: **translations**. `src/i18n.rs` has a global current
language and `l(en, es)` / `lf(en, es, &[(name, &val)])`; English is the key,
Spanish stays inline, and Portuguese, French, German, Russian, Chinese,
Japanese, Hindi, Bengali and Indonesian come from `assets/i18n/<code>.tsv`
(machine translations by Claude, labelled beta in the language picker).
`tools/i18n.py status|missing|stale|keys` checks coverage. egui 0.37 shapes
Devanagari/Bengali and eframe falls back to system fonts for CJK, so no font
code is needed. Arabic and Urdu wait for right-to-left layout in egui.
Some texts are still plain English in every language (e.g. "No CLUT", "Image
size" in the corner overlay): they were never paired with Spanish.

Done in `v0.9.17`: first pieces from **Ruthos** (github.com/Ruthos/Ruthos64,
LGPL-3.0-only, same egui/dicom-rs stack): 12-bit JPEG through libjpeg-turbo
(`src/jpeg_turbo.rs`, feature `jpeg12`, tried only when dicom-rs fails) and
the measurement magnifier (`draw_loupe` in `src/app/viewport.rs`). Ported
Ruthos parts stay LGPL-3.0-only (see `NOTICE`). Also fixed the CI security
audit (serde_json advisories). In `v0.9.18`: the decode guard (`src/decode_guard.rs`, first
thing in `load_frame`) and the scale basis of measurements
(`src/scale_basis.rs`; `†` at the detector, `?` calibration not stated; values
unchanged, see `DEVIATIONS.md`). In `v0.9.19`: Horos/OsiriX library import
(`src/horos_import.rs`; images and key images; comments, albums and smart albums since 0.9.25/0.9.27)
and the open polygon tool. In `v0.9.20`: cine loop trimming
(`src/loop_trim.rs`). In `v0.9.21`: measurements and key images saved into
the study as DICOM SR/KOS (`src/sr_write.rs`, `src/app/sr_export.rs`). In
`v0.9.22`: Horos's 29 VR presets and 3MF/OBJ/PLY surface export. In
`v0.9.23`: photos as DICOM, DICOMDIR export, ultrasound text masking in
anonymized export. In `v0.9.24`: anatomical M-mode, ultrasound timeline (loops
as their own series), a loop per tile, and a library fix (a scan of part of a
study no longer drops its other series). In `v0.9.25`: albums, study comments,
Horos comments/albums on import, watch folders (`src/app/watch.rs`). In `v0.9.26`: reports read back, CF badge, dial keys, study documents sent
with the study. In `v0.9.27`: smart albums (`src/smart_album.rs`, a `rule`
column on `albums`; Horos smart albums converted on import). In `v0.9.28`:
the check of anonymized copies (`src/deid_verify.rs`, `src/app/anon_review.rs`).
In `v0.9.29`: fewer triangles on 3D surface export (`src/imaging/decimate.rs`).
In `v0.9.30`: share package with a page (`src/share_package.rs`, `src/app/share.rs`).
In `v0.9.31`: scanner blanking templates (`src/deid_mask.rs`, saved in the data
folder under `mask_templates/`). In `v0.9.32`: magnification correction of
radiograph lengths, a setting off by default (`crate::scale_basis`). In
`v0.9.33`: teaching cases (`src/teaching.rs`, `src/app/teaching_view.rs`,
tables `teaching_case` and `teaching_source`). In `v0.9.34`: PACS phase 1, the
Ruthos client on dicom-ul (`src/net/rnet/`, glue `src/net/pacs_ops.rs`): C-GET,
series, worklist, storage commitment, plain-language errors; TLS nodes keep
`src/net/dimse.rs`. In `v0.9.35`: autorouting from IsiX (`src/net/routing.rs`,
`src/net/routing_app.rs`, `src/app/routing_view.rs`; settings `routing_rules`,
`routing_on`; history `previous_routing.json` in the data folder). In `v0.9.36`:
new receiver `src/net/rnet/scp.rs` answering C-FIND/C-MOVE via `src/net/qr_scp.rs`
(IsiX matching), allow list (settings `scp_share`, `scp_only_listed`,
`scp_allow`), date choices `src/net/query_window.rs`; old receiver removed.
Versioning (owner, 15 Dec): stay on 0.9.x, do not move to 0.10 until the owner
says so. In `v0.9.37` (released): automatic searches `src/net/auto_query.rs` (setting
`auto_queries`). PACS parts not ported (owner may ask): IsiX send queue,
retrieve inventory, TLS on the new client, WADO rules, RIS requests, DICOM
print, Bonjour library sharing. The full list of what Ruthos has and
SekhmetX lacks, for the owner to choose from, is in
`porting/reports/2026-12-10-ruthos-review.md`.

Deferred by the owner: TotalSegmentator without Python (explain ONNX to the
owner first), PACS ideas, a plugin template. The dictation project AZIG Speak
waits for its author to add a licence.

Still open:
1. Real-world clinical testing & polish on actual CT/MR/PET/US exams and hospital PACS/DICOMweb servers.
2. Web-portal plugin system — dead last, waits for the owner's design.
3. No code signing: the owner will not pay for certificates (decided at 0.7.1). Do not add signing back unless asked.

## Working across sessions

**State on 20 Nov 2026:** the fusion work from the owner's local v0.5.29 was
redone by Antigravity on top of GitHub's master as v0.6.0; 0.6.1–0.7.0 followed
in a Claude Code cloud session on branch `claude/fervent-johnson-ekq5ps`. Cloud
sessions can push branches (and `master` when the owner asks) but not tags: the
owner tags releases from the PC.


Work has moved between Antigravity (Gemini) on the owner's PC, a Claude Code
cloud session, and a local Claude Code session in the same PC folder. Only one
should change code at a time, and it should push before the owner switches, so
the copies do not diverge. Cloud sessions cannot produce a local
`sekhmetx.exe`; Windows binaries from the cloud come from GitHub Actions.
