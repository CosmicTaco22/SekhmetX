//! How images are windowed and shown, ported from IsiX (Modules/IsiXImaging)
//! so RDicom behaves like Horos. Each file names the IsiX source it follows;
//! the tests are IsiX's own cases, translated.
//!
//! Ported from IsiX as of 13 Nov 2026 and reviewed against IsiX 6.0.4
//! (commit 80e6680199, 1 Dec 2026).

pub mod ai_models;
pub mod ai_review;
pub mod angio;
pub mod archive_compress;
pub mod bone_removal;
pub mod breast_mr;
pub mod cinematic;
pub mod clut;
pub mod clut_tables;
pub mod colour_flow;
pub mod convolution;
pub mod couinaud;
pub mod cpr;
pub mod decimate;
pub mod defaults;
pub mod dental_cbct;
pub mod dicom_seg;
pub mod drag;
pub mod dual_energy;
pub mod endoscopy;
pub mod fusion;
pub mod grow_seeds;
pub mod guided_measurements;
pub mod lesion_followup;
pub mod mammo_hanging;
pub mod mesh_io;
pub mod horos_vr_presets;
pub mod motion_correction;
pub mod mr_maps;
pub mod mr_quant;
pub mod nuclear_medicine;
pub mod pet_burden;
pub mod photometry;
pub mod pirads_lungrads;
pub mod presets;
pub mod radiograph_spacing;
pub mod rtstruct;
pub mod slab_scale;
pub mod smart_hanging;
pub mod specialty_measurements;
pub mod spine_stamp;
pub mod sr;
pub mod stenosis;
pub mod stl;
pub mod subtraction;
pub mod suv;
pub mod totalseg;
pub mod us_region;
pub mod voi_lut;
pub mod vr_presets;
pub mod window;

/// A window: `level` is the centre, `width` the span. level − width/2 shows
/// black and level + width/2 white.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub level: f32,
    pub width: f32,
}

impl Window {
    pub const fn new(level: f32, width: f32) -> Self {
        Self { level, width }
    }

    pub fn low(self) -> f32 {
        self.level - self.width / 2.0
    }

    pub fn high(self) -> f32 {
        self.level + self.width / 2.0
    }
}
