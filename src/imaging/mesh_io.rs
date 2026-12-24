// SPDX-License-Identifier: LGPL-3.0-only
//! Writing a 3D surface as OBJ, PLY or 3MF, besides STL (`super::stl`).
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-segment/src/mesh_io.rs` (`to_obj`, `to_ply`, `to_3mf`, `xml`,
//! and its tests). This file stays under Ruthos's licence. SekhmetX's surface
//! is a list of separate triangles; `IndexedMesh::from_triangles` merges their
//! shared corners first, as these formats expect.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

use anyhow::{bail, Result};

use super::stl::Triangle3D;

/// The formats a surface can be saved in, chosen by the file's extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshFormat {
    Stl,
    Obj,
    Ply,
    ThreeMf,
    Glb,
}

impl MeshFormat {
    pub fn of(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "stl" => Some(Self::Stl),
            "obj" => Some(Self::Obj),
            "ply" => Some(Self::Ply),
            "3mf" => Some(Self::ThreeMf),
            "glb" => Some(Self::Glb),
            _ => None,
        }
    }
}

/// Corner points and triangles indexing them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IndexedMesh {
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

impl IndexedMesh {
    /// Merge corners that are exactly the same point.
    pub fn from_triangles(tris: &[Triangle3D]) -> Self {
        let mut index: HashMap<[u32; 3], u32> = HashMap::new();
        let mut mesh = IndexedMesh::default();
        let mut id = |v: [f32; 3], mesh: &mut IndexedMesh| -> u32 {
            *index.entry(v.map(f32::to_bits)).or_insert_with(|| {
                mesh.vertices.push(v);
                (mesh.vertices.len() - 1) as u32
            })
        };
        for &(a, b, c) in tris {
            let t = [id(a, &mut mesh), id(b, &mut mesh), id(c, &mut mesh)];
            if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
                mesh.triangles.push(t);
            }
        }
        mesh
    }

    /// Back to separate triangles (for STL).
    pub fn to_triangles(&self) -> Vec<Triangle3D> {
        self.triangles
            .iter()
            .map(|t| (self.vertices[t[0] as usize], self.vertices[t[1] as usize], self.vertices[t[2] as usize]))
            .collect()
    }

    /// Wavefront OBJ: text, one line a vertex and one a triangle.
    pub fn to_obj(&self, note: &str, name: &str) -> Vec<u8> {
        let mut out = String::with_capacity(self.vertices.len() * 40 + self.triangles.len() * 24);
        for line in note.lines() {
            out.push_str(&format!("# {line}\n"));
        }
        out.push_str(&format!("o {}\n", one_line(name)));
        for v in &self.vertices {
            out.push_str(&format!("v {} {} {}\n", v[0], v[1], v[2]));
        }
        for t in &self.triangles {
            out.push_str(&format!("f {} {} {}\n", t[0] + 1, t[1] + 1, t[2] + 1));
        }
        out.into_bytes()
    }

    /// Binary PLY, each vertex coloured.
    pub fn to_ply(&self, note: &str, colour: [u8; 3]) -> Vec<u8> {
        let mut out = Vec::with_capacity(256 + self.vertices.len() * 15 + self.triangles.len() * 13);
        let mut header = String::from("ply\nformat binary_little_endian 1.0\n");
        for line in note.lines() {
            header.push_str(&format!("comment {line}\n"));
        }
        header.push_str(&format!(
            "element vertex {}\nproperty float x\nproperty float y\nproperty float z\n\
             property uchar red\nproperty uchar green\nproperty uchar blue\n\
             element face {}\nproperty list uchar int vertex_indices\nend_header\n",
            self.vertices.len(),
            self.triangles.len()
        ));
        out.extend_from_slice(header.as_bytes());
        for v in &self.vertices {
            for c in v {
                out.extend_from_slice(&c.to_le_bytes());
            }
            out.extend_from_slice(&colour);
        }
        for t in &self.triangles {
            out.push(3);
            for i in t {
                out.extend_from_slice(&(*i as i32).to_le_bytes());
            }
        }
        out
    }

    /// 3MF: a zip holding the model as XML, in millimetres, with its colour.
    pub fn to_3mf(&self, note: &str, name: &str, colour: [u8; 3]) -> Result<Vec<u8>> {
        let mut model = String::with_capacity(self.vertices.len() * 60 + self.triangles.len() * 50 + 1024);
        model.push_str(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <model unit=\"millimeter\" xml:lang=\"en-GB\" \
             xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n",
        );
        model.push_str(&format!(" <metadata name=\"Title\">{}</metadata>\n", xml(name)));
        model.push_str(&format!(" <metadata name=\"Description\">{}</metadata>\n", xml(note)));
        model.push_str(&format!(" <metadata name=\"Application\">SekhmetX {}</metadata>\n", env!("CARGO_PKG_VERSION")));
        model.push_str(" <resources>\n");
        model.push_str(&format!(
            "  <basematerials id=\"1\"><base name=\"{}\" displaycolor=\"#{:02X}{:02X}{:02X}\"/></basematerials>\n",
            xml(name),
            colour[0],
            colour[1],
            colour[2]
        ));
        model.push_str(&format!(
            "  <object id=\"2\" type=\"model\" pid=\"1\" pindex=\"0\" name=\"{}\">\n   <mesh>\n    <vertices>\n",
            xml(name)
        ));
        for v in &self.vertices {
            model.push_str(&format!("     <vertex x=\"{}\" y=\"{}\" z=\"{}\"/>\n", v[0], v[1], v[2]));
        }
        model.push_str("    </vertices>\n    <triangles>\n");
        for t in &self.triangles {
            model.push_str(&format!("     <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>\n", t[0], t[1], t[2]));
        }
        model.push_str(
            "    </triangles>\n   </mesh>\n  </object>\n </resources>\n <build><item objectid=\"2\"/></build>\n</model>\n",
        );
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (path, text) in [
            (
                "[Content_Types].xml",
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                 <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
                 <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
                 <Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\
                 </Types>\n",
            ),
            (
                "_rels/.rels",
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                 <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
                 <Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" \
                 Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\
                 </Relationships>\n",
            ),
            ("3D/3dmodel.model", model.as_str()),
        ] {
            zip.start_file(path, options)?;
            zip.write_all(text.as_bytes())?;
        }
        Ok(zip.finish()?.into_inner())
    }

    /// Binary glTF 2.0 (`.glb`) with smooth area-weighted vertex normals and PBR material.
    pub fn to_glb(&self, name: &str, colour: [u8; 3]) -> Vec<u8> {
        let mesh_name = one_line(name);
        let vcount = self.vertices.len();
        let icount = self.triangles.len() * 3;

        // Compute smooth area-weighted per-vertex normals and position bounds.
        let mut normals = vec![[0.0f32; 3]; vcount];
        let mut min_pos = [f32::INFINITY; 3];
        let mut max_pos = [f32::NEG_INFINITY; 3];
        for v in &self.vertices {
            for k in 0..3 {
                if v[k] < min_pos[k] {
                    min_pos[k] = v[k];
                }
                if v[k] > max_pos[k] {
                    max_pos[k] = v[k];
                }
            }
        }
        if vcount == 0 {
            min_pos = [0.0; 3];
            max_pos = [0.0; 3];
        }
        for &[i0, i1, i2] in &self.triangles {
            let a = self.vertices[i0 as usize];
            let b = self.vertices[i1 as usize];
            let c = self.vertices[i2 as usize];
            let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let n = [
                ab[1] * ac[2] - ab[2] * ac[1],
                ab[2] * ac[0] - ab[0] * ac[2],
                ab[0] * ac[1] - ab[1] * ac[0],
            ];
            for idx in [i0 as usize, i1 as usize, i2 as usize] {
                normals[idx][0] += n[0];
                normals[idx][1] += n[1];
                normals[idx][2] += n[2];
            }
        }
        for n in &mut normals {
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if len > 1e-12 {
                n[0] /= len;
                n[1] /= len;
                n[2] /= len;
            } else {
                *n = [0.0, 0.0, 1.0];
            }
        }

        let pos_bytes_len = vcount * 12;
        let norm_bytes_len = vcount * 12;
        let idx_bytes_len = icount * 4;
        let norm_offset = pos_bytes_len;
        let idx_offset = pos_bytes_len + norm_bytes_len;

        let mut bin = Vec::with_capacity(pos_bytes_len + norm_bytes_len + idx_bytes_len + 4);
        for v in &self.vertices {
            for c in v {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        for n in &normals {
            for c in n {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        for t in &self.triangles {
            for i in t {
                bin.extend_from_slice(&i.to_le_bytes());
            }
        }
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }

        let base_color = [
            colour[0] as f32 / 255.0,
            colour[1] as f32 / 255.0,
            colour[2] as f32 / 255.0,
            1.0f32,
        ];
        let json_val = if vcount > 0 && icount > 0 {
            serde_json::json!({
                "asset": {
                    "version": "2.0",
                    "generator": format!("SekhmetX {}", env!("CARGO_PKG_VERSION")),
                },
                "scene": 0,
                "scenes": [{ "nodes": [0] }],
                "nodes": [{ "mesh": 0, "name": mesh_name }],
                "materials": [{
                    "name": mesh_name,
                    "pbrMetallicRoughness": {
                        "baseColorFactor": base_color,
                        "metallicFactor": 0.05,
                        "roughnessFactor": 0.65,
                    },
                    "doubleSided": true,
                }],
                "meshes": [{
                    "name": mesh_name,
                    "primitives": [{
                        "attributes": { "POSITION": 0, "NORMAL": 1 },
                        "indices": 2,
                        "material": 0,
                    }],
                }],
                "buffers": [{ "byteLength": bin.len() }],
                "bufferViews": [
                    { "buffer": 0, "byteOffset": 0, "byteLength": pos_bytes_len, "target": 34962 },
                    { "buffer": 0, "byteOffset": norm_offset, "byteLength": norm_bytes_len, "target": 34962 },
                    { "buffer": 0, "byteOffset": idx_offset, "byteLength": idx_bytes_len, "target": 34963 },
                ],
                "accessors": [
                    {
                        "bufferView": 0,
                        "componentType": 5126,
                        "count": vcount,
                        "type": "VEC3",
                        "min": min_pos,
                        "max": max_pos,
                    },
                    {
                        "bufferView": 1,
                        "componentType": 5126,
                        "count": vcount,
                        "type": "VEC3",
                    },
                    {
                        "bufferView": 2,
                        "componentType": 5125,
                        "count": icount,
                        "type": "SCALAR",
                    },
                ],
            })
        } else {
            serde_json::json!({
                "asset": {
                    "version": "2.0",
                    "generator": format!("SekhmetX {}", env!("CARGO_PKG_VERSION")),
                },
                "scene": 0,
                "scenes": [{ "nodes": [] }],
            })
        };

        let mut json_bytes = serde_json::to_vec(&json_val).unwrap_or_default();
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }

        let has_bin = !bin.is_empty();
        let total_len = 12
            + 8
            + json_bytes.len()
            + if has_bin { 8 + bin.len() } else { 0 };
        let mut out = Vec::with_capacity(total_len);
        // GLB 12-byte header: magic "glTF", version 2, total length.
        out.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total_len as u32).to_le_bytes());
        // Chunk 0: JSON.
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        out.extend_from_slice(&json_bytes);
        // Chunk 1: BIN (when non-empty).
        if has_bin {
            out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
            out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
            out.extend_from_slice(&bin);
        }
        out
    }
}

fn one_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

fn xml(text: &str) -> String {
    one_line(text).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Write `tris` to `path` in the format its extension names.
/// Save a surface, keeping about `share` of its triangles (1 = all;
/// `super::decimate`). Returns how many triangles were written.
pub fn write_mesh(path: &Path, tris: &[Triangle3D], note: &str, name: &str, share: f64) -> Result<usize> {
    const BONE: [u8; 3] = [230, 220, 200];
    let Some(format) = MeshFormat::of(path) else {
        bail!("unknown 3D file type (use .stl, .obj, .ply, .3mf or .glb)");
    };
    if format == MeshFormat::Stl && share >= 1.0 {
        super::stl::write_binary_stl(path, tris)?;
        return Ok(tris.len());
    }
    let mut mesh = IndexedMesh::from_triangles(tris);
    mesh.decimate(share);
    if format == MeshFormat::Stl {
        super::stl::write_binary_stl(path, &mesh.to_triangles())?;
        return Ok(mesh.triangles.len());
    }
    let bytes = match format {
        MeshFormat::Obj => mesh.to_obj(note, name),
        MeshFormat::Ply => mesh.to_ply(note, BONE),
        MeshFormat::Glb => mesh.to_glb(name, BONE),
        _ => mesh.to_3mf(note, name, BONE)?,
    };
    std::fs::write(path, bytes)?;
    Ok(mesh.triangles.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tetrahedron as four separate triangles.
    fn tetra() -> Vec<Triangle3D> {
        let (a, b, c, d) = ([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 0.0, 10.0]);
        vec![(a, c, b), (a, b, d), (a, d, c), (b, c, d)]
    }

    /// Saving with fewer triangles writes fewer, in every format (STL too).
    #[test]
    fn fewer_triangles_on_request() {
        let vol = crate::imaging::stl::tests::sphere_volume(40, 15.0);
        let tris = crate::imaging::stl::extract_isosurface_triangles(&vol, 0.0, 64);
        let dir = tempfile::tempdir().unwrap();
        for ext in ["stl", "obj", "ply", "3mf", "glb"] {
            let path = dir.path().join(format!("ball.{ext}"));
            assert_eq!(write_mesh(&path, &tris, "", "Ball", 1.0).unwrap(), tris.len(), "{ext}");
            let n = write_mesh(&path, &tris, "", "Ball", 0.25).unwrap();
            assert!(n * 4 <= tris.len() + tris.len() / 50 && n > 8, "{ext}: {n} of {}", tris.len());
        }
        let stl = std::fs::metadata(dir.path().join("ball.stl")).unwrap().len() as usize;
        let n = write_mesh(&dir.path().join("ball.stl"), &tris, "", "Ball", 0.25).unwrap();
        assert_eq!(stl, 84 + 50 * n, "the STL holds the decimated triangles");
    }

    #[test]
    fn shared_corners_are_merged() {
        let m = IndexedMesh::from_triangles(&tetra());
        assert_eq!((m.vertices.len(), m.triangles.len()), (4, 4));
    }

    // Adapted from Ruthos mesh_io.rs tests: each format holds every point and triangle.
    #[test]
    fn every_format_holds_the_surface() {
        let m = IndexedMesh::from_triangles(&tetra());
        let obj = String::from_utf8(m.to_obj("note\nline two", "Bone")).unwrap();
        assert_eq!(obj.lines().filter(|l| l.starts_with("v ")).count(), 4);
        assert_eq!(obj.lines().filter(|l| l.starts_with("f ")).count(), 4);
        assert!(obj.starts_with("# note\n# line two\no Bone\n"));
        let ply = m.to_ply("note", [1, 2, 3]);
        let head = String::from_utf8_lossy(&ply[..ply.windows(10).position(|w| w == b"end_header").unwrap()]).to_string();
        assert!(head.contains("element vertex 4") && head.contains("element face 4"));
        let header_len = ply.windows(11).position(|w| w == b"end_header\n").unwrap() + 11;
        assert_eq!(ply.len() - header_len, 4 * 15 + 4 * 13);
        let three = m.to_3mf("a <note> & more", "Bone", [230, 220, 200]).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(three)).unwrap();
        let mut model = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("3D/3dmodel.model").unwrap(), &mut model).unwrap();
        assert_eq!(model.matches("<vertex ").count(), 4);
        assert_eq!(model.matches("<triangle ").count(), 4);
        assert!(model.contains("a &lt;note&gt; &amp; more") && model.contains("#E6DCC8"));

        // Verify binary glTF 2.0 (.glb) header, JSON chunk, and BIN chunk.
        let glb = m.to_glb("Bone", [230, 220, 200]);
        assert_eq!(&glb[0..4], b"glTF");
        assert_eq!(u32::from_le_bytes(glb[4..8].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize, glb.len());
        let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        assert_eq!(&glb[16..20], b"JSON");
        assert_eq!(json_len % 4, 0);
        let json: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
        assert_eq!(json["asset"]["version"], "2.0");
        assert_eq!(json["accessors"][0]["count"], 4);
        assert_eq!(json["accessors"][2]["count"], 12);
        let bin_hdr = 20 + json_len;
        let bin_len = u32::from_le_bytes(glb[bin_hdr..bin_hdr + 4].try_into().unwrap()) as usize;
        assert_eq!(&glb[bin_hdr + 4..bin_hdr + 8], b"BIN\0");
        assert_eq!(bin_len, 4 * 12 + 4 * 12 + 12 * 4);
        assert_eq!(bin_hdr + 8 + bin_len, glb.len());
    }

    #[test]
    fn the_extension_chooses_the_format() {
        assert_eq!(MeshFormat::of(Path::new("a/b.3MF")), Some(MeshFormat::ThreeMf));
        assert_eq!(MeshFormat::of(Path::new("x.obj")), Some(MeshFormat::Obj));
        assert_eq!(MeshFormat::of(Path::new("model.GLB")), Some(MeshFormat::Glb));
        assert_eq!(MeshFormat::of(Path::new("x.txt")), None);
    }
}
