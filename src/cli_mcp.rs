//! Model Context Protocol (MCP) stdio JSON-RPC 2.0 server & AI Agent DICOM toolkit.
//!
//! Inspired by `ThalesMMS/dicom-skill` and `ThalesMMS/dicom-viewer-mcp-app`:
//! Launch `sekhmetx --mcp` from any MCP-compatible AI client (Claude Desktop, Cursor,
//! Antigravity) to let AI agents inspect DICOM studies, render windowed PNG slices,
//! read metadata, test PACS C-ECHO, and run PS3.15 anonymization.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;

use serde_json::{json, Value};

use crate::dicom_index;
use crate::export::{anonymize_series, export_frame_png, AnonymizeOptions};
use crate::frame::load_frame;
use crate::imaging::Window;
use crate::net::{dimse, PacsNode, RetrieveMethod};

/// Handles one JSON-RPC 2.0 request and returns the JSON response (or `None` for notifications).
pub fn handle_mcp_request(req: &Value) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": "sekhmetx-dicom-mcp",
                "version": env!("CARGO_PKG_VERSION")
            }
        })),
        "notifications/initialized" => return None,
        "tools/list" => Ok(json!({
            "tools": [
                {
                    "name": "list_studies",
                    "description": "Scan a folder, DICOMDIR, or .zip archive and return structured study and series metadata.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "path": { "type": "string", "description": "Path to folder, DICOM file, or .zip archive" },
                            "anonymize": { "type": "boolean", "description": "Omit patient name and ID (default true)" }
                        },
                        "required": ["path"]
                    }
                },
                {
                    "name": "render_slice",
                    "description": "Render a DICOM slice to a PNG file using Horos window/level and optional CLUT.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "dicom_path": { "type": "string" },
                            "frame": { "type": "integer", "default": 0 },
                            "window_level": { "type": "number" },
                            "window_width": { "type": "number" },
                            "clut": { "type": "string", "default": "Grey Levels" },
                            "out_png": { "type": "string" }
                        },
                        "required": ["dicom_path", "out_png"]
                    }
                },
                {
                    "name": "dicom_metadata",
                    "description": "Read DICOM header tags from a file (optionally filtered by substring).",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "dicom_path": { "type": "string" },
                            "filter": { "type": "string", "default": "" }
                        },
                        "required": ["dicom_path"]
                    }
                },
                {
                    "name": "pacs_echo",
                    "description": "Run a DICOM DIMSE C-ECHO connectivity test against a PACS peer.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "host": { "type": "string" },
                            "port": { "type": "integer" },
                            "called_ae": { "type": "string" },
                            "local_ae": { "type": "string", "default": "SEKHMETX" }
                        },
                        "required": ["host", "port", "called_ae"]
                    }
                },
                {
                    "name": "anonymize_study",
                    "description": "De-identify all DICOM files in a folder using Horos-aligned PS3.15 rules.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "src_path": { "type": "string" },
                            "dst_dir": { "type": "string" }
                        },
                        "required": ["src_path", "dst_dir"]
                    }
                }
            ]
        })),
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match dispatch_tool(name, &args) {
                Ok(text) => Ok(json!({
                    "content": [{ "type": "text", "text": text }]
                })),
                Err(e) => Ok(json!({
                    "isError": true,
                    "content": [{ "type": "text", "text": format!("{e:#}") }]
                })),
            }
        }
        _ => Err(format!("unknown MCP method `{method}`")),
    };

    let id_val = id?;
    Some(match result {
        Ok(res) => json!({ "jsonrpc": "2.0", "id": id_val, "result": res }),
        Err(msg) => json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "error": { "code": -32601, "message": msg }
        }),
    })
}

