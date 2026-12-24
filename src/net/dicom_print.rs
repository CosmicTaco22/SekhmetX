// SPDX-License-Identifier: LGPL-3.0-or-later
//! DICOM Basic Grayscale & Color Print Management SCU and Print SCP Receiver (PS3.4 Annex H).
//!
//! - **SCU (`send_film_sheet`):** Sends composed film sheets from the Film Sheet Composer to
//!   hospital DICOM film printers via standard DIMSE-N (`N-CREATE` Film Session -> `N-CREATE`
//!   Film Box -> `N-SET` Image Boxes -> `N-ACTION` Print -> `N-DELETE` Film Session).
//! - **SCP (`spawn_print_scp`):** Acts as a DICOM Print Receiver so CT/MR/US modalities can
//!   print directly to SekhmetX, saving each received film box as a PNG image in the output folder.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow};
use dicom_core::value::{DataSetSequence, Value};
use dicom_core::{DataElement, Tag, VR, dicom_value};
use dicom_dictionary_std::tags;
use dicom_ul::association::Association;
use dicom_ul::association::client::ClientAssociationOptions;
use dicom_ul::association::server::ServerAssociationOptions;

use super::rnet::dimse::{self, HAS_DATA_SET, IMPLICIT_VR_LE, NO_DATA_SET, Obj, Received};

// DICOM Print Management SOP Class UIDs (PS3.4 Annex H)
pub const BASIC_GRAYSCALE_PRINT_META_SOP: &str = "1.2.840.10008.5.1.1.9";
pub const BASIC_COLOR_PRINT_META_SOP: &str = "1.2.840.10008.5.1.1.18";
pub const BASIC_FILM_SESSION_SOP: &str = "1.2.840.10008.5.1.1.1";
pub const BASIC_FILM_BOX_SOP: &str = "1.2.840.10008.5.1.1.2";
pub const BASIC_GRAYSCALE_IMAGE_BOX_SOP: &str = "1.2.840.10008.5.1.1.4";
pub const BASIC_COLOR_IMAGE_BOX_SOP: &str = "1.2.840.10008.5.1.1.4.1";

// DIMSE-N Command Fields (PS3.7 Annex E)
const N_SET_RQ: u16 = 0x0120;
const N_SET_RSP: u16 = 0x8120;
const N_ACTION_RQ: u16 = 0x0130;
const N_ACTION_RSP: u16 = 0x8130;
const N_CREATE_RQ: u16 = 0x0140;
const N_CREATE_RSP: u16 = 0x8140;
const N_DELETE_RQ: u16 = 0x0150;
const N_DELETE_RSP: u16 = 0x8150;

// Print Management tags (Group 2000/2010/2020)
const TAG_NUMBER_OF_COPIES: Tag = Tag(0x2000, 0x0010);
const TAG_PRINT_PRIORITY: Tag = Tag(0x2000, 0x0020);
const TAG_MEDIUM_TYPE: Tag = Tag(0x2000, 0x0030);
const TAG_IMAGE_DISPLAY_FORMAT: Tag = Tag(0x2010, 0x0010);
const TAG_FILM_ORIENTATION: Tag = Tag(0x2010, 0x0040);
const TAG_FILM_SIZE_ID: Tag = Tag(0x2010, 0x0050);
const TAG_REFERENCED_FILM_SESSION_SEQ: Tag = Tag(0x2010, 0x0500);
const TAG_REFERENCED_IMAGE_BOX_SEQ: Tag = Tag(0x2010, 0x0510);
const TAG_IMAGE_BOX_POSITION: Tag = Tag(0x2020, 0x0010);
const TAG_BASIC_GRAYSCALE_IMAGE_SEQ: Tag = Tag(0x2020, 0x0110);
const TAG_BASIC_COLOR_IMAGE_SEQ: Tag = Tag(0x2020, 0x0111);
const TAG_AFFECTED_SOP_CLASS_UID: Tag = Tag(0x0000, 0x0002);
const TAG_REQUESTED_SOP_CLASS_UID: Tag = Tag(0x0000, 0x0003);
const TAG_AFFECTED_SOP_INSTANCE_UID: Tag = Tag(0x0000, 0x1000);
const TAG_REQUESTED_SOP_INSTANCE_UID: Tag = Tag(0x0000, 0x1001);
const TAG_ACTION_TYPE_ID: Tag = Tag(0x0000, 0x1008);

