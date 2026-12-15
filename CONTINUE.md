# CONTINUE: owner's batch of 10–15 Dec 2026

Done on the work branch `claude/fervent-johnson-ekq5ps` (not on master, not
released; v0.9.18 is the last release): 0.9.19 Horos import, open polygon;
0.9.20 loop trim; 0.9.21 DICOM SR/KOS; 0.9.22 Horos VR presets, 3MF/OBJ/PLY;
0.9.23 photos as DICOM, DICOMDIR export, US text masking; 0.9.24 anatomical
M-mode, US timeline, loop per tile, library fix; 0.9.25 albums, comments,
watch folders; 0.9.26 reports read back, CF badge, dial keys; 0.9.27 smart
albums; 0.9.28 check of anonymized copies; 0.9.29 mesh decimation; 0.9.30 share package; 0.9.31 scanner blanking templates; 0.9.32 magnification correction (setting, off); 0.9.33 teaching cases; 0.9.34 PACS phase 1 (Ruthos client); 0.9.35 autorouting (IsiX); 0.9.36 receiver answering searches, date choices; 0.9.37 automatic searches (released); 0.9.38 CI fix for Rust 1.100 (on the work branch). 310 tests, clippy (Linux, tests, Windows), build and cargo audit
green at 0.9.38 with Rust 1.100.

## In progress (owner, 15 Dec): all PACS features, beta for testers

Owner: "add all of the PACS stuff now… somebody has to beta test it", from
IsiX, Horos and Ruthos. Phases (one build each, port with tests):
1. Done in 0.9.34: Ruthos client (`src/net/rnet/`, `src/net/pacs_ops.rs`).
   Left from Ruthos: its listener `scp.rs` (allow list, commitment reports
   later; restore the test `a_commitment_answered_later_reaches_the_listener`),
   which could replace `crate::net::dimse::handle_scp_connection`.
2. IsiX `Modules/IsiXDICOMNetwork` (Horos behaviour): routing rules done in
   0.9.35. Next: send queue (`DICOMSend*`),
   retrieve queue and inventory (`Retrieve*`), auto-query scheduler
   (`AutoQuery*`), query window filters (`QueryWindow*`).
3. IsiX: Q/R SCP answering C-FIND/C-MOVE on our library (`SCPLocalQuery`,
   `SCPQueryMatching`, `SCPResponseIdentifiers`), listener rules, TLS node
   settings, WADO retrieve rules, RIS requests.
4. IsiX: DICOM print (`DICOMPrintJob*`), Bonjour shared library (last).

## IsiX review (15 Dec)

Reviewed to `a62f0a30` (IsiX 6.1.5); nothing ported yet. Choices for the
owner in `porting/reports/2026-12-15-isix-review.md` (corrections to radiograph
calibration export, half-pixel grid alignment, cross-slice ROI positions, ROI
copy between spacings; then features).

## Also waiting on the owner (15 Dec)

- Licence: do not relicense until the owner confirms (see the chat).
- Dictation project: waits for its licence to appear in its repository.
- The owner approved deleting the previous work branch on GitHub, but this
  session may only push to its own branch: the owner deletes it by hand.
  Work continues on `claude/sekhmetx-work-179736012027294`.

## Waiting on the owner

- Owner (15 Dec): stay on 0.9.x; do NOT move to 0.10 until the owner says so.
- Owner said (15 Dec): finish PACS, then push to master, tag and release; then IsiX sync; then the features the owner chose from another viewer (details private).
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