fn dispatch_tool(name: &str, args: &Value) -> anyhow::Result<String> {
    match name {
        "list_studies" => {
            let path = PathBuf::from(args.get("path").and_then(|v| v.as_str()).unwrap_or(""));
            let anon = args.get("anonymize").and_then(|v| v.as_bool()).unwrap_or(true);
            let done = AtomicUsize::new(0);
            let total = AtomicUsize::new(0);
            let idx = dicom_index::scan(&[path], &done, &total);
            let studies: Vec<Value> = idx
                .studies
                .iter()
                .map(|st| {
                    let series: Vec<Value> = st
                        .series
                        .iter()
                        .map(|se| {
                            json!({
                                "number": se.number,
                                "modality": se.modality,
                                "description": se.description,
                                "slices": se.slices.len(),
                                "rows": se.rows,
                                "columns": se.columns,
                                "first_file": se.slices.first().map(|s| s.path.display().to_string()),
                            })
                        })
                        .collect();
                    json!({
                        "patient_name": if anon { "ANONYMIZED" } else { &st.patient_name },
                        "patient_id": if anon { "ANON" } else { &st.patient_id },
                        "date": if anon { "" } else { &st.date },
                        "description": st.description,
                        "series": series
                    })
                })
                .collect();
            Ok(serde_json::to_string_pretty(&json!({ "studies": studies }))?)
        }
        "render_slice" => {
            let dicom_path = PathBuf::from(args.get("dicom_path").and_then(|v| v.as_str()).unwrap_or(""));
            let out_png = PathBuf::from(args.get("out_png").and_then(|v| v.as_str()).unwrap_or(""));
            let frame_idx = args.get("frame").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let clut = args.get("clut").and_then(|v| v.as_str()).unwrap_or("Grey Levels");
            let frame = load_frame(&dicom_path, frame_idx)?;
            let w = match (
                args.get("window_level").and_then(|v| v.as_f64()),
                args.get("window_width").and_then(|v| v.as_f64()),
            ) {
                (Some(wl), Some(ww)) => Window::new(wl as f32, ww.max(1.0) as f32),
                _ => frame.default_window(),
            };
            export_frame_png(&frame, w, false, clut, None, &out_png)?;
            Ok(serde_json::to_string(&json!({
                "ok": true,
                "out_png": out_png.display().to_string(),
                "width": frame.width,
                "height": frame.height,
                "window_level": w.level,
                "window_width": w.width
            }))?)
        }
        "dicom_metadata" => {
            let dicom_path = PathBuf::from(args.get("dicom_path").and_then(|v| v.as_str()).unwrap_or(""));
            let filter = args
                .get("filter")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let obj = dicom_object::OpenFileOptions::new()
                .read_until(dicom_dictionary_std::tags::PIXEL_DATA)
                .open_file(&dicom_path)?;
            let mut tags_out = Vec::new();
            for elem in obj.iter() {
                let t = elem.header().tag;
                if t == dicom_dictionary_std::tags::PIXEL_DATA {
                    continue;
                }
                let tag_s = format!("{:04X},{:04X}", t.0, t.1);
                let val_s = elem.to_str().map(|s| s.into_owned()).unwrap_or_default();
                if filter.is_empty()
                    || tag_s.to_ascii_lowercase().contains(&filter)
                    || val_s.to_ascii_lowercase().contains(&filter)
                {
                    tags_out.push(json!({ "tag": tag_s, "vr": elem.vr().to_string(), "value": val_s }));
                }
            }
            Ok(serde_json::to_string_pretty(&tags_out)?)
        }
        "pacs_echo" => {
            let node = PacsNode {
                name: "MCP Peer".into(),
                host: args.get("host").and_then(|v| v.as_str()).unwrap_or("").into(),
                port: args.get("port").and_then(|v| v.as_u64()).unwrap_or(4242) as u16,
                ae_title: args.get("called_ae").and_then(|v| v.as_str()).unwrap_or("").into(),
                local_ae_title: args.get("local_ae").and_then(|v| v.as_str()).unwrap_or("SEKHMETX").into(),
                use_tls: false,
                retrieve_method: RetrieveMethod::CMove,
                activated: true,
                tls_settings: Default::default(),
            };
            let ms = dimse::c_echo(&node)?;
            Ok(serde_json::to_string(&json!({ "ok": true, "latency_ms": ms }))?)
        }
        "anonymize_study" => {
            let src = PathBuf::from(args.get("src_path").and_then(|v| v.as_str()).unwrap_or(""));
            let dst = PathBuf::from(args.get("dst_dir").and_then(|v| v.as_str()).unwrap_or(""));
            let done = AtomicUsize::new(0);
            let total = AtomicUsize::new(0);
            let idx = dicom_index::scan(&[src], &done, &total);
            let all_slices: Vec<_> = idx
                .studies
                .iter()
                .flat_map(|st| st.series.iter())
                .flat_map(|se| se.slices.iter().cloned())
                .collect();
            let opts = AnonymizeOptions { templates: crate::deid_mask::load_templates(), ..Default::default() };
            let copy = anonymize_series(&all_slices, &dst, &opts)?;
            let findings: Vec<_> = copy
                .findings
                .iter()
                .map(|f| json!({ "file": f.file, "attribute": f.path, "what": format!("{:?}", f.kind) }))
                .collect();
            Ok(serde_json::to_string(&json!({
                "ok": findings.is_empty(),
                "anonymized_files": copy.files.len(),
                "check_findings": findings,
            }))?)
        }
        other => anyhow::bail!("unknown tool `{other}`"),
    }
}

/// Runs the MCP server over stdin/stdout (newline-delimited JSON-RPC 2.0).
pub fn run_mcp_stdio() -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if let Some(resp) = handle_mcp_request(&req) {
            writeln!(stdout, "{resp}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_initialize_and_tools_list_return_valid_jsonrpc() {
        let init = handle_mcp_request(&json!({"jsonrpc":"2.0","id":1,"method":"initialize"})).unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "sekhmetx-dicom-mcp");

        let list = handle_mcp_request(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 5);
        assert!(tools.iter().any(|t| t["name"] == "render_slice"));
    }
}