/// Configuration for sending a film sheet to a hospital DICOM printer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DicomPrinterConfig {
    pub host: String,
    pub port: u16,
    pub called_ae: String,
    pub calling_ae: String,
    pub copies: u16,
    /// Standard DICOM Film Size ID (`8INX10IN`, `10INX12IN`, `11INX14IN`, `14INX17IN`, `A4`).
    pub film_size_id: String,
    /// `PORTRAIT` or `LANDSCAPE`.
    pub orientation: String,
    /// `BLUE FILM`, `CLEAR FILM`, or `PAPER`.
    pub medium_type: String,
    /// `false` = Basic Grayscale Print Management; `true` = Basic Color Print Management.
    pub color: bool,
}

impl Default for DicomPrinterConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".into(),
            port: 10400,
            called_ae: "DICOM_PRINTER".into(),
            calling_ae: "SEKHMETX".into(),
            copies: 1,
            film_size_id: "14INX17IN".into(),
            orientation: "PORTRAIT".into(),
            medium_type: "BLUE FILM".into(),
            color: false,
        }
    }
}

/// One raster tile to place into a DICOM Print Image Box.
#[derive(Debug, Clone)]
pub struct PrintTileImage {
    pub width: u16,
    pub height: u16,
    /// Packed RGB24 pixels (`width * height * 3`). Converted to 8-bit luminance for grayscale printers.
    pub rgb: Vec<u8>,
}

fn new_uid(suffix: u32) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("2.25.{}.{}", nanos % 1_000_000_000_000_000, suffix)
}

fn check_rsp_status(rsp: &dimse::Message, step: &str) -> Result<()> {
    let status = rsp.status();
    if dimse::is_success(status) || dimse::is_warning(status) {
        Ok(())
    } else {
        Err(anyhow!("{step} failed with DICOM status 0x{status:04X}"))
    }
}

/// Sends a grid of `tiles` (`cols × rows`) to a DICOM Basic Grayscale or Color Printer.
pub fn send_film_sheet(
    cfg: &DicomPrinterConfig,
    cols: usize,
    rows: usize,
    tiles: &[PrintTileImage],
) -> Result<usize> {
    if cfg.host.trim().is_empty() || cfg.port == 0 {
        return Err(anyhow!("Printer host and port must be set."));
    }
    if tiles.is_empty() {
        return Err(anyhow!("No tiles to send to DICOM printer."));
    }
    let meta_sop = if cfg.color {
        BASIC_COLOR_PRINT_META_SOP
    } else {
        BASIC_GRAYSCALE_PRINT_META_SOP
    };
    let img_box_sop = if cfg.color {
        BASIC_COLOR_IMAGE_BOX_SOP
    } else {
        BASIC_GRAYSCALE_IMAGE_BOX_SOP
    };

    let addr = format!("{}:{}", cfg.host.trim(), cfg.port);
    let mut assoc = ClientAssociationOptions::new()
        .calling_ae_title(cfg.calling_ae.trim())
        .called_ae_title(cfg.called_ae.trim())
        .with_abstract_syntax(meta_sop)
        .connection_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .write_timeout(Duration::from_secs(30))
        .establish(&addr)
        .with_context(|| format!("Could not connect to DICOM printer at {addr}"))?;

    let (pc_id, ts_uid) = dimse::context_for(&assoc, meta_sop)
        .ok_or_else(|| anyhow!("Printer rejected Basic Print Management SOP Class ({meta_sop})"))?;

    let mut msg_id: u16 = 1;
    let session_uid = new_uid(1);
    let box_uid = new_uid(2);

    // 1. N-CREATE Basic Film Session
    let mut cmd = Obj::new_empty();
    cmd.put(DataElement::new(TAG_AFFECTED_SOP_CLASS_UID, VR::UI, dicom_value!(Str, BASIC_FILM_SESSION_SOP)));
    cmd.put(DataElement::new(tags::COMMAND_FIELD, VR::US, dicom_value!(U16, [N_CREATE_RQ])));
    cmd.put(DataElement::new(tags::MESSAGE_ID, VR::US, dicom_value!(U16, [msg_id])));
    cmd.put(DataElement::new(tags::COMMAND_DATA_SET_TYPE, VR::US, dicom_value!(U16, [HAS_DATA_SET])));
    cmd.put(DataElement::new(TAG_AFFECTED_SOP_INSTANCE_UID, VR::UI, dicom_value!(Str, session_uid.as_str())));
    msg_id += 1;

    let mut session_ds = Obj::new_empty();
    session_ds.put(DataElement::new(TAG_NUMBER_OF_COPIES, VR::IS, dicom_value!(Str, cfg.copies.max(1).to_string())));
    session_ds.put(DataElement::new(TAG_PRINT_PRIORITY, VR::CS, dicom_value!(Str, "MED")));
    session_ds.put(DataElement::new(TAG_MEDIUM_TYPE, VR::CS, dicom_value!(Str, cfg.medium_type.as_str())));
    let session_bytes = dimse::encode(&session_ds, &ts_uid).map_err(|e| anyhow!("{e}"))?;
    dimse::send_message(&mut assoc, pc_id, &cmd, Some(&session_bytes)).map_err(|e| anyhow!("{e}"))?;
    let rsp = match dimse::receive_message(&mut assoc).map_err(|e| anyhow!("{e}"))? {
        Received::Message(m) => m,
        Received::Release => return Err(anyhow!("Printer released association during Film Session create")),
    };
    check_rsp_status(&rsp, "N-CREATE Film Session")?;
    let effective_session_uid = {
        let s = dimse::str_of(&rsp.command, TAG_AFFECTED_SOP_INSTANCE_UID);
        if s.is_empty() { session_uid } else { s }
    };

    // 2. N-CREATE Basic Film Box
    let mut cmd = Obj::new_empty();
    cmd.put(DataElement::new(TAG_AFFECTED_SOP_CLASS_UID, VR::UI, dicom_value!(Str, BASIC_FILM_BOX_SOP)));
    cmd.put(DataElement::new(tags::COMMAND_FIELD, VR::US, dicom_value!(U16, [N_CREATE_RQ])));
    cmd.put(DataElement::new(tags::MESSAGE_ID, VR::US, dicom_value!(U16, [msg_id])));
    cmd.put(DataElement::new(tags::COMMAND_DATA_SET_TYPE, VR::US, dicom_value!(U16, [HAS_DATA_SET])));
    cmd.put(DataElement::new(TAG_AFFECTED_SOP_INSTANCE_UID, VR::UI, dicom_value!(Str, box_uid.as_str())));
    msg_id += 1;

    let mut box_ds = Obj::new_empty();
    box_ds.put(DataElement::new(
        TAG_IMAGE_DISPLAY_FORMAT,
        VR::ST,
        dicom_value!(Str, format!("STANDARD\\{},{}", cols.max(1), rows.max(1))),
    ));
    box_ds.put(DataElement::new(TAG_FILM_ORIENTATION, VR::CS, dicom_value!(Str, cfg.orientation.as_str())));
    box_ds.put(DataElement::new(TAG_FILM_SIZE_ID, VR::CS, dicom_value!(Str, cfg.film_size_id.as_str())));
    let mut ref_sess = Obj::new_empty();
    ref_sess.put(DataElement::new(tags::REFERENCED_SOP_CLASS_UID, VR::UI, dicom_value!(Str, BASIC_FILM_SESSION_SOP)));
    ref_sess.put(DataElement::new(tags::REFERENCED_SOP_INSTANCE_UID, VR::UI, dicom_value!(Str, effective_session_uid.as_str())));
    box_ds.put(DataElement::new(
        TAG_REFERENCED_FILM_SESSION_SEQ,
        VR::SQ,
        Value::Sequence(DataSetSequence::from(vec![ref_sess])),
    ));
    let box_bytes = dimse::encode(&box_ds, &ts_uid).map_err(|e| anyhow!("{e}"))?;
    dimse::send_message(&mut assoc, pc_id, &cmd, Some(&box_bytes)).map_err(|e| anyhow!("{e}"))?;
    let rsp = match dimse::receive_message(&mut assoc).map_err(|e| anyhow!("{e}"))? {
        Received::Message(m) => m,
        Received::Release => return Err(anyhow!("Printer released association during Film Box create")),
    };
    check_rsp_status(&rsp, "N-CREATE Film Box")?;
    let effective_box_uid = {
        let s = dimse::str_of(&rsp.command, TAG_AFFECTED_SOP_INSTANCE_UID);
        if s.is_empty() { box_uid } else { s }
    };

    // Extract Referenced Image Box UIDs returned by the printer.
    let mut image_box_uids: Vec<String> = Vec::new();
    if let Some(ref data) = rsp.data
        && let Ok(obj) = dimse::decode(data, &ts_uid)
        && let Ok(el) = obj.element(TAG_REFERENCED_IMAGE_BOX_SEQ)
        && let Some(items) = el.items()
    {
        for item in items {
            let uid = dimse::str_of(item, tags::REFERENCED_SOP_INSTANCE_UID);
            if !uid.is_empty() {
                image_box_uids.push(uid);
            }
        }
    }
    while image_box_uids.len() < tiles.len() {
        image_box_uids.push(new_uid(100 + image_box_uids.len() as u32));
    }

    // 3. N-SET each Basic Grayscale / Color Image Box
    let slots = (cols.max(1) * rows.max(1)).min(tiles.len()).min(image_box_uids.len());
    for (i, tile) in tiles.iter().take(slots).enumerate() {
        let mut cmd = Obj::new_empty();
        cmd.put(DataElement::new(TAG_REQUESTED_SOP_CLASS_UID, VR::UI, dicom_value!(Str, img_box_sop)));
        cmd.put(DataElement::new(tags::COMMAND_FIELD, VR::US, dicom_value!(U16, [N_SET_RQ])));
        cmd.put(DataElement::new(tags::MESSAGE_ID, VR::US, dicom_value!(U16, [msg_id])));
        cmd.put(DataElement::new(tags::COMMAND_DATA_SET_TYPE, VR::US, dicom_value!(U16, [HAS_DATA_SET])));
        cmd.put(DataElement::new(TAG_REQUESTED_SOP_INSTANCE_UID, VR::UI, dicom_value!(Str, image_box_uids[i].as_str())));
        msg_id += 1;

        let mut img_item = Obj::new_empty();
        img_item.put(DataElement::new(tags::ROWS, VR::US, dicom_value!(U16, [tile.height])));
        img_item.put(DataElement::new(tags::COLUMNS, VR::US, dicom_value!(U16, [tile.width])));
        img_item.put(DataElement::new(tags::BITS_ALLOCATED, VR::US, dicom_value!(U16, [8u16])));
        img_item.put(DataElement::new(tags::BITS_STORED, VR::US, dicom_value!(U16, [8u16])));
        img_item.put(DataElement::new(tags::HIGH_BIT, VR::US, dicom_value!(U16, [7u16])));
        img_item.put(DataElement::new(tags::PIXEL_REPRESENTATION, VR::US, dicom_value!(U16, [0u16])));
        if cfg.color {
            img_item.put(DataElement::new(tags::SAMPLES_PER_PIXEL, VR::US, dicom_value!(U16, [3u16])));
            img_item.put(DataElement::new(tags::PHOTOMETRIC_INTERPRETATION, VR::CS, dicom_value!(Str, "RGB")));
            img_item.put(DataElement::new(tags::PLANAR_CONFIGURATION, VR::US, dicom_value!(U16, [0u16])));
            img_item.put(DataElement::new(tags::PIXEL_DATA, VR::OB, Value::Primitive(dicom_core::PrimitiveValue::U8(tile.rgb.clone().into()))));
        } else {
            img_item.put(DataElement::new(tags::SAMPLES_PER_PIXEL, VR::US, dicom_value!(U16, [1u16])));
            img_item.put(DataElement::new(tags::PHOTOMETRIC_INTERPRETATION, VR::CS, dicom_value!(Str, "MONOCHROME2")));
            let gray: Vec<u8> = tile
                .rgb
                .as_chunks::<3>()
                .0
                .iter()
                .map(|&[r, g, b]| ((0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32).round().clamp(0.0, 255.0)) as u8)
                .collect();
            img_item.put(DataElement::new(tags::PIXEL_DATA, VR::OB, Value::Primitive(dicom_core::PrimitiveValue::U8(gray.into()))));
        }

        let mut set_ds = Obj::new_empty();
        set_ds.put(DataElement::new(TAG_IMAGE_BOX_POSITION, VR::US, dicom_value!(U16, [(i + 1) as u16])));
        let seq_tag = if cfg.color { TAG_BASIC_COLOR_IMAGE_SEQ } else { TAG_BASIC_GRAYSCALE_IMAGE_SEQ };
        set_ds.put(DataElement::new(seq_tag, VR::SQ, Value::Sequence(DataSetSequence::from(vec![img_item]))));
        let set_bytes = dimse::encode(&set_ds, &ts_uid).map_err(|e| anyhow!("{e}"))?;
        dimse::send_message(&mut assoc, pc_id, &cmd, Some(&set_bytes)).map_err(|e| anyhow!("{e}"))?;
        let rsp = match dimse::receive_message(&mut assoc).map_err(|e| anyhow!("{e}"))? {
            Received::Message(m) => m,
            Received::Release => return Err(anyhow!("Printer released association during Image Box N-SET")),
        };
        check_rsp_status(&rsp, "N-SET Image Box")?;
    }

    // 4. N-ACTION Print Film Box (Action Type ID = 1)
    let mut cmd = Obj::new_empty();
    cmd.put(DataElement::new(TAG_REQUESTED_SOP_CLASS_UID, VR::UI, dicom_value!(Str, BASIC_FILM_BOX_SOP)));
    cmd.put(DataElement::new(tags::COMMAND_FIELD, VR::US, dicom_value!(U16, [N_ACTION_RQ])));
    cmd.put(DataElement::new(tags::MESSAGE_ID, VR::US, dicom_value!(U16, [msg_id])));
    cmd.put(DataElement::new(tags::COMMAND_DATA_SET_TYPE, VR::US, dicom_value!(U16, [NO_DATA_SET])));
    cmd.put(DataElement::new(TAG_REQUESTED_SOP_INSTANCE_UID, VR::UI, dicom_value!(Str, effective_box_uid.as_str())));
    cmd.put(DataElement::new(TAG_ACTION_TYPE_ID, VR::US, dicom_value!(U16, [1u16])));
    msg_id += 1;
    dimse::send_message(&mut assoc, pc_id, &cmd, None).map_err(|e| anyhow!("{e}"))?;
    let rsp = match dimse::receive_message(&mut assoc).map_err(|e| anyhow!("{e}"))? {
        Received::Message(m) => m,
        Received::Release => return Err(anyhow!("Printer released association during N-ACTION Print")),
    };
    check_rsp_status(&rsp, "N-ACTION Print")?;

    // 5. N-DELETE Basic Film Session
    let mut cmd = Obj::new_empty();
    cmd.put(DataElement::new(TAG_REQUESTED_SOP_CLASS_UID, VR::UI, dicom_value!(Str, BASIC_FILM_SESSION_SOP)));
    cmd.put(DataElement::new(tags::COMMAND_FIELD, VR::US, dicom_value!(U16, [N_DELETE_RQ])));
    cmd.put(DataElement::new(tags::MESSAGE_ID, VR::US, dicom_value!(U16, [msg_id])));
    cmd.put(DataElement::new(tags::COMMAND_DATA_SET_TYPE, VR::US, dicom_value!(U16, [NO_DATA_SET])));
    cmd.put(DataElement::new(TAG_REQUESTED_SOP_INSTANCE_UID, VR::UI, dicom_value!(Str, effective_session_uid.as_str())));
    let _ = dimse::send_message(&mut assoc, pc_id, &cmd, None);
    let _ = dimse::receive_message(&mut assoc);
    let _ = assoc.release();

    Ok(slots)
}

/// Summary of one film sheet received by the built-in DICOM Print SCP receiver.
#[derive(Debug, Clone)]
pub struct ReceivedFilmPrint {
    pub calling_ae: String,
    pub saved_png: PathBuf,
    pub cols: usize,
    pub rows: usize,
    pub tile_count: usize,
}

fn parse_display_format(fmt: &str) -> (usize, usize) {
    let trimmed = fmt.trim();
    if let Some(rest) = trimmed.strip_prefix("STANDARD\\")
        && let Some((c, r)) = rest.split_once(',')
        && let (Ok(cols), Ok(rows)) = (c.trim().parse::<usize>(), r.trim().parse::<usize>())
    {
        return (cols.clamp(1, 8), rows.clamp(1, 8));
    }
    (1, 1)
}

fn render_received_film_png(
    cols: usize,
    rows: usize,
    boxes: &BTreeMap<u16, (u32, u32, Vec<u8>)>,
    out_dir: &Path,
) -> Result<PathBuf> {
    std::fs::create_dir_all(out_dir)?;
    let cell_w = boxes.values().map(|(w, _, _)| *w).max().unwrap_or(256).clamp(64, 1024);
    let cell_h = boxes.values().map(|(_, h, _)| *h).max().unwrap_or(256).clamp(64, 1024);
    let gap = 8u32;
    let total_w = cols as u32 * cell_w + (cols as u32 + 1) * gap;
    let total_h = rows as u32 * cell_h + (rows as u32 + 1) * gap;
    let mut canvas = image::RgbImage::from_pixel(total_w, total_h, image::Rgb([12, 12, 14]));

    for (&pos, (tw, th, rgb)) in boxes {
        let idx = pos.saturating_sub(1) as usize;
        let col = idx % cols.max(1);
        let row = idx / cols.max(1);
        if row >= rows {
            continue;
        }
        let Some(tile_img) = image::RgbImage::from_raw(*tw, *th, rgb.clone()) else {
            continue;
        };
        let resized = if *tw != cell_w || *th != cell_h {
            image::imageops::resize(&tile_img, cell_w, cell_h, image::imageops::FilterType::Triangle)
        } else {
            tile_img
        };
        let ox = gap + col as u32 * (cell_w + gap);
        let oy = gap + row as u32 * (cell_h + gap);
        image::imageops::overlay(&mut canvas, &resized, i64::from(ox), i64::from(oy));
    }

    let ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let path = out_dir.join(format!("dicom_print_{ts}.png"));
    canvas.save(&path)?;
    Ok(path)
}

/// Handles one incoming DICOM Basic Grayscale / Color Print Management SCP TCP connection.
pub fn serve_one_print_association(
    stream: TcpStream,
    ae_title: &str,
    out_dir: &Path,
) -> Result<Vec<ReceivedFilmPrint>> {
    let mut assoc = ServerAssociationOptions::new()
        .ae_title(ae_title)
        .with_abstract_syntax(BASIC_GRAYSCALE_PRINT_META_SOP)
        .with_abstract_syntax(BASIC_COLOR_PRINT_META_SOP)
        .with_transfer_syntax(IMPLICIT_VR_LE)
        .with_transfer_syntax(dimse::EXPLICIT_VR_LE)
        .establish(stream)
        .map_err(|e| anyhow!("Print SCP association failed: {e}"))?;

    let calling_ae = assoc.peer_ae_title().trim().to_string();
    let mut cols = 1usize;
    let mut rows = 1usize;
    let mut boxes: BTreeMap<u16, (u32, u32, Vec<u8>)> = BTreeMap::new();
    let mut printed: Vec<ReceivedFilmPrint> = Vec::new();

    loop {
        let msg = match dimse::receive_message(&mut assoc) {
            Ok(Received::Message(m)) => m,
            Ok(Received::Release) => break,
            Err(_) => break,
        };
        let ts_uid = dimse::transfer_syntax_of(&assoc, msg.pc_id).unwrap_or_else(|| IMPLICIT_VR_LE.to_string());
        let field = msg.field();
        let req_id = dimse::u16_of(&msg.command, tags::MESSAGE_ID);

        match field {
            N_CREATE_RQ => {
                let sop_class = dimse::str_of(&msg.command, TAG_AFFECTED_SOP_CLASS_UID);
                let mut inst_uid = dimse::str_of(&msg.command, TAG_AFFECTED_SOP_INSTANCE_UID);
                if inst_uid.is_empty() {
                    inst_uid = new_uid(500);
                }
                let mut rsp_data: Option<Vec<u8>> = None;
                if sop_class == BASIC_FILM_BOX_SOP {
                    if let Some(ref data) = msg.data
                        && let Ok(ds) = dimse::decode(data, &ts_uid)
                    {
                        let fmt = dimse::str_of(&ds, TAG_IMAGE_DISPLAY_FORMAT);
                        (cols, rows) = parse_display_format(&fmt);
                    }
                    boxes.clear();
                    let n_boxes = (cols * rows).clamp(1, 64);
                    let mut items = Vec::with_capacity(n_boxes);
                    for i in 0..n_boxes {
                        let mut it = Obj::new_empty();
                        it.put(DataElement::new(tags::REFERENCED_SOP_CLASS_UID, VR::UI, dicom_value!(Str, BASIC_GRAYSCALE_IMAGE_BOX_SOP)));
                        it.put(DataElement::new(tags::REFERENCED_SOP_INSTANCE_UID, VR::UI, dicom_value!(Str, new_uid(600 + i as u32))));
                        items.push(it);
                    }
                    let mut out_ds = Obj::new_empty();
                    out_ds.put(DataElement::new(
                        TAG_REFERENCED_IMAGE_BOX_SEQ,
                        VR::SQ,
                        Value::Sequence(DataSetSequence::from(items)),
                    ));
                    rsp_data = dimse::encode(&out_ds, &ts_uid).ok();
                }

                let mut rsp_cmd = Obj::new_empty();
                rsp_cmd.put(DataElement::new(TAG_AFFECTED_SOP_CLASS_UID, VR::UI, dicom_value!(Str, sop_class.as_str())));
                rsp_cmd.put(DataElement::new(tags::COMMAND_FIELD, VR::US, dicom_value!(U16, [N_CREATE_RSP])));
                rsp_cmd.put(DataElement::new(tags::MESSAGE_ID_BEING_RESPONDED_TO, VR::US, dicom_value!(U16, [req_id])));
                rsp_cmd.put(DataElement::new(
                    tags::COMMAND_DATA_SET_TYPE,
                    VR::US,
                    dicom_value!(U16, [if rsp_data.is_some() { HAS_DATA_SET } else { NO_DATA_SET }]),
                ));
                rsp_cmd.put(DataElement::new(tags::STATUS, VR::US, dicom_value!(U16, [0u16])));
                rsp_cmd.put(DataElement::new(TAG_AFFECTED_SOP_INSTANCE_UID, VR::UI, dicom_value!(Str, inst_uid.as_str())));
                let _ = dimse::send_message(&mut assoc, msg.pc_id, &rsp_cmd, rsp_data.as_deref());
            }
            N_SET_RQ => {
                let sop_class = dimse::str_of(&msg.command, TAG_REQUESTED_SOP_CLASS_UID);
                let inst_uid = dimse::str_of(&msg.command, TAG_REQUESTED_SOP_INSTANCE_UID);
                if let Some(ref data) = msg.data
                    && let Ok(ds) = dimse::decode(data, &ts_uid)
                {
                    let pos = dimse::u16_of(&ds, TAG_IMAGE_BOX_POSITION).max(1);
                    let seq = ds
                        .element(TAG_BASIC_GRAYSCALE_IMAGE_SEQ)
                        .or_else(|_| ds.element(TAG_BASIC_COLOR_IMAGE_SEQ))
                        .ok();
                    if let Some(el) = seq
                        && let Some(item) = el.items().and_then(|it| it.first())
                    {
                        let h = dimse::u16_of(item, tags::ROWS) as u32;
                        let w = dimse::u16_of(item, tags::COLUMNS) as u32;
                        let spp = dimse::u16_of(item, tags::SAMPLES_PER_PIXEL).max(1);
                        if let Ok(px_el) = item.element(tags::PIXEL_DATA)
                            && let Ok(bytes) = px_el.to_bytes()
                            && w > 0
                            && h > 0
                        {
                            let rgb = if spp == 3 && bytes.len() >= (w * h * 3) as usize {
                                bytes[..(w * h * 3) as usize].to_vec()
                            } else if bytes.len() >= (w * h) as usize {
                                let mut out = Vec::with_capacity((w * h * 3) as usize);
                                for &g in &bytes[..(w * h) as usize] {
                                    out.extend_from_slice(&[g, g, g]);
                                }
                                out
                            } else {
                                Vec::new()
                            };
                            if !rgb.is_empty() {
                                boxes.insert(pos, (w, h, rgb));
                            }
                        }
                    }
                }
                let mut rsp_cmd = Obj::new_empty();
                rsp_cmd.put(DataElement::new(TAG_AFFECTED_SOP_CLASS_UID, VR::UI, dicom_value!(Str, sop_class.as_str())));
                rsp_cmd.put(DataElement::new(tags::COMMAND_FIELD, VR::US, dicom_value!(U16, [N_SET_RSP])));
                rsp_cmd.put(DataElement::new(tags::MESSAGE_ID_BEING_RESPONDED_TO, VR::US, dicom_value!(U16, [req_id])));
                rsp_cmd.put(DataElement::new(tags::COMMAND_DATA_SET_TYPE, VR::US, dicom_value!(U16, [NO_DATA_SET])));
                rsp_cmd.put(DataElement::new(tags::STATUS, VR::US, dicom_value!(U16, [0u16])));
                rsp_cmd.put(DataElement::new(TAG_AFFECTED_SOP_INSTANCE_UID, VR::UI, dicom_value!(Str, inst_uid.as_str())));
                let _ = dimse::send_message(&mut assoc, msg.pc_id, &rsp_cmd, None);
            }
            N_ACTION_RQ => {
                let sop_class = dimse::str_of(&msg.command, TAG_REQUESTED_SOP_CLASS_UID);
                let inst_uid = dimse::str_of(&msg.command, TAG_REQUESTED_SOP_INSTANCE_UID);
                if !boxes.is_empty()
                    && let Ok(saved_png) = render_received_film_png(cols, rows, &boxes, out_dir)
                {
                    printed.push(ReceivedFilmPrint {
                        calling_ae: calling_ae.clone(),
                        saved_png,
                        cols,
                        rows,
                        tile_count: boxes.len(),
                    });
                }
                let mut rsp_cmd = Obj::new_empty();
                rsp_cmd.put(DataElement::new(TAG_AFFECTED_SOP_CLASS_UID, VR::UI, dicom_value!(Str, sop_class.as_str())));
                rsp_cmd.put(DataElement::new(tags::COMMAND_FIELD, VR::US, dicom_value!(U16, [N_ACTION_RSP])));
                rsp_cmd.put(DataElement::new(tags::MESSAGE_ID_BEING_RESPONDED_TO, VR::US, dicom_value!(U16, [req_id])));
                rsp_cmd.put(DataElement::new(tags::COMMAND_DATA_SET_TYPE, VR::US, dicom_value!(U16, [NO_DATA_SET])));
                rsp_cmd.put(DataElement::new(tags::STATUS, VR::US, dicom_value!(U16, [0u16])));
                rsp_cmd.put(DataElement::new(TAG_AFFECTED_SOP_INSTANCE_UID, VR::UI, dicom_value!(Str, inst_uid.as_str())));
                let _ = dimse::send_message(&mut assoc, msg.pc_id, &rsp_cmd, None);
            }
            N_DELETE_RQ => {
                let sop_class = dimse::str_of(&msg.command, TAG_REQUESTED_SOP_CLASS_UID);
                let inst_uid = dimse::str_of(&msg.command, TAG_REQUESTED_SOP_INSTANCE_UID);
                let mut rsp_cmd = Obj::new_empty();
                rsp_cmd.put(DataElement::new(TAG_AFFECTED_SOP_CLASS_UID, VR::UI, dicom_value!(Str, sop_class.as_str())));
                rsp_cmd.put(DataElement::new(tags::COMMAND_FIELD, VR::US, dicom_value!(U16, [N_DELETE_RSP])));
                rsp_cmd.put(DataElement::new(tags::MESSAGE_ID_BEING_RESPONDED_TO, VR::US, dicom_value!(U16, [req_id])));
                rsp_cmd.put(DataElement::new(tags::COMMAND_DATA_SET_TYPE, VR::US, dicom_value!(U16, [NO_DATA_SET])));
                rsp_cmd.put(DataElement::new(tags::STATUS, VR::US, dicom_value!(U16, [0u16])));
                rsp_cmd.put(DataElement::new(TAG_AFFECTED_SOP_INSTANCE_UID, VR::UI, dicom_value!(Str, inst_uid.as_str())));
                let _ = dimse::send_message(&mut assoc, msg.pc_id, &rsp_cmd, None);
            }
            _ => {}
        }
    }
    Ok(printed)
}

/// Spawns a background DICOM Print SCP listener on `port`, saving each printed film sheet PNG into `out_dir`.
pub fn spawn_print_scp(
    port: u16,
    ae_title: String,
    out_dir: PathBuf,
    stop: Arc<AtomicBool>,
    tx: std::sync::mpsc::Sender<ReceivedFilmPrint>,
) -> Result<()> {
    let listener = TcpListener::bind(("0.0.0.0", port))
        .with_context(|| format!("Could not bind DICOM Print SCP on port {port}"))?;
    listener.set_nonblocking(true)?;
    std::thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let ae = ae_title.clone();
                    let dir = out_dir.clone();
                    let tx_c = tx.clone();
                    std::thread::spawn(move || {
                        if let Ok(prints) = serve_one_print_association(stream, &ae, &dir) {
                            for p in prints {
                                let _ = tx_c.send(p);
                            }
                        }
                    });
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(80));
                }
                Err(_) => break,
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dicom_print_scu_sends_film_sheet_to_print_scp_and_saves_png() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let out_dir = dir.path().to_path_buf();

        let scp_handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            serve_one_print_association(stream, "TEST_PRINTER", &out_dir).unwrap()
        });

        let cfg = DicomPrinterConfig {
            host: "127.0.0.1".into(),
            port,
            called_ae: "TEST_PRINTER".into(),
            calling_ae: "SEKHMETX".into(),
            copies: 1,
            film_size_id: "14INX17IN".into(),
            orientation: "PORTRAIT".into(),
            medium_type: "BLUE FILM".into(),
            color: false,
        };
        let tile1 = PrintTileImage {
            width: 32,
            height: 32,
            rgb: vec![180u8; 32 * 32 * 3],
        };
        let tile2 = PrintTileImage {
            width: 32,
            height: 32,
            rgb: vec![90u8; 32 * 32 * 3],
        };
        let sent = send_film_sheet(&cfg, 2, 1, &[tile1, tile2]).expect("DICOM Print SCU should succeed");
        assert_eq!(sent, 2);

        let received = scp_handle.join().unwrap();
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].cols, 2);
        assert_eq!(received[0].rows, 1);
        assert_eq!(received[0].tile_count, 2);
        assert!(received[0].saved_png.exists());
    }
}
