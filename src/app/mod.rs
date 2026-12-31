//! The viewer window: study/series browser on the left, Horos-style toolbar at
//! the top, and multi-series comparison viewports (`1×1` through `3×3`) with
//! synchronized scrolling, 3D cross-reference/scout lines, CLUTs, and
//! orientation edge markers in the center.

mod amm_view;
mod anon_review;
mod browser;
mod cpr_view;
mod guided_view;
mod metadata;
mod modals;
mod mpr_sync;
mod overlays;
mod photo_view;
mod film_view;
mod report_view;
mod share;
mod routing_view;
mod sr_export;
mod teaching_view;
mod viewport;
mod watch;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, ColorImage, FontId, Key, Pos2, Rect, Sense, Stroke,
    TextureHandle, TextureOptions, Vec2,
};

use crate::dicom_index::{self, Index, Series, SliceRef, Study};
use crate::frame::Frame;
use crate::geometry::{
    ImagePlaneCoordinates, OrientationLetters, PlaneGeometry, SlicePlaneParams,
};
use crate::gpu_view::{self, GpuInfo, ImageCallback, QuadUvMapping, VolumeMprCallback, VolumeVrCallback};
use crate::imaging::clut::{ColorLookupTable, ColourTableBook};
use crate::imaging::convolution::FACTORY_CONVOLUTIONS;
use crate::imaging::vr_presets::{TfStop, VrPreset};
use crate::imaging::{defaults, drag, presets, Window};
use crate::loader::{Job, Loader, SliceKey};
use crate::navigation::{
    ReferenceLines, SliceSynchronization, SliceSynchronizer, SynchronizableSlice,
    SynchronizationTarget, ViewportTiling,
};
use crate::roi::{
    self, RoiBoundingBox, RoiKind, RoiPlanarGeometry, RoiPoint, RoiSize, RoiSpline,
};
use crate::volume::{add3, dot3, scale3, sub3, MprPlane3D, RigidTransform3D, SlabMode, Volume3D};

const NUMBER_KEYS: [Key; 9] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
];

/// Memory budget for decoded slices across open 2D series.
const CACHE_BUDGET_BYTES: usize = 3072 * 1024 * 1024;
/// Temporary decoded `f32` frame ceiling for assembling a single 3D volume (~6,000 512×512 slices).
const MAX_VOLUME_ASSEMBLE_FRAMES_BYTES: usize = 6 * 1024 * 1024 * 1024;
/// Local scroll buffer kept around an active 2D/convolution viewport once its `Volume3D` is built.
const LOCAL_2D_KEEP_RADIUS: usize = 48;
const MAX_VIEWPORTS: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tool {
    WindowLevel,
    Scroll,
    Pan,
    Zoom,
    Rotate,
    Orbit3D,
    Length,
    Angle,
    CobbAngle,
    Arrow,
    Oval,
    Rect,
    Polygon,
    /// Open polygon: click points along a structure, double-click or Enter to finish.
    OpenPolygon,
    Pencil,
    Point,
    /// Curved MPR: click points along a structure, then Enter or double-click.
    CurvedPath,
    /// Painted mask / Brush ROI tool (IsiX 6.1.5). Hold Alt or toggle Erase to erase.
    Brush,
    /// Circular repulsor tool that pushes ROI contour vertices smoothly (IsiX 6.1.5).
    Repulsor,
    /// Click a bone on a CT slice to run undoable planar-margin 3D bone removal (IsiX 6.1.5).
    BoneRemoval,
}

/// What a library menu asked of albums and comments, applied after drawing.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum AlbumAction {
    /// Make an album (and put a study in it).
    Create(String, Option<String>),
    Delete(i64),
    /// Put a study in an album, or take it out.
    Member(i64, String, bool),
    EditComment(String),
    /// Open the smart-album window for a new one (`None`) or album `id`.
    EditSmart(Option<i64>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Measure {
    /// End points in unrotated image pixel coordinates.
    Length(Pos2, Pos2),
    /// Vertex in the middle, in unrotated image pixel coordinates.
    Angle(Pos2, Pos2, Pos2),
    /// Cobb angle between two line segments `(a1, b1)` and `(a2, b2)` in image pixel coordinates.
    Cobb(Pos2, Pos2, Pos2, Pos2),
    /// Arrow & text callout annotation (`tip` -> `tail`) in image pixel coordinates.
    Arrow { tip: Pos2, tail: Pos2, text: String },
    /// Oval / Ellipse ROI defined by two opposite bounding corners in image pixel coordinates.
    Oval(Pos2, Pos2),
    /// Rectangle ROI defined by two opposite corners in image pixel coordinates.
    Rect(Pos2, Pos2),
    /// Closed Polygon ROI defined by vertices in image pixel coordinates.
    Polygon(Vec<Pos2>),
    /// Closed Freehand / Pencil ROI defined by stroke points in image pixel coordinates.
    Pencil(Vec<Pos2>),
    /// Open polygon (polyline) whose length is measured along its vertices.
    OpenPolygon(Vec<Pos2>),
    /// Single-point 2D Probe ROI in image pixel coordinates.
    Point(Pos2),
    /// Cross-slice 3D length keeping exact clicked patient-space endpoints (mm).
    VolumeLength {
        a_lps: [f64; 3],
        b_lps: [f64; 3],
        series_uid: String,
        frame_of_reference_uid: String,
        position_revision: i32,
    },
    /// Cross-slice 3D open polygon / smooth path keeping exact clicked patient-space vertices (mm).
    VolumePath {
        points_lps: Vec<[f64; 3]>,
        smoothed: bool,
        series_uid: String,
        frame_of_reference_uid: String,
        position_revision: i32,
    },
    /// Painted mask / Brush ROI (`ROIBrushMask`) with structure name and RGB colour.
    Brush {
        name: String,
        mask: crate::roi::brush::RoiBrushMask,
        color: [u8; 3],
    },
}

/// Copied ROIs together with the geometric context of the image they were copied from.
#[derive(Clone)]
pub(crate) struct RoiClipboard {
    pub(crate) source: crate::roi::association::RoiCopyFrame,
    pub(crate) measures: Vec<Measure>,
}

impl Measure {
    /// True for cross-slice patient-space measurements (`VolumeLength` / `VolumePath`).
    pub(crate) fn is_volume_measure(&self) -> bool {
        matches!(self, Self::VolumeLength { .. } | Self::VolumePath { .. })
    }

    /// True when the shape has collapsed to nothing measurable: an oval or rectangle
    /// less than one pixel wide or high, a line shorter than one pixel, or a
    /// polygon with no area. Such a shape is never kept.
    pub(crate) fn is_degenerate(&self) -> bool {
        let tiny = |a: Pos2, b: Pos2| a.distance(b) < 1.0;
        match self {
            Measure::Length(a, b) => tiny(*a, *b),
            Measure::Arrow { tip, tail, .. } => tiny(*tip, *tail),
            Measure::Oval(a, b) | Measure::Rect(a, b) => (a.x - b.x).abs() < 1.0 || (a.y - b.y).abs() < 1.0,
            Measure::Angle(a, v, b) => tiny(*a, *v) || tiny(*v, *b),
            Measure::Cobb(a1, b1, a2, b2) => tiny(*a1, *b1) || tiny(*a2, *b2),
            Measure::Polygon(p) | Measure::Pencil(p) => {
                p.len() < 3 || {
                    let twice_area: f32 = (0..p.len())
                        .map(|i| {
                            let (u, v) = (p[i], p[(i + 1) % p.len()]);
                            u.x * v.y - v.x * u.y
                        })
                        .sum();
                    twice_area.abs() < 2.0
                }
            }
            Measure::OpenPolygon(p) => p.len() < 2 || p.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>() < 1.0,
            Measure::Point(_) => false,
            Measure::VolumeLength { a_lps, b_lps, .. } => {
                !crate::roi::patient_space::RoiPatientSpaceLength::new(*a_lps, *b_lps).is_valid()
            }
            Measure::VolumePath { points_lps, smoothed, .. } => {
                !crate::roi::patient_space::RoiPatientSpacePath::new(points_lps.clone(), *smoothed)
                    .is_valid()
            }
            Measure::Brush { mask, .. } => mask.is_empty(),
        }
    }

    /// Remaps this ROI from `src` frame geometry onto `dst` frame geometry for Paste.
    ///
    /// Returns `Some((remapped, kept_pixels))`, or `None` if a cross-slice patient-space
    /// measurement does not fit the target series/frame of reference.
    pub(crate) fn remap_for_paste(
        &self,
        src: &crate::roi::association::RoiCopyFrame,
        dst: &crate::roi::association::RoiCopyFrame,
    ) -> Option<(Self, bool)> {
        let mut kept_pixels = false;
        let mut map_pt = |p: Pos2| -> Pos2 {
            let (out, kept) =
                crate::roi::association::remap_pixel_point([p.x as f64, p.y as f64], src, dst);
            kept_pixels |= kept;
            pos2(out[0] as f32, out[1] as f32)
        };
        let mapped = match self {
            Self::Length(a, b) => Self::Length(map_pt(*a), map_pt(*b)),
            Self::Angle(a, v, b) => Self::Angle(map_pt(*a), map_pt(*v), map_pt(*b)),
            Self::Cobb(a1, b1, a2, b2) => {
                Self::Cobb(map_pt(*a1), map_pt(*b1), map_pt(*a2), map_pt(*b2))
            }
            Self::Arrow { tip, tail, text } => Self::Arrow {
                tip: map_pt(*tip),
                tail: map_pt(*tail),
                text: text.clone(),
            },
            Self::Oval(a, b) => Self::Oval(map_pt(*a), map_pt(*b)),
            Self::Rect(a, b) => Self::Rect(map_pt(*a), map_pt(*b)),
            Self::Polygon(pts) => Self::Polygon(pts.iter().copied().map(&mut map_pt).collect()),
            Self::Pencil(pts) => Self::Pencil(pts.iter().copied().map(&mut map_pt).collect()),
            Self::OpenPolygon(pts) => {
                Self::OpenPolygon(pts.iter().copied().map(&mut map_pt).collect())
            }
            Self::Point(p) => Self::Point(map_pt(*p)),
            Self::VolumeLength {
                a_lps,
                b_lps,
                series_uid,
                frame_of_reference_uid,
                position_revision,
            } => {
                if !crate::roi::association::pasted_volume_measure_fits(
                    Some(series_uid.as_str()),
                    Some(frame_of_reference_uid.as_str()),
                    Some(dst.series_uid.as_str()),
                    dst.frame_of_reference_uid.as_deref(),
                ) {
                    return None;
                }
                Self::VolumeLength {
                    a_lps: *a_lps,
                    b_lps: *b_lps,
                    series_uid: dst.series_uid.clone(),
                    frame_of_reference_uid: dst.frame_of_reference_uid.clone().unwrap_or_default(),
                    position_revision: *position_revision,
                }
            }
            Self::VolumePath {
                points_lps,
                smoothed,
                series_uid,
                frame_of_reference_uid,
                position_revision,
            } => {
                if !crate::roi::association::pasted_volume_measure_fits(
                    Some(series_uid.as_str()),
                    Some(frame_of_reference_uid.as_str()),
                    Some(dst.series_uid.as_str()),
                    dst.frame_of_reference_uid.as_deref(),
                ) {
                    return None;
                }
                Self::VolumePath {
                    points_lps: points_lps.clone(),
                    smoothed: *smoothed,
                    series_uid: dst.series_uid.clone(),
                    frame_of_reference_uid: dst.frame_of_reference_uid.clone().unwrap_or_default(),
                    position_revision: *position_revision,
                }
            }
            Self::Brush { name, mask, color } => {
                let mut m = mask.clone();
                let tl = map_pt(pos2(m.up_left_x as f32, m.up_left_y as f32));
                m.up_left_x = tl.x.round() as i32;
                m.up_left_y = tl.y.round() as i32;
                Self::Brush {
                    name: name.clone(),
                    mask: m,
                    color: *color,
                }
            }
        };
        Some((mapped, kept_pixels))
    }

    /// Mirrors a 2D ROI left-to-right across the vertical midline of an image of width `image_width`
    /// (`x -> (image_width - 1) - x`). Returns `None` for cross-slice 3D patient-space measures.
    pub(crate) fn mirror_horizontal(&self, image_width: u32) -> Option<Self> {
        if image_width < 2 {
            return None;
        }
        let max_x = (image_width - 1) as f32;
        let flip = |p: Pos2| pos2(max_x - p.x, p.y);
        let mirrored = match self {
            Self::Length(a, b) => Self::Length(flip(*a), flip(*b)),
            Self::Angle(a, v, b) => Self::Angle(flip(*a), flip(*v), flip(*b)),
            Self::Cobb(a1, b1, a2, b2) => {
                Self::Cobb(flip(*a1), flip(*b1), flip(*a2), flip(*b2))
            }
            Self::Arrow { tip, tail, text } => Self::Arrow {
                tip: flip(*tip),
                tail: flip(*tail),
                text: text.clone(),
            },
            Self::Oval(a, b) => Self::Oval(flip(*a), flip(*b)),
            Self::Rect(a, b) => Self::Rect(flip(*a), flip(*b)),
            Self::Polygon(pts) => Self::Polygon(pts.iter().copied().map(flip).collect()),
            Self::Pencil(pts) => Self::Pencil(pts.iter().copied().map(flip).collect()),
            Self::OpenPolygon(pts) => Self::OpenPolygon(pts.iter().copied().map(flip).collect()),
            Self::Point(p) => Self::Point(flip(*p)),
            Self::Brush { name, mask, color } => {
                if mask.is_empty() || mask.width <= 0 || mask.height <= 0 {
                    return None;
                }
                let mut m = mask.clone();
                m.up_left_x = (image_width as i32) - (mask.up_left_x + mask.width);
                let w = mask.width as usize;
                for row in m.buffer.chunks_exact_mut(w) {
                    row.reverse();
                }
                Self::Brush {
                    name: name.clone(),
                    mask: m,
                    color: *color,
                }
            }
            Self::VolumeLength { .. } | Self::VolumePath { .. } => return None,
        };
        Some(mirrored)
    }

    pub(crate) fn to_persisted(&self) -> crate::db::PersistedMeasure {
        match self {
            Self::Length(a, b) => crate::db::PersistedMeasure::Length([a.x, a.y], [b.x, b.y]),
            Self::Angle(a, v, b) => {
                crate::db::PersistedMeasure::Angle([a.x, a.y], [v.x, v.y], [b.x, b.y])
            }
            Self::Cobb(a1, b1, a2, b2) => crate::db::PersistedMeasure::Cobb(
                [a1.x, a1.y],
                [b1.x, b1.y],
                [a2.x, a2.y],
                [b2.x, b2.y],
            ),
            Self::Arrow { tip, tail, text } => crate::db::PersistedMeasure::Arrow {
                tip: [tip.x, tip.y],
                tail: [tail.x, tail.y],
                text: text.clone(),
            },
            Self::Oval(a, b) => crate::db::PersistedMeasure::Oval([a.x, a.y], [b.x, b.y]),
            Self::Rect(a, b) => crate::db::PersistedMeasure::Rect([a.x, a.y], [b.x, b.y]),
            Self::OpenPolygon(pts) => {
                crate::db::PersistedMeasure::OpenPolygon(pts.iter().map(|p| [p.x, p.y]).collect())
            }
            Self::Polygon(pts) => {
                crate::db::PersistedMeasure::Polygon(pts.iter().map(|p| [p.x, p.y]).collect())
            }
            Self::Pencil(pts) => {
                crate::db::PersistedMeasure::Pencil(pts.iter().map(|p| [p.x, p.y]).collect())
            }
            Self::Point(p) => crate::db::PersistedMeasure::Point([p.x, p.y]),
            Self::VolumeLength {
                a_lps,
                b_lps,
                series_uid,
                frame_of_reference_uid,
                position_revision,
            } => crate::db::PersistedMeasure::VolumeLength {
                a_lps: *a_lps,
                b_lps: *b_lps,
                series_uid: series_uid.clone(),
                frame_of_reference_uid: frame_of_reference_uid.clone(),
                position_revision: *position_revision,
            },
            Self::VolumePath {
                points_lps,
                smoothed,
                series_uid,
                frame_of_reference_uid,
                position_revision,
            } => crate::db::PersistedMeasure::VolumePath {
                points_lps: points_lps.clone(),
                smoothed: *smoothed,
                series_uid: series_uid.clone(),
                frame_of_reference_uid: frame_of_reference_uid.clone(),
                position_revision: *position_revision,
            },
            Self::Brush { name, mask, color } => crate::db::PersistedMeasure::Brush {
                name: name.clone(),
                color: *color,
                runs: mask.horizontal_runs(),
            },
        }
    }

    pub(crate) fn from_persisted(pm: crate::db::PersistedMeasure) -> Self {
        match pm {
            crate::db::PersistedMeasure::Length(a, b) => {
                Self::Length(pos2(a[0], a[1]), pos2(b[0], b[1]))
            }
            crate::db::PersistedMeasure::Angle(a, v, b) => {
                Self::Angle(pos2(a[0], a[1]), pos2(v[0], v[1]), pos2(b[0], b[1]))
            }
            crate::db::PersistedMeasure::Cobb(a1, b1, a2, b2) => Self::Cobb(
                pos2(a1[0], a1[1]),
                pos2(b1[0], b1[1]),
                pos2(a2[0], a2[1]),
                pos2(b2[0], b2[1]),
            ),
            crate::db::PersistedMeasure::Arrow { tip, tail, text } => Self::Arrow {
                tip: pos2(tip[0], tip[1]),
                tail: pos2(tail[0], tail[1]),
                text,
            },
            crate::db::PersistedMeasure::Oval(a, b) => {
                Self::Oval(pos2(a[0], a[1]), pos2(b[0], b[1]))
            }
            crate::db::PersistedMeasure::Rect(a, b) => {
                Self::Rect(pos2(a[0], a[1]), pos2(b[0], b[1]))
            }
            crate::db::PersistedMeasure::Polygon(pts) => {
                Self::Polygon(pts.into_iter().map(|p| pos2(p[0], p[1])).collect())
            }
            crate::db::PersistedMeasure::OpenPolygon(pts) => {
                Self::OpenPolygon(pts.into_iter().map(|p| pos2(p[0], p[1])).collect())
            }
            crate::db::PersistedMeasure::Pencil(pts) => {
                Self::Pencil(pts.into_iter().map(|p| pos2(p[0], p[1])).collect())
            }
            crate::db::PersistedMeasure::Point(p) => Self::Point(pos2(p[0], p[1])),
            crate::db::PersistedMeasure::VolumeLength {
                a_lps,
                b_lps,
                series_uid,
                frame_of_reference_uid,
                position_revision,
            } => Self::VolumeLength {
                a_lps,
                b_lps,
                series_uid,
                frame_of_reference_uid,
                position_revision,
            },
            crate::db::PersistedMeasure::VolumePath {
                points_lps,
                smoothed,
                series_uid,
                frame_of_reference_uid,
                position_revision,
            } => Self::VolumePath {
                points_lps,
                smoothed,
                series_uid,
                frame_of_reference_uid,
                position_revision,
            },
            crate::db::PersistedMeasure::Brush { name, color, runs } => Self::Brush {
                name: if name.is_empty() {
                    "Brush".to_string()
                } else {
                    name
                },
                mask: crate::roi::brush::RoiBrushMask::from_horizontal_runs(&runs),
                color: if color == [0, 0, 0] {
                    crate::roi::brush::RoiFromMask::colour_rgb8(0)
                } else {
                    color
                },
            },
        }
    }
}

struct Scan {
    rx: Receiver<Index>,
    done: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
}

#[derive(PartialEq, Clone)]
struct RenderKey {
    key: SliceKey,
    center: u64,
    width: u64,
    invert: bool,
    clut_name: Option<String>,
    convolution_idx: Option<usize>,
}

/// Per-viewport PET-CT / multi-modality 2D fusion overlay state.
pub(crate) struct FusionOverlayState {
    pub(crate) enabled: bool,
    /// `(study_idx, series_idx)` of the overlaid functional/secondary series.
    pub(crate) series: Option<(usize, usize)>,
    /// IsiX `FusionBlend` (alpha ramp mode `0..=5` and factor `-256..=256`).
    pub(crate) blend: crate::imaging::fusion::FusionBlend,
    /// Name of the CLUT in `ColourTableBook` (defaults to `"PET"`).
    pub(crate) clut_name: String,
    /// Optional window override for the fused series (`None` = frame default).
    pub(crate) window: Option<Window>,
    pub(crate) texture: Option<TextureHandle>,
    /// Fused slice, view plane (hash), blend mode, factor, CLUT, window bits.
    pub(crate) tex_key: Option<(SliceKey, u64, i32, i32, String, u32, u32)>,
    /// The fused series resampled along the viewport's plane, by plane hash.
    pub(crate) resliced: Option<(u64, Arc<Frame>)>,
}

impl Default for FusionOverlayState {
    fn default() -> Self {
        Self {
            enabled: false,
            series: None,
            blend: crate::imaging::fusion::FusionBlend {
                mode: 0,
                factor: 0.0,
                factor_at_drag_start: 0.0,
            },
            clut_name: "PET".to_string(),
            window: None,
            texture: None,
            tex_key: None,
            resliced: None,
        }
    }
}

/// State of a single 2D comparison viewport cell.
pub(crate) struct ViewportCell {
    pub(crate) selected: Option<(usize, usize)>,
    pub(crate) slice: usize,
    /// User-chosen window (`None` = series default).
    pub(crate) window: Option<Window>,
    /// Default window captured from the series' reference (middle) slice.
    pub(crate) series_default: Option<Window>,
    pub(crate) clut_name: String,
    /// Optional 2D spatial convolution filter index into `FACTORY_CONVOLUTIONS`.
    pub(crate) convolution_idx: Option<usize>,
    pub(crate) conv_cached: Option<(SliceKey, usize, Arc<Frame>, SliceKey)>,
    pub(crate) invert: bool,
    pub(crate) zoom: f32,
    pub(crate) pan: Vec2,
    pub(crate) rotation: f32,
    pub(crate) x_flipped: bool,
    pub(crate) y_flipped: bool,
    pub(crate) wheel_accum: f32,
    pub(crate) mpr_enabled: bool,
    pub(crate) mpr_auto_applied: bool,
    pub(crate) mpr_plane: Option<MprPlane3D>,
    pub(crate) mpr_cached: Option<(MprPlane3D, Arc<Frame>, SliceKey)>,
    pub(crate) vr_enabled: bool,
    pub(crate) vr_yaw: f32,
    pub(crate) vr_pitch: f32,
    pub(crate) vr_mip: bool,
    pub(crate) vr_preset: VrPreset,
    /// A Horos preset chosen from the menu (`crate::imaging::horos_vr_presets`), by name.
    pub(crate) vr_horos: Option<&'static str>,
    pub(crate) vr_shift: f32,
    pub(crate) vr_custom_stops: Vec<TfStop>,
    pub(crate) vr_shading: bool,
    pub(crate) vr_cinematic: bool,
    pub(crate) vr_cinematic_sample: u32,
    pub(crate) vr_cinematic_scene_key: u64,
    pub(crate) vr_ambient: f32,
    pub(crate) vr_diffuse: f32,
    pub(crate) vr_specular: f32,
    pub(crate) vr_clip_min: [f32; 3],
    pub(crate) vr_clip_max: [f32; 3],
    /// Scissors: what has been cut away in 3D, and earlier states for Undo.
    pub(crate) vr_sculpt: Option<Arc<crate::sculpt::SculptMask>>,
    pub(crate) vr_sculpt_undo: Vec<Arc<crate::sculpt::SculptMask>>,
    pub(crate) vr_bg_color: [f32; 3],
    pub(crate) link_group: u8,
    pub(crate) fusion: FusionOverlayState,
    /// In-viewport slice mosaic / lightbox grid (`1` = single slice, `2` = 2×2, `3` = 3×3, `4` = 4×4).
    pub(crate) mosaic_grid: u8,
    mpr_seq: usize,
    texture: Option<TextureHandle>,
    rendered: Option<RenderKey>,
    last_gpu: Option<(Arc<Frame>, SliceKey)>,
}

impl ViewportCell {
    fn new(_id: usize) -> Self {
        Self {
            selected: None,
            slice: 0,
            window: None,
            series_default: None,
            clut_name: ColourTableBook::NONE_TITLE.to_string(),
            convolution_idx: None,
            conv_cached: None,
            invert: false,
            zoom: 1.0,
            pan: Vec2::ZERO,
            rotation: 0.0,
            x_flipped: false,
            y_flipped: false,
            wheel_accum: 0.0,
            mpr_enabled: false,
            mpr_auto_applied: false,
            mpr_plane: None,
            mpr_cached: None,
            vr_enabled: false,
            vr_yaw: 0.55,
            vr_pitch: -0.25,
            vr_mip: false,
            vr_preset: VrPreset::Default,
            vr_horos: None,
            vr_shift: 0.0,
            vr_custom_stops: VrPreset::Default.default_stops(),
            vr_shading: true,
            vr_cinematic: false,
            vr_cinematic_sample: 0,
            vr_cinematic_scene_key: 0,
            vr_ambient: 0.28,
            vr_diffuse: 0.72,
            vr_specular: 0.35,
            vr_clip_min: [0.0, 0.0, 0.0],
            vr_clip_max: [1.0, 1.0, 1.0],
            vr_sculpt: None,
            vr_sculpt_undo: Vec::new(),
            vr_bg_color: [0.02, 0.02, 0.03],
            link_group: 0,
            fusion: FusionOverlayState::default(),
            mosaic_grid: 1,
            mpr_seq: 0,
            texture: None,
            rendered: None,
            last_gpu: None,
        }
    }

    pub(crate) fn reset_view(&mut self) {
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.rotation = 0.0;
        self.x_flipped = false;
        self.y_flipped = false;
        self.vr_yaw = 0.55;
        self.vr_pitch = -0.25;
        self.mosaic_grid = 1;
    }

    fn reset_series_state(&mut self, sel: Option<(usize, usize)>) {
        self.selected = sel;
        self.slice = 0;
        self.window = None;
        self.series_default = None;
        self.clut_name = ColourTableBook::NONE_TITLE.to_string();
        self.convolution_idx = None;
        self.conv_cached = None;
        self.invert = false;
        self.reset_view();
        self.mpr_enabled = false;
        self.mpr_auto_applied = false;
        self.mpr_plane = None;
        self.mpr_cached = None;
        self.vr_shift = 0.0;
        self.fusion = FusionOverlayState::default();
        self.rendered = None;
        self.last_gpu = None;
        self.wheel_accum = 0.0;
    }

    fn active_clut_name(&self) -> Option<&str> {
        if ColourTableBook::is_grey_levels_name(&self.clut_name) {
            None
        } else {
            Some(self.clut_name.as_str())
        }
    }

    pub(crate) fn reset_clut(&mut self) {
        self.clut_name = ColourTableBook::NONE_TITLE.to_string();
        self.convolution_idx = None;
        self.conv_cached = None;
    }

    fn effective_invert(&self) -> bool {
        self.invert
    }
}

pub(crate) enum PacsBgResult {
    Qido(Result<Vec<crate::net::StudyQueryResult>, String>),
    Wado(Result<(PathBuf, usize), String>),
    Echo(Result<u128, String>),
    Find(Result<Vec<crate::net::StudyQueryResult>, String>),
    Store(Result<crate::net::pacs_ops::Sent, String>),
    Retrieved(Result<(PathBuf, crate::net::pacs_ops::Retrieved), String>),
    /// A study's series (study UID).
    Series(String, Result<Vec<crate::net::pacs_ops::SeriesResult>, String>),
    Committed(Result<String, String>),
    Worklist(Result<Vec<crate::net::pacs_ops::WorkItem>, String>),
    /// A routing problem to show.
    Routing(String),
    /// A folder an automatic search retrieved into.
    AutoRetrieved(PathBuf),
    ScpReceived(PathBuf, usize),
    /// Remote prior studies discovered in background PACS / DICOMweb prefetch.
    PrefetchFound {
        for_study_uid: String,
        priors: Vec<crate::net::prefetch::RemotePriorStudy>,
    },
    /// One remote prior study finished downloading.
    PrefetchRetrieved {
        study_uid: String,
        res: Result<(PathBuf, usize), String>,
    },
}

pub(crate) enum TotalSegBgResult {
    Progress(String),
    Segmented(Result<crate::imaging::totalseg::AnatomyOverlay, String>),
    PackInstalled(crate::imaging::ai_models::AiModelPack, Result<PathBuf, String>),
    PackSegmented(
        crate::imaging::ai_models::AiModelPack,
        Result<
            (
                crate::imaging::totalseg::AnatomyOverlay,
                Vec<crate::imaging::ai_review::AiFinding>,
            ),
            String,
        >,
    ),
}

/// One study row offered in the Remove Study confirmation dialog when the same patient
/// has multiple unprotected studies in the local library.
#[derive(Debug, Clone)]
pub(crate) struct RemovePatientStudyOption {
    pub(crate) uid: String,
    pub(crate) label: String,
    pub(crate) date: String,
    pub(crate) is_target: bool,
    pub(crate) checked: bool,
}

/// Persistent 3D patient-space landmark (inspired by 3D Slicer Markups),
/// rendered simultaneously across 2D slices, Orthogonal/Oblique MPR, and 3D VR.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Markup3D {
    pub(crate) study_uid: String,
    pub(crate) label: String,
    pub(crate) lps: [f64; 3],
    pub(crate) color: [u8; 3],
}

pub type SeriesPair = ((usize, usize), (usize, usize));
type LeaderSyncInfo = (
    (usize, usize),
    [f32; 9],
    SynchronizableSlice,
    SynchronizableSlice,
    Option<[f32; 3]>,
    Option<String>,
);

/// Four-level viewport corner overlay detail cycle:
/// Full → Minimal → Anonymized (no PHI) → Off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AnnotationLevel {
    #[default]
    Full,
    Minimal,
    Anonymized,
    Off,
}

impl AnnotationLevel {
    pub const ALL: [Self; 4] = [Self::Full, Self::Minimal, Self::Anonymized, Self::Off];

    pub fn next(self) -> Self {
        match self {
            Self::Full => Self::Minimal,
            Self::Minimal => Self::Anonymized,
            Self::Anonymized => Self::Off,
            Self::Off => Self::Full,
        }
    }

    pub fn shows_any(self) -> bool {
        self != Self::Off
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Full => crate::i18n::l("Full", "Completo"),
            Self::Minimal => crate::i18n::l("Minimal", "Mínimo"),
            Self::Anonymized => crate::i18n::l("Anonymized (no PHI)", "Anonimizado (sin PHI)"),
            Self::Off => crate::i18n::l("Off", "Oculto"),
        }
    }
}

impl ViewerApp {
    pub(crate) fn set_annotation_level(&mut self, level: AnnotationLevel) {
        self.annotation_level = level;
        self.show_annotations = level.shows_any();
    }

    pub(crate) fn cycle_annotation_level(&mut self) {
        let next = self.annotation_level.next();
        self.set_annotation_level(next);
        self.message = Some(format!(
            "{}: {}",
            crate::i18n::l("Overlays", "Anotaciones"),
            next.label()
        ));
    }
}

#[cfg(test)]
mod annotation_level_tests {
    use super::AnnotationLevel;

    #[test]
    fn cycles_four_annotation_levels_and_reports_visibility() {
        let l0 = AnnotationLevel::Full;
        assert!(l0.shows_any());
        let l1 = l0.next();
        assert_eq!(l1, AnnotationLevel::Minimal);
        assert!(l1.shows_any());
        let l2 = l1.next();
        assert_eq!(l2, AnnotationLevel::Anonymized);
        assert!(l2.shows_any());
        let l3 = l2.next();
        assert_eq!(l3, AnnotationLevel::Off);
        assert!(!l3.shows_any());
        assert_eq!(l3.next(), AnnotationLevel::Full);
    }
}

pub(crate) struct ViewerApp {
    index: Option<Index>,
    scan: Option<Scan>,
    /// A Horos library being read in the background (`crate::horos_import`).
    horos_rx: Option<std::sync::mpsc::Receiver<Result<crate::horos_import::HorosCatalog, String>>>,
    scan_gen: u64,
    pub(crate) message: Option<String>,

    pub(crate) tiling: ViewportTiling,
    pub(crate) maximized_viewport: Option<usize>,
    pub(crate) viewports: Vec<ViewportCell>,
    pub(crate) active_viewport: usize,
    pub(crate) sync_mode: SliceSynchronization,
    pub(crate) link_zoom: bool,
    pub(crate) link_zoom_same_size: bool,
    pub(crate) link_wl: bool,
    pub(crate) link_cut: bool,
    pub(crate) compare_link_wl: bool,
    pub(crate) compare_vp_selected: Vec<bool>,
    /// Interactive click-to-pick mode for choosing which viewports to link and compare.
    pub(crate) compare_pick_mode: bool,
    pub(crate) show_reference_lines: bool,
    pub(crate) show_annotations: bool,
    pub(crate) annotation_level: AnnotationLevel,

    loader: Loader,
    cache: HashMap<SliceKey, Arc<Frame>>,
    failed: HashMap<SliceKey, String>,
    sr_cache: HashMap<PathBuf, Option<(String, Option<crate::imaging::sr::GspsState>)>>,
    keep_radius: usize,
    volumes: HashMap<(usize, usize), Arc<Volume3D>>,
    volume_errors: HashMap<(usize, usize), crate::volume::VolumeError>,
    registrations: HashMap<SeriesPair, RigidTransform3D>,
    registrations_in_flight: std::collections::HashSet<SeriesPair>,
    /// Pairs aligned by hand with Lock 3D Sync; a background registration never replaces them.
    pub(crate) locked_pairs: std::collections::HashSet<SeriesPair>,
    reg_tx: std::sync::mpsc::Sender<(SeriesPair, RigidTransform3D)>,
    reg_rx: Receiver<(SeriesPair, RigidTransform3D)>,
    thumbnails: HashMap<(u64, usize, usize), TextureHandle>,
    /// Thumbnails whose image shows colour Doppler (`crate::imaging::colour_flow`).
    pub(crate) thumb_colour_flow: std::collections::HashSet<(u64, usize, usize)>,
    thumbnails_queued: std::collections::HashSet<(u64, usize, usize)>,
    browser_search: String,
    browser_modality: String,

    pub(crate) presets: presets::Catalog,
    /// A window/level drag in progress: `(viewport_id, start_pos, drag_state)`.
    wl_drag: Option<(usize, Pos2, drag::Drag)>,
    /// A slice-scroll drag in progress: `(viewport_id, start_y, start_slice)`.
    scroll_drag: Option<(usize, f32, usize)>,
    /// An in-plane rotation drag in progress: `(viewport_id, start_angle_deg, initial_rotation_deg)`.
    rot_drag: Option<(usize, f32, f32)>,
    /// A 3D MPR orbit drag in progress: `(viewport_id, last_pos)`.
    orbit_drag: Option<(usize, Pos2)>,
    /// Visual & 3D pivot anchor for `Tool::Orbit3D`: `(viewport_id, anchor_screen_pos, anchor_lps)`.
    orbit_anchor: Option<(usize, Pos2, [f64; 3])>,
    gpu: Option<GpuInfo>,
    pub(crate) tool: Tool,

    pub(crate) measures: HashMap<(PathBuf, u32), Vec<Measure>>,
    pub(crate) roi_callout_offsets: HashMap<(PathBuf, u32, usize), Vec2>,
    pub(crate) callout_drag: Option<((PathBuf, u32, usize), Pos2)>,
    pub(crate) callout_hit_rects: Vec<((PathBuf, u32, usize), Rect)>,
    pub(crate) prev_callout_hit_rects: Vec<((PathBuf, u32, usize), Rect)>,
    pub(crate) key_images: std::collections::HashSet<(PathBuf, u32)>,
    /// Cine loop trims by series UID (`crate::loop_trim`, from Ruthos).
    pub(crate) loop_trims: HashMap<String, crate::loop_trim::LoopTrim>,
    /// The user's albums and smart albums (from Ruthos/Horos).
    pub(crate) albums: Vec<crate::db::Album>,
    /// The smart-album window: (album being changed, name, rule).
    pub(crate) smart_album_edit: Option<(Option<i64>, String, crate::smart_album::SmartRule)>,
    /// The review of an anonymized copy whose check found something.
    pub(crate) anon_review: Option<anon_review::AnonReview>,
    /// The teaching-case window.
    pub(crate) teaching_form: Option<teaching_view::TeachingForm>,
    /// Study comments by study UID.
    pub(crate) study_comments: HashMap<String, String>,
    pub(crate) study_statuses: HashMap<String, crate::db::StudyStatus>,
    pub(crate) protected_studies: std::collections::HashSet<String>,
    pub(crate) hidden_series: std::collections::HashSet<String>,
    pub(crate) study_worklist: HashMap<String, crate::db::WorklistEntry>,
    pub(crate) study_pdfs: HashMap<String, Vec<crate::db::AttachedPdf>>,
    pub(crate) deadline_edit_target: Option<String>,
    pub(crate) deadline_edit_text: String,
    pub(crate) extra_storage_dirs: Vec<PathBuf>,
    pub(crate) last_saved_window_layout: Option<crate::settings::WindowLayout>,
    pub(crate) last_layout_save_at: Instant,
    /// The name being typed for a new album.
    pub(crate) new_album_name: Option<String>,
    /// The study the album being named will start with.
    pub(crate) new_album_for: Option<String>,
    /// The study whose comment is being edited, and the text.
    pub(crate) comment_edit: Option<(String, String)>,
    pub(crate) key_images_only: bool,
    pub(crate) series_spacing_override: HashMap<(usize, usize), (f64, f64)>,
    pub(crate) show_calibrate_modal: bool,
    /// "Import Photos as DICOM" (`photo_view`).
    pub(crate) show_photo_modal: bool,
    pub(crate) photo_files: Vec<PathBuf>,
    pub(crate) photo_info: crate::photo_import::PictureInfo,
    pub(crate) photo_add_to_study: bool,
    pub(crate) pending_remove_studies: Vec<(String, String)>,
    pub(crate) pending_remove_patient_peers: Vec<RemovePatientStudyOption>,
    pub(crate) selected_db_studies: std::collections::HashSet<String>,
    pub(crate) pending_clear_library: bool,
    pub(crate) calibrate_known_mm: String,
    pub(crate) calibrate_last_len_px: f64,
    pub(crate) drawing: Vec<Pos2>,
    /// Patient-space anchors `(lps_mm, slice_key)` recorded alongside `drawing` for cross-slice Length / OpenPolygon.
    pub(crate) drawing_lps: Vec<([f64; 3], (PathBuf, u32))>,
    pub(crate) angle_pending: Option<(Pos2, Pos2)>,
    pub(crate) cobb_pending: Option<(Pos2, Pos2)>,
    pub(crate) selected_roi: Option<(PathBuf, u32, usize)>,
    pub(crate) dragging_roi_handle: Option<(PathBuf, u32, usize, usize)>,
    /// The ROI as it was when a handle drag began, restored if the drag would leave it empty.
    pub(crate) roi_handle_original: Option<Measure>,
    pub(crate) dragging_roi_body: Option<(PathBuf, u32, usize, Pos2)>,
    pub(crate) show_roi_histogram: bool,
    pub(crate) arrow_edit_target: Option<(PathBuf, u32, usize)>,
    pub(crate) arrow_edit_text: String,
    pub(crate) hover_px: Option<Pos2>,
    pub(crate) tiling_hover: Option<(usize, usize)>,

    pub(crate) playing: bool,
    pub(crate) fps: f32,
    last_tick: f64,
    cursor_info: Option<String>,

    pub(crate) show_browser: bool,
    pub(crate) sidebar_compact: bool,
    pub(crate) show_database_view: bool,
    /// Watch folders (`watch`): the folders, the last look, the look running, the next one.
    pub(crate) watch_folders: Vec<PathBuf>,
    pub(crate) watch_last_secs: u64,
    pub(crate) watch_rx: Option<std::sync::mpsc::Receiver<(Vec<PathBuf>, u64)>>,
    pub(crate) watch_next_check: f64,
    copy_shot: CopyShotState,
    shot_purpose: ShotPurpose,
    /// The open curved MPR, if any.
    pub(crate) cpr: Option<cpr_view::CprView>,
    /// Scissors mode in the 3D view (which side of the drawn loop is cut), and the
    /// loop being drawn (screen points).
    pub(crate) sculpt_mode: Option<crate::sculpt::CutSide>,
    pub(crate) sculpt_lasso: Vec<Pos2>,
    /// The measurement callout texts drawn in each viewport on the last frame.
    pub(crate) viewport_callouts: Vec<Vec<String>>,
    copy_shot_tx: std::sync::mpsc::Sender<Arc<egui::ColorImage>>,
    copy_shot_rx: Receiver<Arc<egui::ColorImage>>,
    pub(crate) copy_anonymize_frame: bool,
    pub(crate) viewport_rects: Vec<Rect>,
    /// Millimetres per screen pixel of each viewport's displayed image at zoom 1,
    /// measured when it is drawn (the resliced image of a turned MPR plane differs
    /// in size from the source slices). Used by the "= mm" zoom link.
    pub(crate) viewport_mm_per_px: Vec<Option<f32>>,
    /// "= mm" zoom to match again from this viewport once every linked viewport has
    /// been drawn with its current image (a turned plane changes the image size).
    pub(crate) pending_zoom_match: Option<usize>,
    /// Ctrl (Cmd on Mac) held this frame: changes apply to the touched viewport only.
    pub(crate) solo_adjust: bool,
    /// A viewport moved or turned alone while Cut was linked; its new relation to
    /// the others is locked once Ctrl/Cmd is released.
    pub(crate) pending_relock: Option<usize>,
    /// The viewport a comparison started from (link switched on there, Compare, or
    /// Lock). Automatic alignment turns the other viewports to match it.
    pub(crate) link_master: Option<usize>,
    pub(crate) show_vr_tf_editor: bool,
    pub(crate) vr_tf_selected_stop: usize,
    pub(crate) vr_histogram_cache: Option<(u64, u32, u32, Vec<f32>)>,
    pub(crate) selected_db_study: Option<usize>,
    /// Anchor study index for Finder/Explorer-style Shift+Click range selection in the Library.
    pub(crate) db_select_anchor: Option<usize>,
    /// Library table sort: column index (0 = patient name … 7 = patient ID) and direction.
    pub(crate) db_sort: (usize, bool),
    pub(crate) show_metadata_inspector: bool,
    pub(crate) metadata_filter: String,
    pub(crate) metadata_cache: Option<metadata::MetadataCache>,
    pub(crate) ortho_mpr_active: bool,
    pub(crate) ortho_crosshair_lps: Option<[f64; 3]>,
    ortho_saved_tiling: Option<ViewportTiling>,
    crosshair_drag: Option<usize>,
    crosshair_tilt_drag: Option<(usize, f32)>,
    forced_mpr_series: std::collections::HashSet<(usize, usize)>,
    pending_force_mpr: Option<PendingForceMpr>,
    pub(crate) pending_mpr_activate: Option<(usize, (usize, usize), bool)>,
    pub(crate) pending_plane_switch: Option<PendingPlaneSwitch>,
    pub(crate) update_status: crate::updater::UpdateStatus,
    update_rx: Option<Receiver<anyhow::Result<Option<crate::updater::ReleaseInfo>>>>,
    install_rx: Option<Receiver<anyhow::Result<String>>>,
    pub(crate) show_update_modal: bool,
    pub(crate) db: Option<crate::db::Database>,
    pub(crate) lang: crate::i18n::Lang,
    pub(crate) theme_mode: ThemeMode,
    pub(crate) blend_siblings: bool,
    pub(crate) gpu_bilinear: bool,
    /// Magnifier beside the pointer while placing measurements (from Ruthos).
    pub(crate) loupe_enabled: bool,
    /// Separate reduced mouse sensitivity for ROI measurement dragging (IsiX 6.1.5).
    pub(crate) precise_mouse_for_measuring: bool,
    /// Separate reduced mouse sensitivity for zoom dragging (IsiX 6.1.5).
    pub(crate) precise_mouse_for_zoom: bool,
    /// Sensitivity multiplier (`0.1..=1.0`) when precision mode is enabled.
    pub(crate) precise_mouse_factor: f32,
    /// Master toggle for ROI text callout visibility (IsiX 6.1.5).
    pub(crate) show_roi_labels: bool,
    /// When true, only the selected ROI displays its text callout (`ROITEXTIFSELECTED`).
    pub(crate) roi_labels_only_when_selected: bool,
    /// Show amber "Previous" badge when viewing an older exam of a patient (IsiX 6.1.5).
    pub(crate) show_previous_exam_label: bool,
    /// Apply study rank colour even on a single viewport when viewing a previous exam (IsiX 6.1.5, on by default).
    pub(crate) previous_exam_colours_lone_window: bool,
    /// Recently opened studies, newest first (IsiX 6.1.5 `RecentStudies`).
    pub(crate) recent_studies: crate::db_rules::RecentStudies,
    /// Filter Study Browser to recently opened studies.
    pub(crate) browser_recent_only: bool,
    /// Study opened/added timestamps (`StudyOpening` rules).
    pub(crate) study_opened_at: HashMap<String, i64>,
    pub(crate) study_added_at: HashMap<String, i64>,
    pub(crate) study_opening_start: Option<i64>,
    /// Interactive 3D volume crop wireframe & handles toggle + active drag `(vp_idx, axis, is_max)`.
    pub(crate) vr_crop_handles: bool,
    pub(crate) vr_crop_drag: Option<(usize, usize, bool)>,
    /// Previous screen pointer position for precision-scaled ROI handle/body dragging.
    pub(crate) roi_drag_last_scr: Option<Pos2>,
    /// Painted mask / Brush ROI tool settings and active stroke state `(slice_key, roi_idx, last_px, before_measures)`.
    pub(crate) brush_radius: f32,
    pub(crate) brush_erase: bool,
    pub(crate) repulsor_radius: f32,
    #[allow(clippy::type_complexity)]
    pub(crate) brush_stroke: Option<((PathBuf, u32), usize, Pos2, Vec<Measure>)>,
    pub(crate) repulsor_undo: Option<((PathBuf, u32), Vec<Measure>)>,
    /// Undo/redo stacks and background worker receiver for planar CT bone removal (IsiX 6.1.5).
    pub(crate) bone_undo: Vec<crate::imaging::bone_removal::BoneRemovalEdit>,
    pub(crate) bone_redo: Vec<crate::imaging::bone_removal::BoneRemovalEdit>,
    #[allow(clippy::type_complexity)]
    pub(crate) bone_removal_rx: Option<
        std::sync::mpsc::Receiver<
            Result<
                crate::imaging::bone_removal::BoneRemovalEdit,
                crate::imaging::bone_removal::BoneRemovalError,
            >,
        >,
    >,
    /// Automatic CTA / MRA Angio Mode options, target view, and background worker.
    pub(crate) angio_opts: crate::imaging::angio::AngioOptions,
    pub(crate) angio_display_mode: crate::imaging::angio::AngioDisplayMode,
    #[allow(clippy::type_complexity)]
    pub(crate) angio_rx:
        Option<std::sync::mpsc::Receiver<(usize, Option<crate::imaging::angio::AngioResult>)>>,
    pub(crate) angio_last_notice: Option<String>,
    pub(crate) angio_last_series: Option<(usize, usize)>,
    pub(crate) angio_pre_series: Option<usize>,
    check_updates_on_startup: bool,
    crash_report_opt_in: bool,
    pub(crate) copy_policy: crate::db::CopyToLibraryPolicy,
    pending_copy_prompt: bool,
    pub(crate) show_settings_modal: bool,
    study_storage_zip: bool,
    pub(crate) auto_rename_zips: bool,
    pub(crate) manually_renamed_zips: std::collections::HashSet<String>,
    pub(crate) rename_zip_target: Option<(String, PathBuf)>,
    pub(crate) rename_zip_text: String,
    pub(crate) custom_presets: Vec<crate::settings::CustomPreset>,
    pub(crate) new_preset_name: String,
    pub(crate) new_preset_wl: f32,
    pub(crate) new_preset_ww: f32,
    pub(crate) hanging_protocols: Vec<crate::settings::HangingProtocol>,
    pub(crate) smart_hanging_enabled: bool,
    pub(crate) mouse_bindings: crate::settings::MouseBindings,
    pub(crate) pacs_prefetch: crate::settings::PacsPrefetchConfig,
    pub(crate) remote_priors_for: Option<String>,
    pub(crate) remote_priors: Vec<crate::net::prefetch::RemotePriorStudy>,
    pub(crate) prefetched_study_uids: std::collections::HashSet<String>,
    pub(crate) new_hp_modality: String,
    pub(crate) new_hp_rows: usize,
    pub(crate) new_hp_cols: usize,
    pub(crate) new_hp_auto_mpr: bool,
    pub(crate) roi_undo: crate::roi::undo::RoiUndoStack<(PathBuf, u32), Measure>,
    pub(crate) roi_clipboard: Option<RoiClipboard>,
    pub(crate) show_pacs_modal: bool,
    pub(crate) pacs_tab_dimse: bool,
    pub(crate) pacs_tab_routing: bool,
    /// Autorouting (from IsiX/Horos): rules, on/off, the send queue, what
    /// arrived and waits for its scan, the rule being edited.
    pub(crate) routing_rules: Vec<crate::net::routing::RoutingRule>,
    pub(crate) routing_on: bool,
    pub(crate) routing_queue: Arc<std::sync::Mutex<crate::net::routing::Queue>>,
    pub(crate) routing_pending: Vec<PathBuf>,
    pub(crate) routing_edit: Option<(Option<usize>, crate::net::routing::RoutingRule)>,
    pub(crate) routing_next_drain: std::time::Instant,
    pub(crate) pacs_nodes: Vec<crate::net::PacsNode>,
    pub(crate) dicomweb_servers: Vec<crate::net::DicomWebServer>,
    pub(crate) selected_dicomweb: usize,
    pub(crate) selected_pacs_node: usize,
    pub(crate) dicomweb_secret: String,
    pub(crate) pacs_filter: crate::net::QueryFilter,
    pub(crate) pacs_results: Vec<crate::net::StudyQueryResult>,
    pub(crate) pacs_status: Option<String>,
    pub(crate) pacs_busy: bool,
    /// Series listed per study UID (from Ruthos's client).
    pub(crate) pacs_series: std::collections::HashMap<String, Vec<crate::net::pacs_ops::SeriesResult>>,
    /// Ask the PACS to confirm what was sent (storage commitment).
    pub(crate) pacs_commit: bool,
    /// Retry policy for failed C-STORE sends (IsiX `DICOMSendRetry`).
    pub(crate) pacs_send_retry: crate::net::send_queue::SendRetryPolicy,
    pub(crate) pacs_worklist: Vec<crate::net::pacs_ops::WorkItem>,
    pub(crate) pacs_worklist_date: String,
    /// The study-date choice of the DIMSE search (IsiX tags; 0 = as typed).
    pub(crate) pacs_date_preset: i32,
    /// The receiver: answer other machines' searches of the library, and
    /// accept only listed devices (from Ruthos/IsiX).
    pub(crate) scp_share: bool,
    pub(crate) scp_only_listed: bool,
    pub(crate) scp_allow: Vec<crate::net::rnet::scp::AllowEntry>,
    pub(crate) scp_tls_enabled: bool,
    pub(crate) scp_tls_cert: String,
    pub(crate) scp_tls_key: String,
    /// Automatic searches (IsiX auto query/retrieve) and their state.
    pub(crate) auto_queries: Vec<crate::net::auto_query::Instance>,
    pub(crate) auto_last: std::collections::HashMap<String, std::time::Instant>,
    pub(crate) auto_started: std::time::Instant,
    pub(crate) auto_running: Arc<std::sync::atomic::AtomicBool>,
    pub(crate) auto_recent: Arc<std::sync::Mutex<crate::net::auto_query::Recent>>,
    pub(crate) auto_in_transfer: Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
    pub(crate) auto_pending_scans: Vec<PathBuf>,
    pub(crate) new_dw_name: String,
    pub(crate) new_dw_url: String,
    pub(crate) new_dw_auth: crate::net::DicomWebAuth,
    pub(crate) new_pacs_name: String,
    pub(crate) new_pacs_ae: String,
    pub(crate) new_pacs_host: String,
    pub(crate) new_pacs_port: String,
    pub(crate) new_pacs_local_ae: String,
    pub(crate) new_pacs_tls: bool,
    pub(crate) new_pacs_tls_verification: crate::net::tls::TlsVerification,
    pub(crate) new_pacs_tls_ca: String,
    pub(crate) pacs_tx: std::sync::mpsc::Sender<PacsBgResult>,
    pacs_rx: Receiver<PacsBgResult>,
    pub(crate) scp_port: String,
    pub(crate) scp_stop: Option<Arc<std::sync::atomic::AtomicBool>>,
    pub(crate) report_template: String,
    pub(crate) report_ed: report_view::ReportEditor,
    pub(crate) film_composer: film_view::FilmComposerState,
    pub(crate) custom_shortcuts: HashMap<String, String>,
    pub(crate) show_detached_library: bool,
    pub(crate) meta_edit_field: usize,
    pub(crate) meta_edit_value: String,
    pub(crate) previous_crash_pending: bool,
    show_crash_modal: bool,
    show_first_run_notice: bool,
    confirm_delete_local_data: bool,
    patient_links: HashMap<String, String>,
    linking_source: Option<(String, Vec<String>)>,
    // Interactive Teaching Slides exporter (dicom-slides inspired)
    pub(crate) show_slides_modal: bool,
    pub(crate) slides_scope_mode: u8,
    pub(crate) slides_range_start: usize,
    pub(crate) slides_range_end: usize,
    pub(crate) slides_inc_cor: bool,
    pub(crate) slides_inc_sag: bool,
    pub(crate) slides_title: String,
    // TotalSegmentator / AI Anatomy Study Mode & Local AI Models Manager
    pub(crate) show_totalseg_modal: bool,
    pub(crate) ai_selected_pack: crate::imaging::ai_models::AiModelPack,
    pub(crate) ai_pack_statuses: Option<Vec<crate::imaging::ai_models::AiModelStatus>>,
    pub(crate) ai_registry: crate::imaging::ai_models::AiModelRegistry,
    pub(crate) ai_custom_name: String,
    pub(crate) ai_custom_cmd: String,
    pub(crate) ai_custom_args: String,
    pub(crate) ai_custom_mod: String,
    pub(crate) totalseg_task: crate::imaging::totalseg::TotalSegTask,
    pub(crate) totalseg_fast: bool,
    pub(crate) totalseg_gpu: bool,
    pub(crate) totalseg_busy: bool,
    pub(crate) totalseg_status: Option<String>,
    pub(crate) totalseg_log: Vec<String>,
    pub(crate) totalseg_exe_cache: Option<Option<PathBuf>>,
    pub(crate) totalseg_tx: std::sync::mpsc::Sender<TotalSegBgResult>,
    totalseg_rx: Receiver<TotalSegBgResult>,
    pub(crate) anatomy_overlay: Option<crate::imaging::totalseg::AnatomyOverlay>,
    pub(crate) anatomy_visible: bool,
    pub(crate) anatomy_opacity: f32,
    pub(crate) anatomy_slice_tex: HashMap<usize, (u64, usize, TextureHandle)>,
    pub(crate) anatomy_rev: usize,
    // 3D Slicer-inspired Grow-from-Seeds lesion volume & 3D-Linked Markups
    pub(crate) grow3d_tolerance: f32,
    pub(crate) grow3d_radius_mm: f64,
    pub(crate) grow3d_name: String,
    pub(crate) grow3d_last_summary: Option<String>,
    pub(crate) markups_3d: Vec<Markup3D>,
    pub(crate) show_markups_modal: bool,
    pub(crate) new_markup_label: String,
    pub(crate) spine_stamp: crate::imaging::spine_stamp::SpineStampState,
    pub(crate) show_quickstart_modal: bool,
    pub(crate) show_open_url_modal: bool,
    pub(crate) open_url_input: String,
    pub(crate) open_url_busy: bool,
    pub(crate) open_url_status: Option<String>,
    pub(crate) open_url_rx: Option<std::sync::mpsc::Receiver<Result<PathBuf, String>>>,
    pub(crate) cine_bounce: bool,
    pub(crate) cine_forward: bool,
    pub(crate) guided: guided_view::GuidedMeasurementsState,
    /// Reviewable AI findings store (`✦`/`⚙` study badges & confirm/correct/discard workflow).
    pub(crate) ai_review: crate::imaging::ai_review::AiReviewStore,
    /// Background pixel-verified lossless archive recompression channel & report modal.
    pub(crate) compress_rx: Option<
        std::sync::mpsc::Receiver<(String, crate::imaging::archive_compress::CompressionReport)>,
    >,
    pub(crate) compress_busy: bool,
    pub(crate) compress_report_modal:
        Option<(String, crate::imaging::archive_compress::CompressionReport)>,
    /// Generated/exported segmentation files associated with each study UID (sent to Trash if study is deleted).
    pub(crate) study_generated_files: HashMap<String, Vec<PathBuf>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum ThemeMode {
    #[default]
    Dark,
    Oled,
    Light,
    System,
}

impl ThemeMode {
    pub(crate) fn from_str(s: &str) -> Self {
        match s {
            "oled" => Self::Oled,
            "light" => Self::Light,
            "system" => Self::System,
            _ => Self::Dark,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Oled => "oled",
            Self::Light => "light",
            Self::System => "system",
        }
    }

    pub(crate) fn system_theme(self) -> egui::SystemTheme {
        match self {
            Self::Dark | Self::Oled => egui::SystemTheme::Dark,
            Self::Light => egui::SystemTheme::Light,
            Self::System => egui::SystemTheme::SystemDefault,
        }
    }

    pub(crate) fn apply(self, ctx: &egui::Context) {
        crate::ui::theme::set_oled(ctx, self == Self::Oled);
        let pref = match self {
            Self::Dark | Self::Oled => egui::ThemePreference::Dark,
            Self::Light => egui::ThemePreference::Light,
            Self::System => egui::ThemePreference::System,
        };
        ctx.set_theme(pref);
        let sys_theme = self.system_theme();
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(sys_theme));
        ctx.send_viewport_cmd_to(
            egui::ViewportId::from_hash_of("sekhmetx_detached_library"),
            egui::ViewportCommand::SetTheme(sys_theme),
        );
        crate::ui::theme::request_titlebar_sync();
    }
}

#[derive(Clone, Copy)]
enum CopyShotState {
    Idle,
    Armed(Rect),
    WaitingForImage(Rect),
}

/// What an anonymized viewport capture is for.
pub(crate) enum ShotPurpose {
    /// Copy to the clipboard (`Ctrl`/`Cmd`+`C`).
    Clipboard,
    /// Keep as the snapshot of a key image just marked in viewport `vp`, saved as
    /// `<stem>.png` with a `<stem>.txt` beside it (series, image number and the
    /// measurement texts shown), for the case report.
    KeyImage { vp: usize, stem: String, label: String, image_no: usize },
}

#[derive(Clone, Copy)]
struct PendingForceMpr {
    vp_idx: usize,
    key: (usize, usize),
    ortho: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PendingPlaneSwitch {
    pub(crate) vp_idx: usize,
    pub(crate) key: (usize, usize),
    pub(crate) target_plane: crate::dicom_index::DominantPlane,
    pub(crate) target_lps: Option<[f64; 3]>,
}

impl ViewerApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Vec<PathBuf>) -> Self {
        crate::ui::theme::install(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        dicom_index::cleanup_stale_zip_caches();
        let viewports = (0..MAX_VIEWPORTS).map(ViewportCell::new).collect();
        let db = crate::db::Database::open_default().ok();
        if let Some(ref d) = db {
            crate::legacy_cleanup::remove_web_portal_data(d);
            let accent = d
                .get_setting("accent_color")
                .and_then(|h| crate::ui::theme::from_hex(&h))
                .unwrap_or(crate::ui::theme::DEFAULT_ACCENT);
            let tint = d.get_setting("tint_chrome").as_deref() == Some("1");
            crate::ui::theme::set_accent(&cc.egui_ctx, accent, tint);
        }
        let (reg_tx, reg_rx) = std::sync::mpsc::channel();
        let settings = db.as_ref().map(crate::settings::AppSettings::new);
        let saved_lang = settings
            .as_ref()
            .map(|s| s.language())
            .unwrap_or(crate::i18n::Lang::En);
        crate::i18n::set_current(saved_lang);
        let saved_bilinear = db
            .as_ref()
            .and_then(|d| d.get_setting("gpu_bilinear"))
            .map(|s| s != "0")
            .unwrap_or(true);
        let saved_loupe = db
            .as_ref()
            .and_then(|d| d.get_setting("loupe"))
            .map(|s| s != "0")
            .unwrap_or(true);
        let saved_precise_measure = settings
            .as_ref()
            .map(|s| s.precise_mouse_for_measuring())
            .unwrap_or(false);
        let saved_precise_zoom = settings
            .as_ref()
            .map(|s| s.precise_mouse_for_zoom())
            .unwrap_or(false);
        let saved_precise_factor = settings
            .as_ref()
            .map(|s| s.precise_mouse_factor())
            .unwrap_or(0.35);
        let saved_show_roi_labels = settings
            .as_ref()
            .map(|s| s.show_roi_labels())
            .unwrap_or(true);
        let saved_roi_labels_only_sel = settings
            .as_ref()
            .map(|s| s.roi_labels_only_when_selected())
            .unwrap_or(false);
        let saved_show_prev_label = settings
            .as_ref()
            .map(|s| s.show_previous_exam_label())
            .unwrap_or(true);
        let saved_prev_lone_colour = settings
            .as_ref()
            .map(|s| s.previous_exam_colours_lone_window())
            .unwrap_or(true);
        let saved_recent_studies = settings
            .as_ref()
            .map(|s| s.recent_studies())
            .unwrap_or_default();
        let saved_study_opened_at = settings
            .as_ref()
            .map(|s| s.study_opened_at())
            .unwrap_or_default();
        let saved_study_added_at = settings
            .as_ref()
            .map(|s| s.study_added_at())
            .unwrap_or_default();
        let saved_study_opening_start = match settings.as_ref().and_then(|s| s.study_opening_start()) {
            Some(ts) => Some(ts),
            None => {
                let now = Self::now_unix_secs();
                if let Some(ref s) = settings {
                    s.set_study_opening_start(now);
                }
                Some(now)
            }
        };
        crate::scale_basis::set_magnification_correction(
            db.as_ref().and_then(|d| d.get_setting("magnification_correction")).is_some_and(|s| s == "1"),
        );
        let saved_startup_updates = settings
            .as_ref()
            .map(|s| s.check_updates_on_startup())
            .unwrap_or(true);
        let saved_crash_opt_in = settings
            .as_ref()
            .map(|s| s.crash_report_opt_in())
            .unwrap_or(true);
        let saved_copy_policy = settings
            .as_ref()
            .map(|s| s.copy_to_library_policy())
            .unwrap_or(crate::db::CopyToLibraryPolicy::Ask);
        let saved_custom_studies = settings
            .as_ref()
            .and_then(|s| s.custom_studies_dir());
        crate::db::set_custom_studies_dir(saved_custom_studies);
        let saved_storage_zip = settings
            .as_ref()
            .map(|s| s.study_storage_zip())
            .unwrap_or(false);
        let saved_auto_rename_zips = settings
            .as_ref()
            .map(|s| s.auto_rename_zips())
            .unwrap_or(false);
        let saved_manually_renamed_zips = settings
            .as_ref()
            .map(|s| s.manually_renamed_zips())
            .unwrap_or_default();
        let saved_custom_presets = settings
            .as_ref()
            .map(|s| s.custom_presets())
            .unwrap_or_default();
        let saved_hanging_protocols = settings
            .as_ref()
            .map(|s| s.hanging_protocols())
            .unwrap_or_default();
        let saved_smart_hanging_enabled = settings
            .as_ref()
            .map(|s| s.smart_hanging_enabled())
            .unwrap_or(true);
        let saved_mouse_bindings = settings
            .as_ref()
            .map(|s| s.mouse_bindings())
            .unwrap_or_default();
        let saved_pacs_prefetch = settings
            .as_ref()
            .map(|s| s.pacs_prefetch())
            .unwrap_or_default();
        let saved_pacs_nodes = settings
            .as_ref()
            .map(|s| s.pacs_nodes())
            .unwrap_or_default();
        let saved_dicomweb_servers = settings
            .as_ref()
            .map(|s| s.dicomweb_servers())
            .unwrap_or_default();
        let saved_report_template = settings
            .as_ref()
            .map(|s| s.report_template())
            .unwrap_or_default();
        let saved_custom_shortcuts = settings
            .as_ref()
            .map(|s| s.custom_shortcuts())
            .unwrap_or_default();
        let saved_markups_3d: Vec<Markup3D> = db
            .as_ref()
            .and_then(|d| d.get_setting("markups_3d_json"))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let (pacs_tx, pacs_rx) = std::sync::mpsc::channel();
        let (totalseg_tx, totalseg_rx) = std::sync::mpsc::channel();
        // "column,asc" e.g. "5,0" = by date, newest first. Default: patient name A→Z, as Horos.
        let saved_db_sort = db
            .as_ref()
            .and_then(|d| d.get_setting("db_sort"))
            .and_then(|s| {
                let (c, a) = s.split_once(',')?;
                Some((c.parse::<usize>().ok().filter(|c| *c < 7)?, a == "1"))
            })
            .unwrap_or((0, true));
        let first_run_ack = settings
            .as_ref()
            .map(|s| s.first_run_notice_ack())
            .unwrap_or(false);
        let saved_patient_links: HashMap<String, String> = settings
            .as_ref()
            .map(|s| s.patient_links())
            .unwrap_or_default();
        let saved_extra_dirs: Vec<PathBuf> = settings
            .as_ref()
            .map(|s| s.extra_storage_dirs())
            .unwrap_or_default();
        let saved_window_layout: Option<crate::settings::WindowLayout> = settings
            .as_ref()
            .and_then(|s| s.window_layout());
        let initial_tiling = saved_window_layout
            .as_ref()
            .map(|wl| ViewportTiling::new(wl.tiling_rows.clamp(1, 4), wl.tiling_cols.clamp(1, 4)))
            .unwrap_or_default();
        let saved_theme_mode = db
            .as_ref()
            .and_then(|d| d.get_setting("theme_mode"))
            .map(|s| ThemeMode::from_str(&s))
            .unwrap_or(ThemeMode::Dark);
        saved_theme_mode.apply(&cc.egui_ctx);
        let (copy_shot_tx, copy_shot_rx) = std::sync::mpsc::channel();
        let mut app = Self {
            index: None,
            scan: None,
            horos_rx: None,
            scan_gen: 0,
            message: None,
            tiling: initial_tiling,
            maximized_viewport: None,
            viewports,
            active_viewport: 0,
            sync_mode: SliceSynchronization::Absolute,
            link_zoom: false,
            link_zoom_same_size: true,
            link_wl: false,
            link_cut: false,
            compare_link_wl: false,
            compare_vp_selected: vec![true; 16],
            compare_pick_mode: false,
            show_reference_lines: true,
            show_annotations: true,
            annotation_level: AnnotationLevel::Full,
            loader: Loader::new(move || ctx.request_repaint()),
            cache: HashMap::new(),
            failed: HashMap::new(),
            sr_cache: HashMap::new(),
            keep_radius: 600,
            volumes: HashMap::new(),
            volume_errors: HashMap::new(),
            registrations: HashMap::new(),
            registrations_in_flight: std::collections::HashSet::new(),
            locked_pairs: std::collections::HashSet::new(),
            reg_tx,
            reg_rx,
            thumbnails: HashMap::new(),
            thumb_colour_flow: std::collections::HashSet::new(),
            thumbnails_queued: std::collections::HashSet::new(),
            browser_search: String::new(),
            browser_modality: "ALL".to_string(),
            presets: presets::Catalog::factory(),
            wl_drag: None,
            scroll_drag: None,
            rot_drag: None,
            orbit_drag: None,
            orbit_anchor: None,
            gpu: if std::env::var_os("RDICOM_CPU").is_some() {
                None
            } else {
                gpu_view::install(cc)
            },
            tool: Tool::Scroll,
            measures: HashMap::new(),
            roi_callout_offsets: HashMap::new(),
            callout_drag: None,
            callout_hit_rects: Vec::new(),
            prev_callout_hit_rects: Vec::new(),
            key_images: std::collections::HashSet::new(),
            loop_trims: HashMap::new(),
            albums: Vec::new(),
            smart_album_edit: None,
            anon_review: None,
            teaching_form: None,
            study_comments: HashMap::new(),
            study_statuses: HashMap::new(),
            protected_studies: std::collections::HashSet::new(),
            hidden_series: std::collections::HashSet::new(),
            study_worklist: HashMap::new(),
            study_pdfs: HashMap::new(),
            deadline_edit_target: None,
            deadline_edit_text: String::new(),
            extra_storage_dirs: saved_extra_dirs,
            last_saved_window_layout: saved_window_layout,
            last_layout_save_at: Instant::now(),
            new_album_name: None,
            new_album_for: None,
            comment_edit: None,
            key_images_only: false,
            series_spacing_override: HashMap::new(),
            show_calibrate_modal: false,
            show_photo_modal: false,
            photo_files: Vec::new(),
            photo_info: Default::default(),
            photo_add_to_study: false,
            pending_remove_studies: Vec::new(),
            pending_remove_patient_peers: Vec::new(),
            selected_db_studies: std::collections::HashSet::new(),
            pending_clear_library: false,
            calibrate_known_mm: "100".to_string(),
            calibrate_last_len_px: 0.0,
            drawing: Vec::new(),
            drawing_lps: Vec::new(),
            angle_pending: None,
            cobb_pending: None,
            selected_roi: None,
            dragging_roi_handle: None,
            roi_handle_original: None,
            dragging_roi_body: None,
            show_roi_histogram: false,
            arrow_edit_target: None,
            arrow_edit_text: String::new(),
            hover_px: None,
            tiling_hover: None,
            playing: false,
            fps: 15.0,
            last_tick: 0.0,
            cursor_info: None,
            show_browser: true,
            sidebar_compact: false,
            show_database_view: false,
            watch_folders: Vec::new(),
            watch_last_secs: 0,
            watch_rx: None,
            watch_next_check: 0.0,
            copy_shot: CopyShotState::Idle,
            shot_purpose: ShotPurpose::Clipboard,
            cpr: None,
            sculpt_mode: None,
            sculpt_lasso: Vec::new(),
            viewport_callouts: vec![Vec::new(); 16],
            copy_shot_tx,
            copy_shot_rx,
            copy_anonymize_frame: false,
            viewport_rects: vec![Rect::NOTHING; 16],
            viewport_mm_per_px: vec![None; 16],
            pending_zoom_match: None,
            solo_adjust: false,
            pending_relock: None,
            link_master: None,
            show_vr_tf_editor: false,
            vr_tf_selected_stop: 0,
            vr_histogram_cache: None,
            selected_db_study: None,
            db_select_anchor: None,
            db_sort: saved_db_sort,
            show_metadata_inspector: false,
            metadata_filter: String::new(),
            metadata_cache: None,
            ortho_mpr_active: false,
            ortho_crosshair_lps: None,
            ortho_saved_tiling: None,
            crosshair_drag: None,
            crosshair_tilt_drag: None,
            forced_mpr_series: std::collections::HashSet::new(),
            pending_force_mpr: None,
            pending_mpr_activate: None,
            pending_plane_switch: None,
            update_status: crate::updater::UpdateStatus::Idle,
            update_rx: None,
            install_rx: None,
            show_update_modal: false,
            db,
            lang: saved_lang,
            theme_mode: saved_theme_mode,
            blend_siblings: false,
            gpu_bilinear: saved_bilinear,
            loupe_enabled: saved_loupe,
            precise_mouse_for_measuring: saved_precise_measure,
            precise_mouse_for_zoom: saved_precise_zoom,
            precise_mouse_factor: saved_precise_factor,
            show_roi_labels: saved_show_roi_labels,
            roi_labels_only_when_selected: saved_roi_labels_only_sel,
            show_previous_exam_label: saved_show_prev_label,
            previous_exam_colours_lone_window: saved_prev_lone_colour,
            recent_studies: saved_recent_studies,
            browser_recent_only: false,
            study_opened_at: saved_study_opened_at,
            study_added_at: saved_study_added_at,
            study_opening_start: saved_study_opening_start,
            vr_crop_handles: false,
            vr_crop_drag: None,
            roi_drag_last_scr: None,
            brush_radius: 8.0,
            brush_erase: false,
            repulsor_radius: 18.0,
            brush_stroke: None,
            repulsor_undo: None,
            bone_undo: Vec::new(),
            bone_redo: Vec::new(),
            bone_removal_rx: None,
            angio_opts: crate::imaging::angio::AngioOptions::default(),
            angio_display_mode: crate::imaging::angio::AngioDisplayMode::Mip3D,
            angio_rx: None,
            angio_last_notice: None,
            angio_last_series: None,
            angio_pre_series: None,
            check_updates_on_startup: saved_startup_updates,
            crash_report_opt_in: saved_crash_opt_in,
            copy_policy: saved_copy_policy,
            pending_copy_prompt: false,
            show_settings_modal: false,
            study_storage_zip: saved_storage_zip,
            auto_rename_zips: saved_auto_rename_zips,
            manually_renamed_zips: saved_manually_renamed_zips,
            rename_zip_target: None,
            rename_zip_text: String::new(),
            custom_presets: saved_custom_presets,
            new_preset_name: String::new(),
            new_preset_wl: 40.0,
            new_preset_ww: 400.0,
            hanging_protocols: saved_hanging_protocols,
            smart_hanging_enabled: saved_smart_hanging_enabled,
            mouse_bindings: saved_mouse_bindings,
            pacs_prefetch: saved_pacs_prefetch,
            remote_priors_for: None,
            remote_priors: Vec::new(),
            prefetched_study_uids: std::collections::HashSet::new(),
            new_hp_modality: "CT".to_string(),
            new_hp_rows: 1,
            new_hp_cols: 2,
            new_hp_auto_mpr: true,
            roi_undo: crate::roi::undo::RoiUndoStack::new(
                crate::roi::undo::RoiUndoQueuePolicy::new(32, true),
            ),
            roi_clipboard: None,
            show_pacs_modal: false,
            pacs_tab_dimse: false,
            pacs_tab_routing: false,
            routing_rules: Vec::new(),
            routing_on: false,
            routing_queue: Arc::new(std::sync::Mutex::new(crate::net::routing::Queue {
                retry_pause: std::time::Duration::from_secs(4),
                ..Default::default()
            })),
            routing_pending: Vec::new(),
            routing_edit: None,
            routing_next_drain: std::time::Instant::now(),
            pacs_nodes: saved_pacs_nodes,
            dicomweb_servers: saved_dicomweb_servers,
            selected_dicomweb: 0,
            selected_pacs_node: 0,
            dicomweb_secret: String::new(),
            pacs_filter: crate::net::QueryFilter::default(),
            pacs_results: Vec::new(),
            pacs_status: None,
            pacs_busy: false,
            pacs_series: Default::default(),
            pacs_commit: false,
            pacs_send_retry: crate::net::send_queue::SendRetryPolicy::FiveTimes,
            pacs_worklist: Vec::new(),
            pacs_worklist_date: crate::sr_write::dicom_now().0,
            pacs_date_preset: 0,
            scp_share: false,
            scp_only_listed: false,
            scp_allow: Vec::new(),
            scp_tls_enabled: false,
            scp_tls_cert: String::new(),
            scp_tls_key: String::new(),
            auto_queries: Vec::new(),
            auto_last: Default::default(),
            auto_started: std::time::Instant::now(),
            auto_running: Default::default(),
            auto_recent: Default::default(),
            auto_in_transfer: Default::default(),
            auto_pending_scans: Vec::new(),
            new_dw_name: String::new(),
            new_dw_url: String::new(),
            new_dw_auth: crate::net::DicomWebAuth::None,
            new_pacs_name: String::new(),
            new_pacs_ae: String::new(),
            new_pacs_host: String::new(),
            new_pacs_port: "4242".to_string(),
            new_pacs_local_ae: "SEKHMETX".to_string(),
            new_pacs_tls: false,
            new_pacs_tls_verification: crate::net::tls::TlsVerification::Require,
            new_pacs_tls_ca: String::new(),
            pacs_tx,
            pacs_rx,
            scp_port: "11112".to_string(),
            scp_stop: None,
            report_template: saved_report_template,
            report_ed: Default::default(),
            film_composer: Default::default(),
            custom_shortcuts: saved_custom_shortcuts,
            show_detached_library: false,
            meta_edit_field: 0,
            meta_edit_value: String::new(),
            previous_crash_pending: false,
            show_crash_modal: false,
            show_first_run_notice: !first_run_ack,
            confirm_delete_local_data: false,
            patient_links: saved_patient_links,
            linking_source: None,
            show_slides_modal: false,
            slides_scope_mode: 1,
            slides_range_start: 0,
            slides_range_end: 0,
            slides_inc_cor: true,
            slides_inc_sag: true,
            slides_title: String::new(),
            show_totalseg_modal: false,
            ai_selected_pack: crate::imaging::ai_models::AiModelPack::TotalSegmentator,
            ai_pack_statuses: None,
            ai_registry: crate::imaging::ai_models::AiModelRegistry::load(
                &crate::imaging::ai_models::AiModelRegistry::default_path(),
            ),
            ai_custom_name: String::new(),
            ai_custom_cmd: "python3".to_string(),
            ai_custom_args: "model.py --input {in_dir} --output {out_nii} --device {device}".to_string(),
            ai_custom_mod: "CT / MR".to_string(),
            totalseg_task: crate::imaging::totalseg::TotalSegTask::Total,
            totalseg_fast: true,
            totalseg_gpu: true,
            totalseg_busy: false,
            totalseg_status: None,
            totalseg_log: Vec::new(),
            totalseg_exe_cache: None,
            totalseg_tx,
            totalseg_rx,
            anatomy_overlay: None,
            anatomy_visible: true,
            anatomy_opacity: 0.42,
            anatomy_slice_tex: HashMap::new(),
            anatomy_rev: 0,
            grow3d_tolerance: 45.0,
            grow3d_radius_mm: 80.0,
            grow3d_name: "Lesion 1".to_string(),
            grow3d_last_summary: None,
            markups_3d: saved_markups_3d,
            show_markups_modal: false,
            new_markup_label: String::new(),
            spine_stamp: crate::imaging::spine_stamp::SpineStampState::default(),
            show_quickstart_modal: false,
            show_open_url_modal: false,
            open_url_input: String::new(),
            open_url_busy: false,
            open_url_status: None,
            open_url_rx: None,
            cine_bounce: false,
            cine_forward: true,
            guided: Default::default(),
            ai_review: crate::imaging::ai_review::AiReviewStore::load(
                &crate::crash_log::app_data_dir().join("ai_findings.json"),
            ),
            compress_rx: None,
            compress_busy: false,
            compress_report_modal: None,
            study_generated_files: HashMap::new(),
        };
        if let Some(db) = &app.db
            && let Ok(trims) = db.load_loop_trims()
        {
            app.loop_trims = trims;
        }
        app.reload_albums_and_comments();
        app.load_routing();
        app.load_receiver_settings();
        app.load_auto_queries();
        app.load_watch_settings();
        app.recover_copied_files_journal();
        if let Some(db) = &app.db {
            if let Ok(saved_rois) = db.load_all_rois() {
                for (k, list) in saved_rois {
                    let converted: Vec<Measure> = list.into_iter().map(Measure::from_persisted).collect();
                    if !converted.is_empty() {
                        app.measures.insert(k, converted);
                    }
                }
            }
            if let Ok(saved_keys) = db.load_all_key_images() {
                app.key_images = saved_keys;
            }
        }
        if app.check_updates_on_startup {
            app.start_update_check(false, &cc.egui_ctx);
        }
        if let Some(db) = &app.db
            && let Ok(saved) = db.load_index()
        {
            let has_studies = !saved.studies.is_empty();
            app.index = Some(saved);
            if initial.is_empty() && has_studies {
                app.selected_db_study = Some(0);
                app.assign_series_to_viewport(0, Some((0, 0)));
                app.populate_unassigned_viewports();
            } else if initial.is_empty() {
                app.show_database_view = true;
                let studies_dir = crate::db::managed_studies_dir();
                if studies_dir.is_dir()
                    && std::fs::read_dir(&studies_dir)
                        .ok()
                        .and_then(|mut it| it.next())
                        .is_some()
                {
                    app.start_scan(vec![studies_dir]);
                }
            }
        }
        if !initial.is_empty() {
            app.start_scan(initial);
        }
        app
    }

    // ---------------------------------------------------------------- state

    /// Import a Horos or OsiriX library (from Ruthos): read its database in
    /// the background, then open its images like a folder and mark its key
    /// images.
    pub(crate) fn import_horos_library(&mut self) {
        let Some(dir) = rfd::FileDialog::new().pick_folder() else {
            return;
        };
        let Some(lib) = crate::horos_import::locate(&dir) else {
            self.message = Some(
                crate::i18n::l(
                    "No Horos or OsiriX library here: choose the \"Horos Data\" folder or the folder that holds it.",
                    "No hay una biblioteca de Horos u OsiriX aquí: elija la carpeta \"Horos Data\" o la que la contiene.",
                )
                .to_string(),
            );
            return;
        };
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(crate::horos_import::read_catalog(&lib).map_err(|e| e.to_string()));
        });
        self.horos_rx = Some(rx);
        self.message = Some(crate::i18n::l("Reading the Horos library…", "Leyendo la biblioteca de Horos…").to_string());
    }

    fn finish_horos_import(&mut self, result: Result<crate::horos_import::HorosCatalog, String>) {
        let cat = match result {
            Ok(c) => c,
            Err(e) => {
                self.message = Some(crate::i18n::lf(
                    "Could not read the Horos library: {e}",
                    "No se pudo leer la biblioteca de Horos: {e}",
                    &[("e", &e)],
                ));
                return;
            }
        };
        let files = cat.files();
        if files.is_empty() {
            self.message = Some(
                crate::i18n::l("The Horos library has no images on this computer.", "La biblioteca de Horos no tiene imágenes en este equipo.")
                    .to_string(),
            );
            return;
        }
        let keys = cat.key_images();
        for (path, frame) in &keys {
            if let Some(db) = &self.db {
                let _ = db.set_key_image(path, *frame, true);
            }
            self.key_images.insert((path.clone(), *frame));
        }
        // Comments where SekhmetX has none yet, and ordinary albums with their studies.
        let mut comments_kept = 0usize;
        if let Some(db) = &self.db {
            for (uid, text) in &cat.comments {
                if !self.study_comments.contains_key(uid) && db.set_comment(uid, text).is_ok() {
                    comments_kept += 1;
                }
            }
            for (name, uids) in &cat.albums {
                if let Ok(id) = db.album_id(name) {
                    for uid in uids {
                        let _ = db.set_in_album(id, uid, true);
                    }
                }
            }
        }
        // Smart albums whose rule SekhmetX can follow; an album of the same name is kept.
        let mut smart_kept = 0usize;
        if let Some(db) = &self.db {
            for (name, predicate) in &cat.smart_albums {
                if let Some(rule) = crate::smart_album::SmartRule::from_horos(predicate)
                    && (self.albums.iter().any(|a| a.name.eq_ignore_ascii_case(name)) || db.smart_album(None, name, &rule).is_ok())
                {
                    smart_kept += 1;
                }
            }
        }
        self.reload_albums_and_comments();
        let n_files = files.len();
        self.start_scan(files);
        self.message = Some(crate::i18n::lf(
            "Horos library ({studies} studies): opening {files} images; {keys} key images, {comments} comments, {albums} albums and {smart_kept} smart albums brought over. Left out: {smart} smart albums with rules SekhmetX cannot follow; {missing} images not found on this computer.",
            "Biblioteca de Horos ({studies} estudios): abriendo {files} imágenes; se trajeron {keys} imágenes clave, {comments} comentarios, {albums} álbumes y {smart_kept} álbumes inteligentes. Quedaron fuera: {smart} álbumes inteligentes con reglas que SekhmetX no puede seguir; {missing} imágenes no encontradas en este equipo.",
            &[
                ("studies", &cat.studies),
                ("files", &n_files),
                ("keys", &keys.len()),
                ("comments", &comments_kept),
                ("albums", &cat.albums.len()),
                ("smart_kept", &smart_kept),
                ("smart", &(cat.smart_albums.len() - smart_kept)),
                ("missing", &cat.missing()),
            ],
        ));
    }

    pub(crate) fn start_scan(&mut self, paths: Vec<PathBuf>) {
        let done = Arc::new(AtomicUsize::new(0));
        let total = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = channel();
        let (d, t) = (done.clone(), total.clone());
        std::thread::spawn(move || {
            let index = dicom_index::scan(&paths, &d, &t);
            let _ = tx.send(index);
        });
        self.message = None;
        self.scan = Some(Scan { rx, done, total });
    }

    pub(crate) fn study_at(&self, study_idx: usize) -> Option<&Study> {
        self.index.as_ref()?.studies.get(study_idx)
    }

    fn series_at(&self, sel: (usize, usize)) -> Option<&Series> {
        self.index.as_ref()?.studies.get(sel.0)?.series.get(sel.1)
    }

    pub(crate) fn active_cell(&self) -> &ViewportCell {
        &self.viewports[self.active_viewport]
    }

    pub(crate) fn active_cell_mut(&mut self) -> &mut ViewportCell {
        &mut self.viewports[self.active_viewport]
    }

    pub(crate) fn viewport_series(&self, vp_idx: usize) -> Option<&Series> {
        let sel = self.viewports.get(vp_idx)?.selected?;
        self.series_at(sel)
    }

    fn viewport_study(&self, vp_idx: usize) -> Option<&Study> {
        let (st, _) = self.viewports.get(vp_idx)?.selected?;
        self.study_at(st)
    }

    pub(crate) fn viewport_slice_count(&self, vp_idx: usize) -> usize {
        if let Some(vp) = self.viewports.get(vp_idx)
            && vp.mpr_enabled
                && let (Some(vol), Some(plane)) = (self.viewport_volume(vp_idx), &vp.mpr_plane) {
                    if dot3(plane.normal, vol.slice_dir).abs() > 0.99 && vol.depth > 0 {
                        return vol.depth;
                    }
                    let (lo, hi) = vol.content_span_mm(plane.normal);
                    let step = vol.spacing[0]
                        .min(vol.spacing[1])
                        .min(vol.spacing[2])
                        .clamp(0.5, 2.0);
                    return (((hi - lo) / step).round() as usize + 1).clamp(15, 2048);
                }
        self.viewport_series(vp_idx).map_or(0, |s| s.slices.len())
    }

    fn effective_window(&self, vp_idx: usize, f: &Frame) -> Window {
        let vp = &self.viewports[vp_idx];
        match vp.window.or(vp.series_default) {
            Some(w) => f.requested(w).unwrap_or(f.full_window),
            None => f.default_window(),
        }
    }

    fn window_name(&self, vp_idx: usize, f: &Frame) -> presets::Name {
        let vp = &self.viewports[vp_idx];
        let default = vp
            .series_default
            .map_or_else(|| f.default_window(), |w| f.requested(w).unwrap_or(f.full_window));
        self.presets.name(
            self.effective_window(vp_idx, f),
            Some(f.full_window),
            Some(default),
        )
    }

    pub(crate) fn preset_label(&self) -> String {
        let tr = crate::i18n::tr(self.lang);
        match self.viewport_frame(self.active_viewport) {
            Some(f) => format!(
                "{} {}",
                tr.presets_prefix,
                self.window_name(self.active_viewport, f).label()
            ),
            None => tr.presets_none.into(),
        }
    }

    pub(crate) fn set_active_window(&mut self, w: Option<Window>) {
        let leader_idx = self.active_viewport;
        self.viewports[leader_idx].window = w;
        self.wl_drag = None;
        if self.ortho_mpr_active || self.link_wl {
            let count = self.tiling.cell_count();
            for i in 0..count {
                if self.are_viewports_linked(leader_idx, i) && self.viewports[i].selected.is_some() {
                    self.viewports[i].window = w;
                }
            }
        }
    }

    fn active_clut_table(&self, vp_idx: usize) -> Option<ColorLookupTable> {
        ColourTableBook::table_named(&self.viewports[vp_idx].clut_name)
    }

    pub(crate) fn persist_measures_for(&self, key: &(PathBuf, u32)) {
        if let Some(ref db) = self.db {
            let list: Vec<crate::db::PersistedMeasure> = self
                .measures
                .get(key)
                .map(|v| v.iter().map(Measure::to_persisted).collect())
                .unwrap_or_default();
            let _ = db.save_rois_for_slice(&key.0, key.1, &list);
        }
    }

    pub(crate) fn export_active_png(&self) {
        let vp_idx = self.active_viewport;
        let Some(frame) = self.viewport_frame(vp_idx) else {
            return;
        };
        let vp = &self.viewports[vp_idx];
        let win = vp
            .window
            .and_then(|w| frame.requested(w))
            .unwrap_or_else(|| frame.default_window());
        if let Some(path) = rfd::FileDialog::new()
            .set_file_name("sekhmetx_export.png")
            .add_filter("PNG Image", &["png"])
            .save_file()
        {
            let _ = crate::export::export_frame_png(
                frame,
                win,
                vp.effective_invert(),
                &vp.clut_name,
                vp.convolution_idx,
                &path,
            );
        }
    }

    pub(crate) fn export_active_dicom(&mut self) {
        let vp_idx = self.active_viewport;
        let Some((si, ri)) = self.viewports[vp_idx].selected else {
            return;
        };
        let Some(src_path) = self
            .index
            .as_ref()
            .and_then(|idx| idx.studies.get(si))
            .and_then(|st| st.series.get(ri))
            .and_then(|se| {
                se.slices
                    .get(self.viewports[vp_idx].slice)
                    .or_else(|| se.slices.first())
            })
            .map(|sl| sl.path.clone())
        else {
            return;
        };
        let Some(frame) = self.viewport_frame(vp_idx).cloned() else {
            return;
        };
        let vp = &self.viewports[vp_idx];
        let win = vp
            .window
            .and_then(|w| frame.requested(w))
            .unwrap_or_else(|| frame.default_window());
        let content = if vp.mpr_enabled {
            crate::secondary_capture::ViewContent::OwnPlane
        } else if vp.convolution_idx.is_some()
            || vp
                .mpr_plane
                .as_ref()
                .is_some_and(|p| p.slab_mode != crate::volume::SlabMode::Thin)
            || vp.fusion.enabled
        {
            crate::secondary_capture::ViewContent::DerivedImage
        } else {
            crate::secondary_capture::ViewContent::SourceImage
        };
        let export_rot = if vp.mpr_enabled || (vp.rotation.is_finite() && (vp.rotation % 90.0) == 0.0) {
            vp.rotation
        } else {
            0.0
        };
        let transform = crate::secondary_capture::PixelTransform::from_view_content(
            vp.x_flipped,
            vp.y_flipped,
            export_rot,
            content,
        );
        let Some(out_path) = rfd::FileDialog::new()
            .set_file_name("sekhmetx_export.dcm")
            .add_filter("DICOM Image", &["dcm"])
            .save_file()
        else {
            return;
        };
        match crate::export::export_frame_dicom(&src_path, &frame, win, transform, true, 1, &out_path)
        {
            Ok(()) => {
                self.message = Some(
                    crate::i18n::l("Exported DICOM image.", "Imagen DICOM exportada.").to_string(),
                );
            }
            Err(e) => {
                self.message = Some(crate::i18n::lf(
                    "DICOM export failed: {err}",
                    "Error al exportar DICOM: {err}",
                    &[("err", &e)],
                ));
            }
        }
    }

    pub(crate) fn export_active_series_png(&self) {
        let vp_idx = self.active_viewport;
        let Some((si, ri)) = self.viewports[vp_idx].selected else {
            return;
        };
        let Some(ref idx) = self.index else {
            return;
        };
        let Some(se) = idx.studies.get(si).and_then(|st| st.series.get(ri)) else {
            return;
        };
        let vp = &self.viewports[vp_idx];
        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
            let _ = crate::export::export_series_png(
                &se.slices,
                vp.window,
                vp.effective_invert(),
                &vp.clut_name,
                vp.convolution_idx,
                &dir,
            );
        }
    }

    pub(crate) fn export_active_series_gif(&mut self) {
        let vp_idx = self.active_viewport;
        let Some((si, ri)) = self.viewports[vp_idx].selected else {
            return;
        };
        let Some(ref idx) = self.index else {
            return;
        };
        let Some(se) = idx.studies.get(si).and_then(|st| st.series.get(ri)) else {
            return;
        };
        let vp = &self.viewports[vp_idx];
        let fps = self.fps.clamp(1.0, 60.0);
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Animated GIF", &["gif"])
            .set_file_name("sekhmetx_cine.gif")
            .save_file()
        {
            let slices = match self.viewport_loop_trim(vp_idx) {
                Some(t) => &se.slices[t.range()],
                None => &se.slices[..],
            };
            match crate::export::export_series_gif(
                slices,
                vp.window,
                vp.effective_invert(),
                &vp.clut_name,
                vp.convolution_idx,
                fps,
                &path,
            ) {
                Ok(n) => {
                    self.message = Some(crate::i18n::lf("Exported GIF ({n} frames): {v0}", "GIF exportado ({n} cortes): {v0}", &[("n", &n), ("v0", &path.display())]));
                }
                Err(e) => {
                    self.message = Some(format!("GIF export failed: {e}"));
                }
            }
        }
    }

    /// Splits a multi-b-value MR DWI series into separate sub-series (one per b-value)
    /// using IsiX's `BValueSplit` tag priority and grouping rules.
    pub(crate) fn split_dwi_series(&mut self, si: usize, ri: usize) {
        let Some(ref mut idx) = self.index else {
            return;
        };
        let Some(study) = idx.studies.get_mut(si) else {
            return;
        };
        let Some(base) = study.series.get(ri).cloned() else {
            return;
        };
        let b_vals: Vec<Option<f64>> = base
            .slices
            .iter()
            .map(|s| crate::imaging::mr_maps::BValueSplit::read_from_file(&s.path))
            .collect();
        let groups = crate::imaging::mr_maps::BValueSplit::groups(&b_vals);
        if groups.is_empty() {
            self.message = Some(
                crate::i18n::l("This series does not contain multiple b-values to split", "Esta serie no tiene múltiples valores b para separar")
                .to_string(),
            );
            return;
        }
        let n_groups = groups.len();
        for (gi, g) in groups.into_iter().enumerate() {
            let tag = match g.b_value {
                Some(b) => format!("b={b:.0}"),
                None => "b=?".to_string(),
            };
            let mut sub = base.clone();
            sub.uid = format!("{}.b{}", base.uid, gi + 1);
            sub.description = if base.description.is_empty() {
                format!("DWI [{tag}]")
            } else {
                format!("{} [{tag}]", base.description)
            };
            sub.slices = g.indices.into_iter().map(|i| base.slices[i].clone()).collect();
            study.series.push(sub);
        }
        study.refresh_derived();
        self.message = Some(crate::i18n::lf("Split DWI series into {n_groups} b-value groups", "Serie DWI separada en {n_groups} grupos de valor b", &[("n_groups", &n_groups)]));
    }

    /// Deterministic hash signature of all live ROI lists, used by `RoiUndoQueuePolicy::redo_still_applies`.
    pub(crate) fn measures_signature_of(map: &HashMap<(PathBuf, u32), Vec<Measure>>) -> u64 {
        let mut keys: Vec<&(PathBuf, u32)> = map.keys().collect();
        keys.sort();
        let mut h: u64 = 1469598103934665603;
        let mix = |h: &mut u64, v: u64| {
            *h = (*h ^ v).wrapping_mul(1099511628211);
        };
        for k in keys {
            for b in k.0.to_string_lossy().as_bytes() {
                mix(&mut h, *b as u64);
            }
            mix(&mut h, k.1 as u64);
            if let Some(list) = map.get(k) {
                mix(&mut h, list.len() as u64);
                for m in list {
                    match m {
                        Measure::Length(a, b) => {
                            mix(&mut h, 1);
                            mix(&mut h, a.x.to_bits() as u64);
                            mix(&mut h, a.y.to_bits() as u64);
                            mix(&mut h, b.x.to_bits() as u64);
                            mix(&mut h, b.y.to_bits() as u64);
                        }
                        Measure::Angle(a, v, b) => {
                            mix(&mut h, 2);
                            for p in [a, v, b] {
                                mix(&mut h, p.x.to_bits() as u64);
                                mix(&mut h, p.y.to_bits() as u64);
                            }
                        }
                        Measure::Cobb(a1, b1, a2, b2) => {
                            mix(&mut h, 3);
                            for p in [a1, b1, a2, b2] {
                                mix(&mut h, p.x.to_bits() as u64);
                                mix(&mut h, p.y.to_bits() as u64);
                            }
                        }
                        Measure::Arrow { tip, tail, text } => {
                            mix(&mut h, 4);
                            mix(&mut h, tip.x.to_bits() as u64);
                            mix(&mut h, tip.y.to_bits() as u64);
                            mix(&mut h, tail.x.to_bits() as u64);
                            mix(&mut h, tail.y.to_bits() as u64);
                            for b in text.as_bytes() {
                                mix(&mut h, *b as u64);
                            }
                        }
                        Measure::Oval(a, b) => {
                            mix(&mut h, 5);
                            mix(&mut h, a.x.to_bits() as u64);
                            mix(&mut h, a.y.to_bits() as u64);
                            mix(&mut h, b.x.to_bits() as u64);
                            mix(&mut h, b.y.to_bits() as u64);
                        }
                        Measure::Rect(a, b) => {
                            mix(&mut h, 6);
                            mix(&mut h, a.x.to_bits() as u64);
                            mix(&mut h, a.y.to_bits() as u64);
                            mix(&mut h, b.x.to_bits() as u64);
                            mix(&mut h, b.y.to_bits() as u64);
                        }
                        Measure::Polygon(pts) => {
                            mix(&mut h, 7);
                            mix(&mut h, pts.len() as u64);
                            for p in pts {
                                mix(&mut h, p.x.to_bits() as u64);
                                mix(&mut h, p.y.to_bits() as u64);
                            }
                        }
                        Measure::Pencil(pts) => {
                            mix(&mut h, 8);
                            mix(&mut h, pts.len() as u64);
                            for p in pts {
                                mix(&mut h, p.x.to_bits() as u64);
                                mix(&mut h, p.y.to_bits() as u64);
                            }
                        }
                        Measure::OpenPolygon(pts) => {
                            mix(&mut h, 9);
                            mix(&mut h, pts.len() as u64);
                            for p in pts {
                                mix(&mut h, p.x.to_bits() as u64);
                                mix(&mut h, p.y.to_bits() as u64);
                            }
                        }
                        Measure::Point(p) => {
                            mix(&mut h, 10);
                            mix(&mut h, p.x.to_bits() as u64);
                            mix(&mut h, p.y.to_bits() as u64);
                        }
                        Measure::VolumeLength {
                            a_lps,
                            b_lps,
                            position_revision,
                            ..
                        } => {
                            mix(&mut h, 11);
                            mix(&mut h, *position_revision as u64);
                            for c in a_lps.iter().chain(b_lps.iter()) {
                                mix(&mut h, c.to_bits());
                            }
                        }
                        Measure::VolumePath {
                            points_lps,
                            smoothed,
                            position_revision,
                            ..
                        } => {
                            mix(&mut h, 12);
                            mix(&mut h, *smoothed as u64);
                            mix(&mut h, *position_revision as u64);
                            mix(&mut h, points_lps.len() as u64);
                            for pt in points_lps {
                                for c in pt {
                                    mix(&mut h, c.to_bits());
                                }
                            }
                        }
                        Measure::Brush { name, mask, color } => {
                            mix(&mut h, 13);
                            for b in name.as_bytes() {
                                mix(&mut h, *b as u64);
                            }
                            mix(&mut h, color[0] as u64);
                            mix(&mut h, color[1] as u64);
                            mix(&mut h, color[2] as u64);
                            mix(&mut h, mask.up_left_x as u64);
                            mix(&mut h, mask.up_left_y as u64);
                            mix(&mut h, mask.width as u64);
                            mix(&mut h, mask.height as u64);
                            mix(&mut h, mask.pixel_count() as u64);
                        }
                    }
                }
            }
        }
        h
    }

    /// Clears all ephemeral ROI selection, handle/body drag, and active drawing state so
    /// redraws after batch removal, undo, or redo can never touch stale indices.
    pub(crate) fn clear_roi_interaction_state(&mut self) {
        self.selected_roi = None;
        self.dragging_roi_handle = None;
        self.roi_drag_last_scr = None;
        self.roi_handle_original = None;
        self.dragging_roi_body = None;
        self.brush_stroke = None;
        self.repulsor_undo = None;
        self.arrow_edit_target = None;
        self.drawing.clear();
        self.drawing_lps.clear();
        self.angle_pending = None;
        self.cobb_pending = None;
    }

    /// Returns the index of the selected brush ROI on `key`, or the latest brush ROI on `key`.
    pub(crate) fn target_brush_index_on(&self, key: &(PathBuf, u32)) -> Option<usize> {
        let list = self.measures.get(key)?;
        if let Some((ref sp, sfr, idx)) = self.selected_roi
            && sp == &key.0
            && sfr == key.1
            && matches!(list.get(idx), Some(Measure::Brush { .. }))
        {
            return Some(idx);
        }
        list.iter()
            .rposition(|m| matches!(m, Measure::Brush { .. }))
    }

    /// Applies an IsiX planar morphology filter (`Erode`, `Dilate`, `Close`, `Open`) to the
    /// active Brush ROI on `vp_idx` as a single undoable step.
    pub(crate) fn apply_brush_morphology(
        &mut self,
        vp_idx: usize,
        op: crate::roi::brush::BrushMorphology,
        radius: usize,
    ) {
        let Some(key) = self.viewport_measure_key(vp_idx) else {
            return;
        };
        let Some(b_idx) = self.target_brush_index_on(&key) else {
            self.message = Some(
                crate::i18n::l(
                    "No brush ROI on this slice.",
                    "No hay ningún ROI de pincel en este corte.",
                )
                .to_string(),
            );
            return;
        };
        let mut after = self.measures.get(&key).cloned().unwrap_or_default();
        if let Some(Measure::Brush { mask, .. }) = after.get_mut(b_idx) {
            mask.apply_morphology(op, radius);
            if mask.is_empty() {
                after.remove(b_idx);
            }
        }
        self.apply_roi_batch(vec![(key, after)]);
    }

    /// Merges all Brush ROIs on the current slice into the last Brush ROI (`BrushROIOperations::merge_plan`).
    pub(crate) fn merge_brushes_in_viewport(&mut self, vp_idx: usize) {
        let Some(key) = self.viewport_measure_key(vp_idx) else {
            return;
        };
        let list = self.measures.get(&key).cloned().unwrap_or_default();
        let is_brush: Vec<bool> = list
            .iter()
            .map(|m| matches!(m, Measure::Brush { .. }))
            .collect();
        let Some((target, merged_idxs)) = crate::roi::brush::BrushRoiOperations::merge_plan(&is_brush)
        else {
            return;
        };
        if merged_idxs.is_empty() {
            self.message = Some(
                crate::i18n::l(
                    "Need at least two brush ROIs on this slice to merge.",
                    "Se necesitan al menos dos ROI de pincel en este corte para combinarlos.",
                )
                .to_string(),
            );
            return;
        }
        let mut after = list;
        let to_union: Vec<crate::roi::brush::RoiBrushMask> = merged_idxs
            .iter()
            .filter_map(|&i| match &after[i] {
                Measure::Brush { mask, .. } => Some(mask.clone()),
                _ => None,
            })
            .collect();
        if let Some(Measure::Brush { mask, .. }) = after.get_mut(target) {
            for m in &to_union {
                mask.merge_with(m);
            }
        }
        for &i in merged_idxs.iter().rev() {
            after.remove(i);
        }
        self.apply_roi_batch(vec![(key, after)]);
    }

    /// Converts the selected (or latest) Brush ROI on `vp_idx` into a closed Polygon ROI (`BrushROIOperations::polygon_points`).
    pub(crate) fn convert_brush_to_polygon(&mut self, vp_idx: usize) {
        let Some(key) = self.viewport_measure_key(vp_idx) else {
            return;
        };
        let Some(b_idx) = self.target_brush_index_on(&key) else {
            return;
        };
        let mut after = self.measures.get(&key).cloned().unwrap_or_default();
        let poly_pts = match after.get(b_idx) {
            Some(Measure::Brush { mask, .. }) => {
                let contour = mask.trace_outer_contour();
                let n = contour.len().clamp(12, 48);
                crate::roi::brush::BrushRoiOperations::polygon_points(
                    &contour,
                    (mask.up_left_x, mask.up_left_y),
                    n,
                )
                .into_iter()
                .map(|p| pos2(p.x as f32, p.y as f32))
                .collect::<Vec<_>>()
            }
            _ => Vec::new(),
        };
        if poly_pts.len() < 3 {
            return;
        }
        after[b_idx] = Measure::Polygon(poly_pts);
        self.apply_roi_batch(vec![(key, after)]);
    }

    /// Exports all painted Brush ROIs on the active series as a standard BINARY DICOM SEG (`.dcm`) file.
    pub(crate) fn export_brush_rois_as_dicom_seg(&mut self, vp_idx: usize) {
        let Some(sel) = self.viewports[vp_idx].selected else {
            return;
        };
        let Some(series) = self.viewport_series(vp_idx).cloned() else {
            return;
        };
        let Some(frame) = self.viewport_frame(vp_idx).cloned() else {
            return;
        };
        let width = frame.width as usize;
        let height = frame.height as usize;
        let spacing = self
            .volumes
            .get(&sel)
            .map(|v| v.spacing)
            .unwrap_or_else(|| {
                let (rs, cs) = frame.spacing.unwrap_or((1.0, 1.0));
                [cs, rs, frame.slice_thickness.unwrap_or(1.0)]
            });

        let mut slice_masks = Vec::new();
        for (slice_idx, sref) in series.slices.iter().enumerate() {
            let key = (sref.path.clone(), sref.frame);
            if let Some(list) = self.measures.get(&key) {
                for m in list {
                    if let Measure::Brush { mask, name, .. } = m
                        && !mask.is_empty()
                    {
                        let acc = crate::ui::theme::accent();
                        slice_masks.push((
                            slice_idx,
                            name.clone(),
                            [acc.r(), acc.g(), acc.b()],
                            mask.clone(),
                        ));
                    }
                }
            }
        }
        if slice_masks.is_empty() {
            self.message = Some(
                crate::i18n::l(
                    "No painted Brush ROIs in this series to export as DICOM SEG",
                    "No hay ROI de pincel en esta serie para exportar como DICOM SEG",
                )
                .into(),
            );
            return;
        }
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("DICOM Segmentation", &["dcm"])
            .set_file_name("brush_segmentation.dcm")
            .save_file()
        {
            let ctx = crate::imaging::dicom_seg::SegExportContext::from_series(&series, spacing);
            match crate::imaging::dicom_seg::export_brush_masks_dicom_seg(
                width,
                height,
                &slice_masks,
                &ctx,
                &path,
            ) {
                Ok(()) => {
                    if let Some(st) = self.study_at(sel.0) {
                        self.study_generated_files
                            .entry(st.uid.clone())
                            .or_default()
                            .push(path.clone());
                    }
                    self.message = Some(crate::i18n::lf(
                        "Exported DICOM SEG: {v0}",
                        "Exportado DICOM SEG: {v0}",
                        &[("v0", &path.display())],
                    ));
                }
                Err(e) => {
                    self.message = Some(format!("{e:#}"));
                }
            }
        }
    }

    /// Computes whole-structure 3D volume (`cm³`) and 3D orthogonal diameters (`mm`) across all
    /// slices of `series` that hold a Brush ROI matching `name`.
    pub(crate) fn mask_structure_summary_for_viewport(
        &self,
        vp_idx: usize,
        name: &str,
        frame: &Frame,
    ) -> Option<crate::roi::brush::MaskStructureSummary> {
        let (sy, sx) = frame.spacing?;
        let sel = self.viewports.get(vp_idx)?.selected?;
        let series = self.series_at(sel)?;
        let mut positions = Vec::new();
        let mut slices = Vec::new();
        for (zi, sref) in series.slices.iter().enumerate() {
            if let Some(pos) = sref.slice_location {
                positions.push(pos);
            }
            let key = (sref.path.clone(), sref.frame);
            if let Some(list) = self.measures.get(&key) {
                for m in list {
                    if let Measure::Brush {
                        name: bname, mask, ..
                    } = m
                        && bname == name
                        && !mask.is_empty()
                    {
                        slices.push((zi, mask));
                    }
                }
            }
        }
        if slices.len() < 2 {
            return None;
        }
        let vol_dz = self.volumes.get(&sel).map(|v| v.spacing[2]).unwrap_or(0.0);
        let interval = crate::roi::brush::RoiMaskVolume::slice_interval(
            &positions,
            frame.slice_thickness.unwrap_or(0.0),
            vol_dz,
        )?;
        crate::roi::brush::summarize_mask_structure(&slices, sx, sy, interval)
    }

    /// Starts undoable planar-margin CT bone removal seeded at pixel `[x, y]` on `vp_idx`.
    pub(crate) fn start_bone_removal_at(&mut self, vp_idx: usize, px: [usize; 2]) {
        if self.bone_removal_rx.is_some() {
            return;
        }
        let Some((si, ri)) = self.viewports.get(vp_idx).and_then(|v| v.selected) else {
            return;
        };
        let Some(study) = self.study_at(si) else {
            return;
        };
        let Some(series) = study.series.get(ri) else {
            return;
        };
        if !series.modality.eq_ignore_ascii_case("CT") {
            self.message = Some(
                crate::i18n::l(
                    "Bone removal is available on CT series only.",
                    "La eliminación ósea solo está disponible en series de TC.",
                )
                .to_string(),
            );
            return;
        }
        let study_uid = study.uid.clone();
        let series_uid = series.uid.clone();
        let slice_idx = self.viewports[vp_idx].slice;

        if let Some(vol) = self.volumes.get(&(si, ri)).cloned() {
            let z = slice_idx.min(vol.depth.saturating_sub(1));
            if px[0] >= vol.width || px[1] >= vol.height {
                return;
            }
            let hu = vol.voxel_at(z * vol.width * vol.height + px[1] * vol.width + px[0]);
            if !crate::imaging::bone_removal::CtBoneRemoval::in_threshold(hu) {
                self.message = Some(
                    crate::i18n::l(
                        "Click on a bone to remove it (250–2000 HU).",
                        "Haz clic sobre un hueso para eliminarlo (250–2000 UH).",
                    )
                    .to_string(),
                );
                return;
            }
            let (tx, rx) = std::sync::mpsc::channel();
            self.bone_removal_rx = Some(rx);
            self.message = Some(
                crate::i18n::l("Applying bone removal…", "Aplicando eliminación ósea…").to_string(),
            );
            std::thread::spawn(move || {
                let res =
                    crate::imaging::bone_removal::CtBoneRemoval::grow_volume(&vol, [px[0], px[1], z])
                        .map(|slices| crate::imaging::bone_removal::BoneRemovalEdit {
                            study_uid,
                            series_uid,
                            slices,
                        });
                let _ = tx.send(res);
            });
        } else if let Some(frame) = self.viewport_frame(vp_idx).cloned() {
            let crate::frame::Pixels::Gray(ref pix) = frame.pixels else {
                return;
            };
            match crate::imaging::bone_removal::CtBoneRemoval::grow_single_slice(
                slice_idx,
                frame.width as usize,
                frame.height as usize,
                pix,
                px,
            ) {
                Ok(Some(sl)) => {
                    let edit = crate::imaging::bone_removal::BoneRemovalEdit {
                        study_uid,
                        series_uid,
                        slices: vec![sl],
                    };
                    self.commit_bone_removal_edit(edit);
                }
                Ok(None) | Err(crate::imaging::bone_removal::BoneRemovalError::SeedNotBone) => {
                    self.message = Some(
                        crate::i18n::l(
                            "Click on a bone to remove it (250–2000 HU).",
                            "Haz clic sobre un hueso para eliminarlo (250–2000 UH).",
                        )
                        .to_string(),
                    );
                }
                Err(crate::imaging::bone_removal::BoneRemovalError::InvalidPlane) => {}
            }
        }
    }

    /// Commits a finished `BoneRemovalEdit`, applies it to live 2D/3D buffers, and records Undo.
    pub(crate) fn commit_bone_removal_edit(
        &mut self,
        edit: crate::imaging::bone_removal::BoneRemovalEdit,
    ) {
        if edit.slices.is_empty() {
            self.message = Some(
                crate::i18n::l("No bone region found at that point.", "No se encontró hueso en ese punto.")
                    .to_string(),
            );
            return;
        }
        let n_slices = edit.slices.len();
        self.apply_bone_removal_edit(&edit, true);
        self.bone_undo.push(edit);
        self.bone_redo.clear();
        self.message = Some(crate::i18n::lf(
            "Bone removed across {n} slice(s) (undoable).",
            "Hueso eliminado en {n} corte(s) (se puede deshacer).",
            &[("n", &n_slices)],
        ));
    }

    /// Applies (`removing == true`) or restores (`removing == false`) a `BoneRemovalEdit` across
    /// any loaded `Volume3D`, cached 2D `Frame`s, and viewport render caches.
    pub(crate) fn apply_bone_removal_edit(
        &mut self,
        edit: &crate::imaging::bone_removal::BoneRemovalEdit,
        removing: bool,
    ) {
        let Some(ref idx) = self.index else {
            return;
        };
        let mut target_series: Option<(usize, usize)> = None;
        for (si, st) in idx.studies.iter().enumerate() {
            if st.uid == edit.study_uid {
                for (ri, se) in st.series.iter().enumerate() {
                    if se.uid == edit.series_uid {
                        target_series = Some((si, ri));
                        break;
                    }
                }
            }
        }
        let Some((si, ri)) = target_series else {
            return;
        };

        if let Some(vol_arc) = self.volumes.get_mut(&(si, ri)) {
            let vol = Arc::make_mut(vol_arc);
            for sl in &edit.slices {
                sl.write_to_volume(vol, removing);
            }
            vol.bump_gpu_id();
        }
        for sl in &edit.slices {
            let key = SliceKey {
                scan_gen: self.scan_gen,
                study: si,
                series: ri,
                slice: sl.index,
            };
            if let Some(frame_arc) = self.cache.get_mut(&key) {
                let f = Arc::make_mut(frame_arc);
                if let crate::frame::Pixels::Gray(ref mut pix) = f.pixels {
                    sl.write(pix, removing);
                }
            }
        }
        for vp in &mut self.viewports {
            if vp.selected == Some((si, ri)) {
                vp.rendered = None;
                vp.last_gpu = None;
                vp.mpr_cached = None;
                vp.conv_cached = None;
            }
        }
    }

    /// Undoes the most recent planar CT bone removal edit.
    pub(crate) fn undo_bone_removal(&mut self) {
        if let Some(edit) = self.bone_undo.pop() {
            self.apply_bone_removal_edit(&edit, false);
            self.bone_redo.push(edit);
            self.message = Some(
                crate::i18n::l("Undid bone removal.", "Eliminación ósea deshecha.").to_string(),
            );
        }
    }

    /// Redoes the most recently undone planar CT bone removal edit.
    pub(crate) fn redo_bone_removal(&mut self) {
        if let Some(edit) = self.bone_redo.pop() {
            self.apply_bone_removal_edit(&edit, true);
            self.bone_undo.push(edit);
            self.message = Some(
                crate::i18n::l("Redid bone removal.", "Eliminación ósea rehecha.").to_string(),
            );
        }
    }

    /// Polls any background 3D bone removal worker and applies its result on completion.
    pub(crate) fn poll_bone_removal(&mut self, ctx: &egui::Context) {
        let Some(ref rx) = self.bone_removal_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(edit)) => {
                self.bone_removal_rx = None;
                self.commit_bone_removal_edit(edit);
                ctx.request_repaint();
            }
            Ok(Err(crate::imaging::bone_removal::BoneRemovalError::SeedNotBone)) => {
                self.bone_removal_rx = None;
                self.message = Some(
                    crate::i18n::l(
                        "Click on a bone to remove it (250–2000 HU).",
                        "Haz clic sobre un hueso para eliminarlo (250–2000 UH).",
                    )
                    .to_string(),
                );
            }
            Ok(Err(crate::imaging::bone_removal::BoneRemovalError::InvalidPlane)) => {
                self.bone_removal_rx = None;
                self.message = Some(
                    crate::i18n::l(
                        "Could not run bone removal on this series.",
                        "No se pudo ejecutar la eliminación ósea en esta serie.",
                    )
                    .to_string(),
                );
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.bone_removal_rx = None;
            }
        }
    }

    /// Auto-selects the best default Angio profile whenever the active viewport switches series.
    pub(crate) fn sync_angio_suggested_profile(&mut self, vp_idx: usize) {
        let Some((si, ri)) = self.viewports.get(vp_idx).and_then(|v| v.selected) else {
            return;
        };
        if self.angio_last_series == Some((si, ri)) {
            return;
        }
        self.angio_last_series = Some((si, ri));
        if let Some(st) = self.study_at(si)
            && let Some(se) = st.series.get(ri)
        {
            let text = format!("{} {}", st.description, se.description);
            self.angio_opts.profile = crate::imaging::angio::AngioProfile::suggest(&se.modality, &text);
            self.angio_last_notice = None;
        }
    }

    /// Launches background automatic CTA bone removal or MRA vessel isolation on `vp_idx`.
    pub(crate) fn start_angio_mode(&mut self, vp_idx: usize) {
        if self.angio_rx.is_some() || self.bone_removal_rx.is_some() {
            return;
        }
        let Some((si, ri)) = self.viewports.get(vp_idx).and_then(|v| v.selected) else {
            return;
        };
        let (study_uid, series_uid, modality, desc) = {
            let Some(study) = self.study_at(si) else {
                return;
            };
            let Some(series) = study.series.get(ri) else {
                return;
            };
            (
                study.uid.clone(),
                series.uid.clone(),
                series.modality.trim().to_ascii_uppercase(),
                format!("{} {}", study.description, series.description),
            )
        };
        if (self.angio_opts.profile.is_ct() && modality == "MR")
            || (self.angio_opts.profile.is_mr() && modality == "CT")
        {
            self.angio_opts.profile = crate::imaging::angio::AngioProfile::suggest(&modality, &desc);
        }
        let Some(vol) = self.volumes.get(&(si, ri)).cloned() else {
            self.message = Some(
                crate::i18n::l(
                    "Angio Mode needs a 3D volume — wait a moment for slices to finish loading.",
                    "El Modo Angio necesita un volumen 3D — espera a que terminen de cargar los cortes.",
                )
                .to_string(),
            );
            return;
        };

        let opts = self.angio_opts;
        let (tx, rx) = std::sync::mpsc::channel();
        self.angio_rx = Some(rx);
        self.angio_last_notice = None;
        self.message = Some(
            crate::i18n::l(
                "Running Angio Mode (isolating arterial vessels)…",
                "Ejecutando Modo Angio (aislando estructuras arteriales)…",
            )
            .to_string(),
        );
        std::thread::spawn(move || {
            let res = crate::imaging::angio::compute_angio_mode(&vol, study_uid, series_uid, opts);
            let _ = tx.send((vp_idx, res));
        });
    }

    /// Launches true **3D Digital Subtraction CTA (`Pre-Contrast − Post-Contrast`)** on a
    /// background worker, loading `pre_ri` into a `Volume3D` if not already cached.
    pub(crate) fn start_subtraction_cta(&mut self, vp_idx: usize, pre_ri: usize) {
        if self.angio_rx.is_some() || self.bone_removal_rx.is_some() {
            return;
        }
        let Some((si, ri)) = self.viewports.get(vp_idx).and_then(|v| v.selected) else {
            return;
        };
        if ri == pre_ri {
            return;
        }
        let (study_uid, series_uid, pre_series) = {
            let Some(study) = self.study_at(si) else {
                return;
            };
            let Some(series) = study.series.get(ri) else {
                return;
            };
            let Some(pre_se) = study.series.get(pre_ri) else {
                return;
            };
            (study.uid.clone(), series.uid.clone(), pre_se.clone())
        };
        let Some(post_vol) = self.volumes.get(&(si, ri)).cloned() else {
            self.message = Some(
                crate::i18n::l(
                    "3D Subtraction CTA needs the contrast volume loaded — wait a moment and retry.",
                    "La Sustracción 3D necesita el volumen con contraste cargado — espera un momento y reintenta.",
                )
                .to_string(),
            );
            return;
        };
        let cached_pre = self.volumes.get(&(si, pre_ri)).cloned();
        let opts = self.angio_opts;
        let (tx, rx) = std::sync::mpsc::channel();
        self.angio_rx = Some(rx);
        self.angio_last_notice = None;
        self.message = Some(
            crate::i18n::l(
                "Running 3D Digital Subtraction CTA (registering Pre − Post volumes)…",
                "Ejecutando Sustracción Digital 3D (registrando volúmenes Pre − Post)…",
            )
            .to_string(),
        );
        std::thread::spawn(move || {
            let pre_vol = match cached_pre {
                Some(v) => Some(v),
                None => {
                    let frames: Vec<Arc<crate::frame::Frame>> = pre_series
                        .slices
                        .iter()
                        .filter_map(|sl| crate::frame::load_frame(&sl.path, sl.frame).ok().map(Arc::new))
                        .collect();
                    crate::volume::Volume3D::from_series_checked(&pre_series, &frames, false).ok()
                }
            };
            let res = pre_vol.and_then(|pre| {
                crate::imaging::angio::compute_subtraction_cta(
                    &post_vol, &pre, study_uid, series_uid, opts,
                )
            });
            let _ = tx.send((vp_idx, res));
        });
    }

    /// Switches `vp_idx` to the chosen Angio display mode (`3D MIP`, `3D VR`, or `Thick-Slab MPR MIP`).
    pub(crate) fn apply_angio_view_mode(
        &mut self,
        vp_idx: usize,
        mode: crate::imaging::angio::AngioDisplayMode,
        profile: crate::imaging::angio::AngioProfile,
        window: Window,
    ) {
        if vp_idx >= self.viewports.len() {
            return;
        }
        match mode {
            crate::imaging::angio::AngioDisplayMode::Mip3D => {
                self.disable_viewport_mpr(vp_idx);
                let vp = &mut self.viewports[vp_idx];
                vp.vr_enabled = true;
                vp.vr_mip = true;
                vp.vr_preset = profile.default_vr_preset();
                vp.vr_horos = None;
                vp.vr_shift = 0.0;
                vp.vr_custom_stops.clear();
                vp.window = Some(window);
                vp.rendered = None;
                vp.last_gpu = None;
            }
            crate::imaging::angio::AngioDisplayMode::Vr3D => {
                self.disable_viewport_mpr(vp_idx);
                let vp = &mut self.viewports[vp_idx];
                vp.vr_enabled = true;
                vp.vr_mip = false;
                vp.vr_preset = profile.default_vr_preset();
                vp.vr_horos = None;
                vp.vr_shift = 0.0;
                vp.vr_custom_stops.clear();
                vp.window = Some(window);
                vp.rendered = None;
                vp.last_gpu = None;
            }
            crate::imaging::angio::AngioDisplayMode::ThickSlabMprMip => {
                self.viewports[vp_idx].vr_enabled = false;
                if let Some(vol) = self.viewport_volume(vp_idx).cloned() {
                    let mut plane = MprPlane3D::from_volume_native(&vol);
                    plane.slab_mode = SlabMode::Mip;
                    plane.slab_thickness_mm = profile.default_slab_mm();
                    self.viewports[vp_idx].mpr_enabled = true;
                    self.set_viewport_mpr_plane(vp_idx, plane, true);
                } else {
                    self.request_mpr_mode(vp_idx, false);
                }
                self.viewports[vp_idx].window = Some(window);
                self.viewports[vp_idx].rendered = None;
                self.viewports[vp_idx].last_gpu = None;
            }
            crate::imaging::angio::AngioDisplayMode::KeepView => {
                self.viewports[vp_idx].window = Some(window);
                self.viewports[vp_idx].rendered = None;
                self.viewports[vp_idx].last_gpu = None;
            }
        }
    }

    /// Polls any background Angio Mode worker and applies the undoable mask + display preset.
    pub(crate) fn poll_angio_mode(&mut self, ctx: &egui::Context) {
        let Some(ref rx) = self.angio_rx else {
            return;
        };
        match rx.try_recv() {
            Ok((vp_idx, Some(res))) => {
                self.angio_rx = None;
                let es = self.lang == crate::i18n::Lang::Es;
                let prof_lbl = res.profile.label(es);
                let removed_cm3 = format!("{:.1}", res.removed_cm3);
                let peak = format!("{:.0}", res.peak_arterial_signal);
                let has_edit = !res.edit.slices.is_empty();
                if has_edit {
                    self.apply_bone_removal_edit(&res.edit, true);
                    self.bone_undo.push(res.edit);
                    self.bone_redo.clear();
                }
                self.apply_angio_view_mode(
                    vp_idx,
                    self.angio_display_mode,
                    res.profile,
                    res.recommended_window,
                );
                let summary = if res.profile.is_mr() {
                    crate::i18n::lf(
                        "Angio ({prof}) ready · isolated vessels (peak {peak} · Undo restores original).",
                        "Angio ({prof}) listo · vasos aislados (pico {peak} · Deshacer restaura original).",
                        &[("prof", &prof_lbl), ("peak", &peak)],
                    )
                } else if res.contrast_detected {
                    crate::i18n::lf(
                        "Angio ({prof}) ready · removed {vol} cm³ bone · peak arterial ~{peak} HU (undoable).",
                        "Angio ({prof}) listo · hueso eliminado {vol} cm³ · pico arterial ~{peak} UH (deshacible).",
                        &[("prof", &prof_lbl), ("vol", &removed_cm3), ("peak", &peak)],
                    )
                } else {
                    crate::i18n::lf(
                        "Angio ({prof}): removed {vol} cm³ bone, but low contrast was detected (peak {peak} HU — verify arterial phase).",
                        "Angio ({prof}): hueso eliminado {vol} cm³, pero se detectó bajo contraste (pico {peak} UH — verificar fase arterial).",
                        &[("prof", &prof_lbl), ("vol", &removed_cm3), ("peak", &peak)],
                    )
                };
                self.angio_last_notice = Some(summary.clone());
                self.message = Some(summary);
                ctx.request_repaint();
            }
            Ok((_, None)) => {
                self.angio_rx = None;
                self.message = Some(
                    crate::i18n::l(
                        "Could not run Angio Mode on this series.",
                        "No se pudo ejecutar el Modo Angio en esta serie.",
                    )
                    .to_string(),
                );
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.angio_rx = None;
            }
        }
    }

    /// Applies a multi-slice ROI batch atomically as a single undo step and persists every
    /// modified slice. Empty or no-op batches leave undo/redo stacks untouched and return `false`.
    pub(crate) fn apply_roi_batch(&mut self, edits: Vec<((PathBuf, u32), Vec<Measure>)>) -> bool {
        let mut batch = Vec::new();
        for (key, after) in edits {
            let before = self.measures.get(&key).cloned().unwrap_or_default();
            if before != after {
                batch.push((key, before, after));
            }
        }
        if batch.is_empty() {
            return false;
        }
        for (key, _, after) in &batch {
            if after.is_empty() {
                self.measures.remove(key);
            } else {
                self.measures.insert(key.clone(), after.clone());
            }
        }
        let touched: Vec<(PathBuf, u32)> = batch.iter().map(|(k, _, _)| k.clone()).collect();
        self.roi_undo.push_batch(batch);
        self.clear_roi_interaction_state();
        for key in &touched {
            self.persist_measures_for(key);
        }
        true
    }

    /// Appends one ROI to `key` as an atomic undoable edit and persists it, returning its new index.
    pub(crate) fn commit_single_roi(&mut self, key: (PathBuf, u32), m: Measure) -> Option<usize> {
        let mut after = self.measures.get(&key).cloned().unwrap_or_default();
        let idx = after.len();
        after.push(m);
        if self.apply_roi_batch(vec![(key, after)]) {
            Some(idx)
        } else {
            None
        }
    }

    /// Records a single-slice ROI edit `(before -> after)` after an interactive drag finishes.
    pub(crate) fn record_completed_roi_edit(&mut self, key: (PathBuf, u32), before: Vec<Measure>) {
        let after = self.measures.get(&key).cloned().unwrap_or_default();
        if before != after {
            self.roi_undo.push_batch(vec![(key.clone(), before, after)]);
            self.persist_measures_for(&key);
        }
    }

    /// Safely clears all ROIs on the active slice (including any cross-slice ROIs anchored on it)
    /// as one atomic undo step and clears stale selection/drag state.
    pub(crate) fn clear_rois_for_viewport(&mut self, vp_idx: usize) {
        let Some(k) = self.viewport_measure_key(vp_idx) else {
            return;
        };
        if self.apply_roi_batch(vec![(k.clone(), Vec::new())]) {
            self.roi_callout_offsets
                .retain(|(p, fr, _), _| !(*p == k.0 && *fr == k.1));
        }
    }

    /// Restores the previous atomic ROI batch from the undo stack (`Ctrl+Z` / `Cmd+Z`).
    pub(crate) fn undo_last_roi(&mut self) {
        let Some(touched) = self
            .roi_undo
            .undo(&mut self.measures, Self::measures_signature_of)
        else {
            return;
        };
        self.clear_roi_interaction_state();
        for key in &touched {
            self.persist_measures_for(key);
        }
        self.message = Some(
            crate::i18n::l("Undid last ROI change", "Último cambio de ROI deshecho").to_string(),
        );
    }

    /// Re-applies the last undone atomic ROI batch (`Ctrl+Y` / `Ctrl+Shift+Z`).
    pub(crate) fn redo_last_roi(&mut self) {
        let Some(touched) = self
            .roi_undo
            .redo(&mut self.measures, Self::measures_signature_of)
        else {
            return;
        };
        self.clear_roi_interaction_state();
        for key in &touched {
            self.persist_measures_for(key);
        }
        self.message = Some(
            crate::i18n::l("Redid last ROI change", "Último cambio de ROI rehecho").to_string(),
        );
    }

    /// Copies the selected ROI (or all ROIs on the active slice if none is selected) together
    /// with the active image's spacing and 3D patient geometry.
    pub(crate) fn copy_active_rois(&mut self, vp_idx: usize) {
        let Some(frame) = self.viewport_frame(vp_idx).cloned() else {
            return;
        };
        let series_uid = self
            .viewport_series(vp_idx)
            .map(|s| s.uid.clone())
            .unwrap_or_default();
        let copy_frame = crate::roi::association::RoiCopyFrame::from_frame(&frame, series_uid);

        let copied: Vec<Measure> = if let Some((ref sp, sfr, idx)) = self.selected_roi
            && let Some(m) = self.measures.get(&(sp.clone(), sfr)).and_then(|v| v.get(idx))
        {
            vec![m.clone()]
        } else if let Some(k) = self.viewport_measure_key(vp_idx) {
            self.measures.get(&k).cloned().unwrap_or_default()
        } else {
            Vec::new()
        };

        if copied.is_empty() {
            self.message = Some(
                crate::i18n::l("No ROIs on this image to copy.", "No hay ROIs en esta imagen para copiar.")
                    .to_string(),
            );
            return;
        }
        let count = copied.len();
        self.roi_clipboard = Some(RoiClipboard {
            source: copy_frame,
            measures: copied,
        });
        self.message = Some(crate::i18n::lf(
            "Copied {count} ROI(s).",
            "Se copiaron {count} ROI(s).",
            &[("count", &count)],
        ));
    }

    /// Pastes copied ROIs onto `vp_idx`'s active slice, preserving physical size and position in mm
    /// across different pixel spacings (or drawn pixel coordinates for unpositioned radiographs),
    /// committed as a single atomic undo step.
    pub(crate) fn paste_rois_to_viewport(&mut self, vp_idx: usize) {
        let Some(clip) = self.roi_clipboard.clone() else {
            return;
        };
        let Some(frame) = self.viewport_frame(vp_idx).cloned() else {
            return;
        };
        let Some(k) = self.viewport_measure_key(vp_idx) else {
            return;
        };
        let series_uid = self
            .viewport_series(vp_idx)
            .map(|s| s.uid.clone())
            .unwrap_or_default();
        let dst_frame = crate::roi::association::RoiCopyFrame::from_frame(&frame, series_uid);

        let mut after = self.measures.get(&k).cloned().unwrap_or_default();
        let mut pasted = 0usize;
        let mut spacing_changes = Vec::new();
        for m in &clip.measures {
            if let Some((mapped, kept_pixels)) = m.remap_for_paste(&clip.source, &dst_frame)
                && !mapped.is_degenerate()
            {
                if !mapped.is_volume_measure()
                    && let Some(ch) = crate::roi::association::detect_paste_spacing_change(
                        &clip.source,
                        &dst_frame,
                        kept_pixels,
                    )
                {
                    spacing_changes.push(ch);
                }
                after.push(mapped);
                pasted += 1;
            }
        }
        if pasted == 0 {
            self.message = Some(
                crate::i18n::l(
                    "Copied ROI(s) do not fit this image.",
                    "Los ROI copiados no corresponden a esta imagen.",
                )
                .to_string(),
            );
            return;
        }
        self.apply_roi_batch(vec![(k, after)]);
        let notes = crate::roi::association::spacing_notes(&spacing_changes);
        if let Some(first_note) = notes.first() {
            self.message = Some(first_note.clone());
        } else {
            self.message = Some(crate::i18n::lf(
                "Pasted {count} ROI(s).",
                "Se pegaron {count} ROI(s).",
                &[("count", &pasted)],
            ));
        }
    }

    /// Mirrors the selected ROI (or the most recent ROI on the active slice) left-to-right across
    /// the image vertical midline, appending it as a single undoable step.
    pub(crate) fn mirror_selected_roi_horizontal(&mut self, vp_idx: usize) {
        let Some(frame) = self.viewport_frame(vp_idx).cloned() else {
            return;
        };
        let Some(k) = self.viewport_measure_key(vp_idx) else {
            return;
        };
        let Some(list) = self.measures.get(&k) else {
            return;
        };
        let src_measure = if let Some((ref sp, sfr, idx)) = self.selected_roi
            && *sp == k.0
            && sfr == k.1
            && let Some(m) = list.get(idx)
        {
            Some(m.clone())
        } else {
            list.last().cloned()
        };
        let Some(src_measure) = src_measure else {
            return;
        };
        let Some(mirrored) = src_measure.mirror_horizontal(frame.width) else {
            self.message = Some(
                crate::i18n::l(
                    "Only 2D ROIs can be mirrored horizontally.",
                    "Solo los ROI 2D pueden espejarse horizontalmente.",
                )
                .to_string(),
            );
            return;
        };
        let mut after = list.clone();
        let new_idx = after.len();
        after.push(mirrored);
        self.apply_roi_batch(vec![(k.clone(), after)]);
        self.selected_roi = Some((k.0, k.1, new_idx));
        self.message = Some(
            crate::i18n::l(
                "Mirrored ROI added across image midline (L↔R).",
                "ROI espejado añadido respecto a la línea media (I↔D).",
            )
            .to_string(),
        );
    }

    /// Clones the selected ROI (or all ROIs on the active slice) to all other linked viewports
    /// (or all other loaded viewports in the grid when unlinked), preserving physical mm geometry
    /// across differing pixel spacings in a single atomic undo step.
    pub(crate) fn clone_roi_to_linked_viewports(&mut self, vp_idx: usize) {
        let Some(src_frame_raw) = self.viewport_frame(vp_idx).cloned() else {
            return;
        };
        let Some(src_key) = self.viewport_measure_key(vp_idx) else {
            return;
        };
        let src_series_uid = self
            .viewport_series(vp_idx)
            .map(|s| s.uid.clone())
            .unwrap_or_default();
        let src_frame =
            crate::roi::association::RoiCopyFrame::from_frame(&src_frame_raw, src_series_uid);

        let to_clone: Vec<Measure> = if let Some((ref sp, sfr, idx)) = self.selected_roi
            && *sp == src_key.0
            && sfr == src_key.1
            && let Some(m) = self.measures.get(&src_key).and_then(|v| v.get(idx))
        {
            vec![m.clone()]
        } else {
            self.measures.get(&src_key).cloned().unwrap_or_default()
        };
        if to_clone.is_empty() {
            return;
        }

        let cell_count = self.tiling.cell_count();
        let my_group = self.viewports[vp_idx].link_group;
        let targets: Vec<usize> = (0..cell_count)
            .filter(|&i| {
                i != vp_idx
                    && self.viewports[i].selected.is_some()
                    && (my_group == 0 || self.viewports[i].link_group == my_group)
            })
            .collect();

        let mut pending: HashMap<(PathBuf, u32), Vec<Measure>> = HashMap::new();
        let mut target_vp_count = 0usize;
        let mut cloned_total = 0usize;

        for other in targets {
            let Some(dst_frame_raw) = self.viewport_frame(other).cloned() else {
                continue;
            };
            let Some(dst_key) = self.viewport_measure_key(other) else {
                continue;
            };
            if dst_key == src_key {
                continue;
            }
            let dst_series_uid = self
                .viewport_series(other)
                .map(|s| s.uid.clone())
                .unwrap_or_default();
            let dst_frame =
                crate::roi::association::RoiCopyFrame::from_frame(&dst_frame_raw, dst_series_uid);

            let entry = pending
                .entry(dst_key.clone())
                .or_insert_with(|| self.measures.get(&dst_key).cloned().unwrap_or_default());
            let mut added_here = 0usize;
            for m in &to_clone {
                if let Some((mapped, _)) = m.remap_for_paste(&src_frame, &dst_frame)
                    && !mapped.is_degenerate()
                {
                    entry.push(mapped);
                    added_here += 1;
                }
            }
            if added_here > 0 {
                target_vp_count += 1;
                cloned_total += added_here;
            }
        }

        if cloned_total == 0 {
            self.message = Some(
                crate::i18n::l(
                    "No compatible linked viewport found to clone ROI(s).",
                    "No se encontró un visor enlazado compatible para clonar los ROI.",
                )
                .to_string(),
            );
            return;
        }
        let batch: Vec<((PathBuf, u32), Vec<Measure>)> = pending.into_iter().collect();
        self.apply_roi_batch(batch);
        self.message = Some(crate::i18n::lf(
            "Cloned {count} ROI(s) to {vps} viewport(s).",
            "Se clonaron {count} ROI(s) a {vps} visor(es).",
            &[("count", &cloned_total), ("vps", &target_vp_count)],
        ));
    }

    /// Returns `(storage_key, index_in_vec, Measure)` for all cross-slice patient-space ROIs
    /// belonging to the active viewport's series or frame of reference.
    pub(crate) fn volume_measures_for_viewport(
        &self,
        vp_idx: usize,
        frame: &Frame,
    ) -> Vec<((PathBuf, u32), usize, Measure)> {
        let active_series_uid = self
            .viewport_series(vp_idx)
            .map(|s| s.uid.as_str())
            .unwrap_or("");
        let active_for = frame.frame_of_reference_uid.as_deref().unwrap_or("");
        let mut keys: Vec<&(PathBuf, u32)> = self.measures.keys().collect();
        keys.sort();
        let mut out = Vec::new();
        for k in keys {
            if let Some(list) = self.measures.get(k) {
                for (idx, m) in list.iter().enumerate() {
                    let matches = match m {
                        Measure::VolumeLength {
                            series_uid,
                            frame_of_reference_uid,
                            ..
                        }
                        | Measure::VolumePath {
                            series_uid,
                            frame_of_reference_uid,
                            ..
                        } => {
                            (!active_series_uid.is_empty() && series_uid == active_series_uid)
                                || (!active_for.is_empty() && frame_of_reference_uid == active_for)
                        }
                        _ => false,
                    };
                    if matches {
                        out.push((k.clone(), idx, m.clone()));
                    }
                }
            }
        }
        out
    }

    /// Upgrades any legacy pre-revision-2 patient-space measurements in the active viewport's
    /// series once when a calibrated 3D frame enters the viewer (`ROIPatientPositionRevision`).
    pub(crate) fn upgrade_legacy_volume_measures_for_frame(
        &mut self,
        series_uid: &str,
        frame: &Frame,
    ) {
        let Some(series_plane) = crate::roi::patient_space::RevisionPlane::from_frame(frame) else {
            return;
        };
        let mut to_persist = Vec::new();
        for (k, list) in &mut self.measures {
            let mut changed = false;
            for m in list.iter_mut() {
                match m {
                    Measure::VolumeLength {
                        a_lps,
                        b_lps,
                        series_uid: suid,
                        position_revision,
                        ..
                    } if suid == series_uid
                        && !crate::roi::patient_space::RoiPatientPositionRevision::is_current(
                            *position_revision,
                        ) =>
                    {
                        if let Some((na, nb)) =
                            crate::roi::patient_space::RoiPatientPositionRevision::upgrade_length(
                                *a_lps,
                                *b_lps,
                                *position_revision,
                                None,
                                None,
                                Some(&series_plane),
                            )
                        {
                            *a_lps = na;
                            *b_lps = nb;
                            *position_revision =
                                crate::roi::patient_space::RoiPatientPositionRevision::CURRENT;
                            changed = true;
                        }
                    }
                    Measure::VolumePath {
                        points_lps,
                        series_uid: suid,
                        position_revision,
                        ..
                    } if suid == series_uid
                        && !crate::roi::patient_space::RoiPatientPositionRevision::is_current(
                            *position_revision,
                        ) =>
                    {
                        if let Some(updated) =
                            crate::roi::patient_space::RoiPatientPositionRevision::upgrade_path(
                                points_lps,
                                *position_revision,
                                Some(&series_plane),
                            )
                        {
                            *points_lps = updated;
                            *position_revision =
                                crate::roi::patient_space::RoiPatientPositionRevision::CURRENT;
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
            if changed {
                to_persist.push(k.clone());
            }
        }
        for k in to_persist {
            self.persist_measures_for(&k);
        }
    }

    pub(crate) fn now_unix_secs() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    /// Marks `study_uid` as opened and adds it to the front of `RecentStudies` (IsiX 6.1.5).
    pub(crate) fn record_study_opened(&mut self, study_uid: &str) {
        if study_uid.is_empty() {
            return;
        }
        let now = Self::now_unix_secs();
        let added = self.study_added_at.get(study_uid).copied();
        if let Some(ts) = crate::db_rules::StudyOpening::date_opened_after(
            crate::db_rules::StudyOpenMark::Opened,
            now,
            added,
            self.study_opening_start,
        ) {
            self.study_opened_at.insert(study_uid.to_string(), ts);
        }
        self.recent_studies
            .add(study_uid.to_string(), "default", None, 20);
        if let Some(ref db) = self.db {
            let s = crate::settings::AppSettings::new(db);
            s.set_study_opened_at(&self.study_opened_at);
            s.set_recent_studies(&self.recent_studies);
        }
    }

    /// Saves the currently open study's layout & per-viewport reading state ("reopen where you left off").
    pub(crate) fn save_active_study_session(&self) {
        let Some((active_si, _)) = self.viewports[self.active_viewport].selected else {
            return;
        };
        let Some(study_uid) = self.study_at(active_si).map(|s| s.uid.clone()) else {
            return;
        };
        let Some(ref db) = self.db else { return };
        let cell_count = self.tiling.cell_count();
        let mut vps = Vec::with_capacity(cell_count);
        for vp in self.viewports.iter().take(cell_count) {
            let state = vp.selected.and_then(|(si, ri)| {
                if si != active_si {
                    return None;
                }
                let series_uid = self.study_at(si)?.series.get(ri)?.uid.clone();
                Some(crate::db::ViewportSessionState {
                    series_uid,
                    slice: vp.slice,
                    window_level: vp.window.map(|w| w.level),
                    window_width: vp.window.map(|w| w.width),
                    invert: vp.invert,
                    clut_name: vp.clut_name.clone(),
                    zoom: vp.zoom,
                })
            });
            vps.push(state);
        }
        let session = crate::db::StudySessionState {
            rows: self.tiling.rows,
            columns: self.tiling.columns,
            active_viewport: self.active_viewport.min(cell_count.saturating_sub(1)),
            viewports: vps,
        };
        let _ = db.save_study_session(&study_uid, &session);
    }

    /// Restores a previously saved reading session for study `si`, returning `true` if restored.
    pub(crate) fn restore_study_session(&mut self, si: usize) -> bool {
        let Some(study) = self.study_at(si).cloned() else {
            return false;
        };
        let Some(session) = self
            .db
            .as_ref()
            .and_then(|db| db.load_study_session(&study.uid).ok().flatten())
        else {
            return false;
        };
        let rows = session.rows.clamp(1, 4);
        let cols = session.columns.clamp(1, 4);
        self.tiling = ViewportTiling { rows, columns: cols };
        let cell_count = self.tiling.cell_count();
        let mut restored_any = false;
        for (vp_idx, slot) in session.viewports.iter().take(cell_count).enumerate() {
            if let Some(vs) = slot
                && let Some(ri) = study.series.iter().position(|s| s.uid == vs.series_uid)
            {
                self.assign_series_to_viewport(vp_idx, Some((si, ri)));
                let max_sl = study.series[ri].slices.len().saturating_sub(1);
                let vp = &mut self.viewports[vp_idx];
                vp.slice = vs.slice.min(max_sl);
                if let (Some(wl), Some(ww)) = (vs.window_level, vs.window_width)
                    && wl.is_finite()
                    && ww.is_finite()
                    && ww > 0.0
                {
                    vp.window = Some(Window::new(wl, ww));
                }
                vp.invert = vs.invert;
                if !vs.clut_name.is_empty() {
                    vp.clut_name = vs.clut_name.clone();
                }
                if vs.zoom.is_finite() && vs.zoom > 0.05 {
                    vp.zoom = vs.zoom;
                }
                restored_any = true;
            }
        }
        if restored_any {
            self.active_viewport = session.active_viewport.min(cell_count.saturating_sub(1));
            self.message = Some(
                crate::i18n::l(
                    "Restored previous reading session for this study.",
                    "Sesión de lectura previa restaurada para este estudio.",
                )
                .to_string(),
            );
        }
        restored_any
    }

    /// Starts pixel-verified lossless RLE archive compression for study `si` on a background thread.
    pub(crate) fn start_lossless_compress_study(&mut self, si: usize) {
        if self.compress_busy {
            self.message = Some(
                crate::i18n::l(
                    "A lossless compression job is already running.",
                    "Ya hay una compresión sin pérdida en curso.",
                )
                .to_string(),
            );
            return;
        }
        let Some(study) = self.study_at(si).cloned() else {
            return;
        };
        let label = if study.description.trim().is_empty() {
            study.patient_name.replace('^', " ")
        } else {
            study.description.clone()
        };
        let paths: Vec<PathBuf> = study
            .series
            .iter()
            .flat_map(|se| se.slices.iter().map(|sl| sl.path.clone()))
            .collect();
        let (tx, rx) = std::sync::mpsc::channel();
        self.compress_rx = Some(rx);
        self.compress_busy = true;
        self.message = Some(
            crate::i18n::l(
                "Compressing & verifying study pixels bit-for-bit…",
                "Comprimiendo y verificando píxeles del estudio bit a bit…",
            )
            .to_string(),
        );
        std::thread::spawn(move || {
            let report = crate::imaging::archive_compress::compress_study_files_verified(&paths);
            let _ = tx.send((label, report));
        });
    }

    /// Syncs current AI anatomy overlay structures & 3D lesion volumetry into `self.ai_review`
    /// and saves `ai_findings.json`.
    pub(crate) fn sync_ai_review_from_overlay(&mut self) {
        let Some((si, _)) = self.viewports[self.active_viewport].selected else {
            return;
        };
        let Some(study_uid) = self.study_at(si).map(|s| s.uid.clone()) else {
            return;
        };
        let mut incoming: Vec<crate::imaging::ai_review::AiFinding> = Vec::new();
        if let Some(ref ov) = self.anatomy_overlay
            && ov.series_key.0 == si
        {
            for s in &ov.structures {
                if s.volume_cm3 > 0.0 {
                    incoming.push(crate::imaging::ai_review::AiFinding::new(
                        format!("seg_{}", s.id),
                        s.name.clone(),
                        format!("{:.1} cm³", s.volume_cm3),
                    ));
                }
            }
        }
        if let Some(ref sum) = self.grow3d_last_summary {
            incoming.push(crate::imaging::ai_review::AiFinding::new(
                "grow3d_lesion",
                self.grow3d_name.clone(),
                sum.clone(),
            ));
        }
        if !incoming.is_empty() {
            self.ai_review.merge_findings(&study_uid, incoming);
            self.ai_review
                .save(&crate::crash_log::app_data_dir().join("ai_findings.json"));
        }
    }

    /// Manually sets a study's opened/not-opened state following IsiX `StudyOpening` rules.
    pub(crate) fn set_study_opened_mark(
        &mut self,
        study_uid: &str,
        mark: crate::db_rules::StudyOpenMark,
    ) {
        let now = Self::now_unix_secs();
        let added = *self
            .study_added_at
            .entry(study_uid.to_string())
            .or_insert(now);
        match crate::db_rules::StudyOpening::date_opened_after(
            mark,
            now,
            Some(added),
            self.study_opening_start,
        ) {
            Some(ts) => {
                self.study_opened_at.insert(study_uid.to_string(), ts);
            }
            None => {
                self.study_opened_at.remove(study_uid);
            }
        }
        if let Some(ref db) = self.db {
            let s = crate::settings::AppSettings::new(db);
            s.set_study_added_at(&self.study_added_at);
            s.set_study_opened_at(&self.study_opened_at);
        }
    }

    /// True when `study_uid` counts as unread / not opened (`StudyOpening::is_not_opened`).
    pub(crate) fn is_study_not_opened(&self, study_uid: &str) -> bool {
        crate::db_rules::StudyOpening::is_not_opened(
            self.study_opened_at.get(study_uid).copied(),
            self.study_added_at.get(study_uid).copied(),
            self.study_opening_start,
        )
    }

    /// Computes the IsiX 6.1.5 study mark (rank number, palette colour, and `is_previous` flag)
    /// for `vp_idx`, supporting lone-window previous-study colouring by default.
    pub(crate) fn viewport_study_mark(
        &self,
        vp_idx: usize,
    ) -> Option<crate::study_marks::StudyMark> {
        let idx = self.index.as_ref()?;
        let (sel_si, _) = self.viewports.get(vp_idx)?.selected?;
        let target_study = idx.studies.get(sel_si)?;
        let patient_id = if !target_study.patient_id.trim().is_empty() {
            target_study.patient_id.as_str()
        } else {
            target_study.patient_name.as_str()
        };
        let target_key = crate::study_marks::PreviousStudyRule::patient_key(patient_id)?;

        // Gather all studies of this patient in the local library.
        let mut patient_studies: Vec<(String, Option<crate::study_marks::CalendarDay>)> = Vec::new();
        for st in &idx.studies {
            let pid = if !st.patient_id.trim().is_empty() {
                st.patient_id.as_str()
            } else {
                st.patient_name.as_str()
            };
            if crate::study_marks::PreviousStudyRule::patient_key(pid).as_deref()
                == Some(target_key.as_str())
            {
                patient_studies.push((
                    st.uid.clone(),
                    crate::study_marks::CalendarDay::parse_dicom_date(&st.date),
                ));
            }
        }
        let newest_in_db =
            crate::study_marks::PreviousStudyRule::newest(patient_studies.iter().map(|(_, d)| *d));

        // Build open-window study list across visible viewports.
        let cell_count = self.tiling.cell_count().min(self.viewports.len());
        let mut open_studies = Vec::new();
        let mut target_open_idx = None;
        for (i, vp) in self.viewports.iter().enumerate().take(cell_count) {
            if let Some((si, _)) = vp.selected
                && let Some(st) = idx.studies.get(si)
            {
                let pid = if !st.patient_id.trim().is_empty() {
                    st.patient_id.as_str()
                } else {
                    st.patient_name.as_str()
                };
                if i == vp_idx {
                    target_open_idx = Some(open_studies.len());
                }
                let db_newest = if crate::study_marks::PreviousStudyRule::patient_key(pid).as_deref()
                    == Some(target_key.as_str())
                {
                    newest_in_db
                } else {
                    None
                };
                open_studies.push(crate::study_marks::OpenStudy {
                    patient: pid.to_string(),
                    date: crate::study_marks::CalendarDay::parse_dicom_date(&st.date),
                    newest_in_database: db_newest,
                });
            }
        }
        let open_pos = target_open_idx?;
        let prev_set = crate::study_marks::PreviousStudyRule::previous_indices(
            &open_studies,
            crate::study_marks::PreviousStudyReference::Database,
        );
        let is_previous = prev_set.contains(&open_pos);
        crate::study_marks::study_mark_for_patient(
            &target_study.uid,
            &patient_studies,
            is_previous,
            self.previous_exam_colours_lone_window,
            open_studies.len(),
        )
    }

    /// Checks `COPIED.noindex` inside the managed studies directory for any batches left behind by
    /// an earlier interrupted import (`CopiedFilesJournal`) and queues unindexed files for scanning.
    pub(crate) fn recover_copied_files_journal(&mut self) {
        let studies_dir = crate::db::managed_studies_dir();
        let db_dir = studies_dir.parent().unwrap_or(&studies_dir);
        let journal = crate::db_rules::CopiedFilesJournal::new(db_dir, &studies_dir);
        let entries = journal.entries_left_by_earlier_runs();
        if entries.is_empty() {
            return;
        }
        let mut indexed: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
        if let Some(ref idx) = self.index {
            for st in &idx.studies {
                for se in &st.series {
                    for sl in &se.slices {
                        indexed.insert(sl.path.clone());
                    }
                }
            }
        }
        let mut to_scan = Vec::new();
        for entry in entries {
            journal.adopt(&entry);
            if let Some(batch) = journal.read(&entry) {
                to_scan.extend(crate::db_rules::CopiedFilesJournal::to_index(
                    &batch, &indexed,
                ));
            }
            if crate::db_rules::CopiedFilesJournal::is_indexed(true, false) {
                journal.clear(&entry);
            }
        }
        if !to_scan.is_empty() {
            self.start_scan(to_scan);
        }
    }

    /// Generates an in-memory ADC (`is_adc = true`, in `10⁻⁶ mm²/s`) or T2 (`is_adc = false`, in `ms`)
    /// parametric map series from a multi-b DWI or multi-echo MR series and selects it.
    pub(crate) fn generate_mr_map(&mut self, si: usize, ri: usize, is_adc: bool) {
        let base = match self
            .index
            .as_ref()
            .and_then(|idx| idx.studies.get(si))
            .and_then(|st| st.series.get(ri))
        {
            Some(s) => s.clone(),
            None => return,
        };
        if base.slices.len() < 2 {
            return;
        }

        // Read per-slice parameter (b-value for ADC, EchoTime ms for T2) and 3D origin.
        let params: Vec<Option<f64>> = base
            .slices
            .iter()
            .map(|s| {
                if is_adc {
                    crate::imaging::mr_maps::BValueSplit::read_from_file(&s.path)
                } else {
                    crate::imaging::mr_maps::MrMapFit::read_echo_time_ms(&s.path)
                }
            })
            .collect();
        let origins: Vec<[f64; 3]> = base
            .slices
            .iter()
            .enumerate()
            .map(|(i, s)| s.position.unwrap_or([0.0, 0.0, s.slice_location.unwrap_or(i as f64)]))
            .collect();
        let groups = crate::imaging::mr_maps::MrMapFit::echo_groups_by_origin(&origins);

        let mut map_slices = Vec::new();
        let mut map_frames = Vec::new();
        for group in groups {
            let mut valid_items: Vec<(f64, usize)> = group
                .into_iter()
                .filter_map(|idx| Some((params[idx]?, idx)))
                .collect();
            valid_items.sort_by(|a, b| a.0.total_cmp(&b.0));
            if valid_items.len() < 2
                || (valid_items.last().unwrap().0 - valid_items[0].0).abs() < 1e-3
            {
                continue;
            }
            let mut loaded = Vec::new();
            let mut xs = Vec::new();
            for (x_val, idx) in &valid_items {
                let sl = &base.slices[*idx];
                if let Ok(fr) = crate::frame::load_frame(&sl.path, sl.frame) {
                    loaded.push(fr);
                    xs.push(*x_val);
                }
            }
            if loaded.len() < 2 {
                continue;
            }
            let (w, h) = (loaded[0].width, loaded[0].height);
            let grays: Vec<&[f32]> = loaded
                .iter()
                .filter_map(|f| match &f.pixels {
                    crate::frame::Pixels::Gray(v) if f.width == w && f.height == h => Some(v.as_slice()),
                    _ => None,
                })
                .collect();
            if grays.len() < 2 {
                continue;
            }
            let fitted = if is_adc {
                crate::imaging::mr_maps::MrMapFit::fit_adc_um2_per_s(&grays, &xs[..grays.len()], 10.0)
            } else {
                crate::imaging::mr_maps::MrMapFit::fit_t2_ms(&grays, &xs[..grays.len()], 10.0)
            };
            let full = crate::imaging::window::full(&fitted, false);
            let template = &loaded[0];
            let frame = Arc::new(Frame {
                width: w,
                height: h,
                pixels: crate::frame::Pixels::Gray(fitted),
                stored_window: Some(if is_adc {
                    Window::new(1000.0, 2000.0)
                } else {
                    Window::new(100.0, 200.0)
                }),
                full_window: full,
                bits_window: None,
                inverts: false,
                voi_lut_applied: false,
                slope: 1.0,
                spacing: template.spacing,
                pixel_ratio: template.pixel_ratio,
                origin: template.origin,
                orientation: template.orientation,
                is_3d_plane: template.is_3d_plane,
                frame_of_reference_uid: template.frame_of_reference_uid.clone(),
                slice_thickness: template.slice_thickness,
                slice_location: template.slice_location,
                value_unit: if is_adc { "×10⁻⁶ mm²/s" } else { "ms" },
                suv_factor: None,
                scale_basis: crate::scale_basis::ScaleBasis::PatientPlane,
            });
            map_slices.push(base.slices[valid_items[0].1].clone());
            map_frames.push(frame);
        }

        if map_frames.is_empty() {
            self.message = Some(
                if is_adc {
                    crate::i18n::l("No slices with multiple b-values at the same position found for ADC", "No se encontraron cortes con múltiples valores b en la misma posición para ADC")
                } else { crate::i18n::l("No slices with multiple echo times (TE) found for T2 map", "No se encontraron cortes con múltiples tiempos de eco (TE) para mapa T2") }
                .to_string(),
            );
            return;
        }

        let new_ri = if let Some(ref mut idx) = self.index
            && let Some(study) = idx.studies.get_mut(si)
        {
            let tag = if is_adc { "ADC Map" } else { "T2 Map" };
            let mut map_series = base.clone();
            map_series.uid = format!("{}.{}", base.uid, if is_adc { "adc" } else { "t2" });
            map_series.description = if base.description.is_empty() {
                format!("[{tag}]")
            } else {
                format!("{} [{tag}]", base.description)
            };
            map_series.slices = map_slices;
            let idx_new = study.series.len();
            study.series.push(map_series);
            study.refresh_derived();
            idx_new
        } else {
            return;
        };

        for (sl_i, frame) in map_frames.into_iter().enumerate() {
            let key = SliceKey {
                scan_gen: self.scan_gen,
                study: si,
                series: new_ri,
                slice: sl_i,
            };
            self.cache.insert(key, frame);
        }
        let vp = self.active_viewport;
        self.assign_series_to_viewport(vp, Some((si, new_ri)));
        self.message = Some(if is_adc {
            crate::i18n::l("Generated ADC Map", "Mapa ADC generado").to_string()
        } else { crate::i18n::l("Generated T2 Map", "Mapa T2 generado").to_string() });
    }

    /// Collects unique on-disk `.dcm` paths for the currently active study (for C-STORE / STOW-RS).
    pub(crate) fn active_study_file_paths(&self) -> Vec<PathBuf> {
        let Some((si, _)) = self.active_cell().selected else {
            return Vec::new();
        };
        let Some(study) = self.study_at(si) else {
            return Vec::new();
        };
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for se in &study.series {
            for sl in &se.slices {
                if sl.path.is_file() && seen.insert(sl.path.clone()) {
                    out.push(sl.path.clone());
                }
            }
        }
        // Measurement reports and key-image documents saved beside the images
        // (the library indexes only images) go with the study.
        let docs = crate::sr_write::documents_beside(&out, &study.uid);
        out.extend(docs);
        out
    }

    /// Computes a live digital subtraction series (`post - mask`) from the active series
    /// and a mask series (either another viewport's series in the same study, or the
    /// preceding series in the study).
    pub(crate) fn subtract_active_series(&mut self) {
        let Some((si, post_ri)) = self.active_cell().selected else {
            return;
        };
        // Pick mask series: prefer another visible viewport in the same study, else post_ri - 1.
        let mut mask_ri = None;
        for (i, vp) in self.viewports.iter().take(self.tiling.cell_count()).enumerate() {
            if i != self.active_viewport
                && let Some((vsi, vri)) = vp.selected
                && vsi == si
                && vri != post_ri
            {
                mask_ri = Some(vri);
                break;
            }
        }
        let mask_ri = mask_ri.or_else(|| post_ri.checked_sub(1));
        let Some(mask_ri) = mask_ri else {
            self.message = Some(crate::i18n::l("Open another series from the same study (or select a post-contrast series) as mask.", "Abra o seleccione otra serie del mismo estudio como máscara para sustraer.").into());
            return;
        };
        let (post_series, mask_series) = match self
            .index
            .as_ref()
            .and_then(|idx| idx.studies.get(si))
            .and_then(|st| Some((st.series.get(post_ri)?.clone(), st.series.get(mask_ri)?.clone())))
        {
            Some(pair) => pair,
            None => return,
        };
        let n = post_series.slices.len().min(mask_series.slices.len());
        if n == 0 {
            return;
        }
        let mut sub_slices = Vec::with_capacity(n);
        let mut sub_frames = Vec::with_capacity(n);
        for i in 0..n {
            let p_sl = &post_series.slices[i];
            let m_sl = &mask_series.slices[i];
            let Ok(pf) = crate::frame::load_frame(&p_sl.path, p_sl.frame) else {
                continue;
            };
            let Ok(mf) = crate::frame::load_frame(&m_sl.path, m_sl.frame) else {
                continue;
            };
            if let Some(sub) = crate::imaging::subtraction::subtract_frames(&pf, &mf) {
                let mut sl = p_sl.clone();
                sl.path = PathBuf::from(format!("memory://sub/{si}/{post_ri}-{mask_ri}/{i}"));
                sub_slices.push(sl);
                sub_frames.push(Arc::new(sub));
            }
        }
        if sub_frames.is_empty() {
            self.message = Some(crate::i18n::l("Series dimensions or pixel formats do not match for subtraction.", "Las series no tienen las mismas dimensiones en escala de grises.").into());
            return;
        }
        let new_ri = if let Some(study) = self.index.as_mut().and_then(|i| i.studies.get_mut(si)) {
            let mut sub_se = post_series.clone();
            sub_se.uid = format!("{}.sub.{mask_ri}", post_series.uid);
            sub_se.description = if post_series.description.is_empty() {
                "[SUB]".to_string()
            } else {
                format!("{} [SUB]", post_series.description)
            };
            sub_se.slices = sub_slices;
            let idx_new = study.series.len();
            study.series.push(sub_se);
            study.refresh_derived();
            idx_new
        } else {
            return;
        };
        for (sl_i, frame) in sub_frames.into_iter().enumerate() {
            self.cache.insert(
                SliceKey {
                    scan_gen: self.scan_gen,
                    study: si,
                    series: new_ri,
                    slice: sl_i,
                },
                frame,
            );
        }
        let vp = self.active_viewport;
        self.assign_series_to_viewport(vp, Some((si, new_ri)));
        self.message = Some(crate::i18n::l("Subtraction series [SUB] generated", "Serie de sustracción [SUB] generada").into());
    }

    /// Computes total Agatston Calcium Score across all closed ROIs on the active CT series (≥ 130 HU).
    pub(crate) fn compute_active_calcium_score(&mut self) {
        let Some((si, ri)) = self.active_cell().selected else {
            return;
        };
        let Some(series) = self
            .index
            .as_ref()
            .and_then(|idx| idx.studies.get(si))
            .and_then(|st| st.series.get(ri))
            .cloned()
        else {
            return;
        };
        let mut total = crate::roi::statistics::CalciumScoreSums::ZERO;
        let mut roi_count = 0usize;
        for sl in &series.slices {
            let key = (sl.path.clone(), sl.frame);
            let Some(list) = self.measures.get(&key) else {
                continue;
            };
            let Ok(frame) = crate::frame::load_frame(&sl.path, sl.frame) else {
                continue;
            };
            let (sx, sy) = self
                .series_spacing_override
                .get(&(si, ri))
                .copied()
                .or(frame.spacing)
                .unwrap_or((1.0, 1.0));
            let px_area = (sx * sy) as f32;
            let thickness = frame.slice_thickness.unwrap_or(3.0).max(0.1) as f32;
            for m in list {
                let outline: Vec<crate::roi::RoiPoint> = match m {
                    Measure::Oval(a, b) => {
                        let cx = (a.x + b.x) * 0.5;
                        let cy = (a.y + b.y) * 0.5;
                        let rx = (b.x - a.x).abs() * 0.5;
                        let ry = (b.y - a.y).abs() * 0.5;
                        (0..48)
                            .map(|k| {
                                let t = (k as f32 / 48.0) * std::f32::consts::TAU;
                                crate::roi::RoiPoint::new(
                                    (cx + rx * t.cos()) as f64,
                                    (cy + ry * t.sin()) as f64,
                                )
                            })
                            .collect()
                    }
                    Measure::Rect(a, b) => vec![
                        crate::roi::RoiPoint::new(a.x as f64, a.y as f64),
                        crate::roi::RoiPoint::new(b.x as f64, a.y as f64),
                        crate::roi::RoiPoint::new(b.x as f64, b.y as f64),
                        crate::roi::RoiPoint::new(a.x as f64, b.y as f64),
                    ],
                    Measure::Polygon(pts) | Measure::Pencil(pts) if pts.len() >= 3 => pts
                        .iter()
                        .map(|p| crate::roi::RoiPoint::new(p.x as f64, p.y as f64))
                        .collect(),
                    _ => continue,
                };
                let samples = crate::roi::sample_region_values(&frame, &outline);
                let cs = crate::roi::statistics::CalciumScoreSums::from_hu_samples(
                    &samples, px_area, thickness, 130.0,
                );
                total.add(cs);
                roi_count += 1;
            }
        }
        if roi_count == 0 {
            self.message = Some(crate::i18n::l("Draw one or more closed ROIs over calcifications (≥ 130 HU) first.", "Dibuje una o más ROIs cerradas sobre calcificaciones (≥ 130 HU) primero.").into());
        } else {
            self.message = Some(crate::i18n::lf("Agatston Score: {v0}  ·  Volume: {v1} mm³  ·  Mass: {v2} mg ({roi_count} ROIs)", "Calcio Agatston: {v0}  ·  Volumen: {v1} mm³  ·  Masa: {v2} mg ({roi_count} ROIs)", &[("v0", &format!("{:.1}", total.score)), ("v1", &format!("{:.1}", total.volume)), ("v2", &format!("{:.1}", total.mass)), ("roi_count", &roi_count)]));
        }
    }

    /// Extracts an iso-surface from the active 3D volume and saves it as a binary `.stl` mesh.
    pub(crate) fn export_active_3d_stl(&mut self, detail: crate::imaging::decimate::Detail) {
        let vp_idx = self.active_viewport;
        let Some(vol) = self.viewport_volume(vp_idx).cloned() else {
            self.message = Some(crate::i18n::l("Open a 3D volume series first to export a 3D STL surface.", "Active una serie 3D / volumen primero para exportar superficie STL.").into());
            return;
        };
        let threshold = self.viewports[vp_idx]
            .window
            .map(|w| w.level)
            .unwrap_or(250.0);
        let Some(path) = rfd::FileDialog::new()
            .add_filter("STL", &["stl"])
            .add_filter("3MF", &["3mf"])
            .add_filter("glTF Binary (GLB)", &["glb"])
            .add_filter("OBJ", &["obj"])
            .add_filter("PLY", &["ply"])
            .set_file_name("surface.stl")
            .save_file()
        else {
            return;
        };
        let tris = crate::imaging::stl::extract_isosurface_triangles(&vol, threshold, 128);
        if tris.is_empty() {
            self.message = Some(crate::i18n::lf("No iso-surface found at threshold {threshold} HU.", "No se encontró superficie en el umbral {threshold} HU.", &[("threshold", &format!("{:.0}", threshold))]));
            return;
        }
        let note = format!("SekhmetX surface at {threshold:.0} HU, millimetres in patient coordinates (LPS)");
        match crate::imaging::mesh_io::write_mesh(&path, &tris, &note, "Surface", detail.share()) {
            Ok(n) => {
                self.message = Some(crate::i18n::lf("Exported 3D STL surface: {v0} triangles ({threshold} HU)", "Superficie 3D exportada: {v0} triángulos ({threshold} HU)", &[("v0", &n), ("threshold", &format!("{:.0}", threshold))]));
            }
            Err(e) => {
                self.message = Some(format!("STL export failed: {e}"));
            }
        }
    }

    /// Exports all closed planar ROIs in the active series as a DICOM RT Structure Set (`RTSTRUCT`).
    pub(crate) fn export_active_rtstruct(&mut self) {
        let vp_idx = self.active_viewport;
        let Some((si, ri)) = self.viewports[vp_idx].selected else {
            return;
        };
        let Some((study, series)) = self
            .index
            .as_ref()
            .and_then(|idx| idx.studies.get(si))
            .and_then(|st| st.series.get(ri).map(|se| (st.clone(), se.clone())))
        else {
            return;
        };

        let mut rt_rois: Vec<crate::imaging::rtstruct::RtRoi> = Vec::new();
        let mut next_num = 1i32;

        for (sl_i, sl) in series.slices.iter().enumerate() {
            let key = (sl.path.clone(), sl.frame);
            let Some(measures) = self.measures.get(&key) else {
                continue;
            };
            let origin = sl.position.unwrap_or([0.0, 0.0, sl.slice_location.unwrap_or(sl_i as f64)]);
            let ori = sl.orientation;
            let (sp_y, sp_x) = sl.spacing.unwrap_or((1.0, 1.0));
            let px_to_lps = |p: Pos2| -> [f64; 3] {
                let x = p.x as f64 * sp_x;
                let y = p.y as f64 * sp_y;
                [
                    origin[0] + ori[0] * x + ori[3] * y,
                    origin[1] + ori[1] * x + ori[4] * y,
                    origin[2] + ori[2] * x + ori[5] * y,
                ]
            };

            for m in measures {
                let (name, color, pts_px): (String, [u8; 3], Vec<Pos2>) = match m {
                    Measure::Polygon(pts) | Measure::Pencil(pts) if pts.len() >= 3 => {
                        (format!("ROI_{next_num}"), [255, 200, 60], pts.clone())
                    }
                    Measure::Rect(a, b) => (
                        format!("Rect_{next_num}"),
                        [80, 200, 255],
                        vec![*a, pos2(b.x, a.y), *b, pos2(a.x, b.y)],
                    ),
                    Measure::Oval(a, b) => {
                        let cx = (a.x + b.x) * 0.5;
                        let cy = (a.y + b.y) * 0.5;
                        let rx = (b.x - a.x).abs() * 0.5;
                        let ry = (b.y - a.y).abs() * 0.5;
                        let pts = (0..32)
                            .map(|k| {
                                let t = (k as f32 / 32.0) * std::f32::consts::TAU;
                                pos2(cx + rx * t.cos(), cy + ry * t.sin())
                            })
                            .collect();
                        (format!("Oval_{next_num}"), [120, 230, 140], pts)
                    }
                    Measure::Brush { name, mask, color } if !mask.is_empty() => {
                        let x0 = mask.up_left_x as f32;
                        let y0 = mask.up_left_y as f32;
                        let x1 = (mask.up_left_x + mask.width) as f32;
                        let y1 = (mask.up_left_y + mask.height) as f32;
                        let lbl = if name.trim().is_empty() {
                            format!("Brush_{next_num}")
                        } else {
                            name.clone()
                        };
                        (
                            lbl,
                            *color,
                            vec![pos2(x0, y0), pos2(x1, y0), pos2(x1, y1), pos2(x0, y1)],
                        )
                    }
                    _ => continue,
                };
                let points_lps: Vec<[f64; 3]> = pts_px.into_iter().map(px_to_lps).collect();
                let contour = crate::imaging::rtstruct::RtContourSlice {
                    sop_class_uid: String::new(),
                    sop_instance_uid: String::new(),
                    points_lps,
                };
                if let Some(existing) = rt_rois.iter_mut().find(|r| r.name == name) {
                    existing.contours.push(contour);
                } else {
                    rt_rois.push(crate::imaging::rtstruct::RtRoi {
                        number: next_num,
                        name,
                        color,
                        contours: vec![contour],
                    });
                    next_num += 1;
                }
            }
        }

        if rt_rois.is_empty() {
            self.message = Some(
                crate::i18n::l(
                    "Draw at least one closed ROI (Polygon, Oval, Rect, Pencil, or Brush) before exporting RTSTRUCT.",
                    "Dibuje al menos una ROI cerrada (Polígono, Óvalo, Rect, Lápiz o Pincel) antes de exportar RTSTRUCT.",
                )
                .to_string(),
            );
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .add_filter("DICOM RTSTRUCT", &["dcm"])
            .set_file_name("rtstruct.dcm")
            .save_file()
        else {
            return;
        };
        let meta = crate::imaging::rtstruct::RtStructMeta {
            patient_name: study.patient_name.clone(),
            patient_id: study.patient_id.clone(),
            birth_date: study.birth_date.clone(),
            study_uid: study.uid.clone(),
            study_date: study.date.clone(),
            study_description: study.description.clone(),
            frame_of_reference_uid: series.frame_of_reference_uid.clone().unwrap_or_default(),
            label: if series.description.trim().is_empty() {
                "SekhmetX".into()
            } else {
                series.description.clone()
            },
        };
        match crate::imaging::rtstruct::write_rtstruct(&path, &meta, &rt_rois) {
            Ok(()) => {
                let n = rt_rois.len();
                self.message = Some(crate::i18n::lf(
                    "Exported DICOM RTSTRUCT ({n} structure(s)): {path}",
                    "DICOM RTSTRUCT exportado ({n} estructura(s)): {path}",
                    &[("n", &n), ("path", &path.display())],
                ));
            }
            Err(e) => {
                self.message = Some(format!("RTSTRUCT export failed: {e}"));
            }
        }
    }

    /// Imports contours from a DICOM `RTSTRUCT` `.dcm` file and projects them onto the active series.
    pub(crate) fn import_rtstruct_to_active_series(&mut self) {
        let vp_idx = self.active_viewport;
        let Some((si, ri)) = self.viewports[vp_idx].selected else {
            return;
        };
        let Some(series) = self
            .index
            .as_ref()
            .and_then(|idx| idx.studies.get(si))
            .and_then(|st| st.series.get(ri))
            .cloned()
        else {
            return;
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter("DICOM RTSTRUCT", &["dcm"])
            .pick_file()
        else {
            return;
        };
        let rois = match crate::imaging::rtstruct::read_rtstruct(&path) {
            Ok(v) => v,
            Err(e) => {
                self.message = Some(format!("RTSTRUCT import failed: {e}"));
                return;
            }
        };

        let mut pending: HashMap<(PathBuf, u32), Vec<Measure>> = HashMap::new();
        let mut contour_count = 0usize;

        for roi in &rois {
            for contour in &roi.contours {
                let Some(p0) = contour.points_lps.first() else {
                    continue;
                };
                // Pick the slice whose plane is closest to p0 along its normal.
                let best_sl = series
                    .slices
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, sl)| {
                        let org = sl.position?;
                        let ori = sl.orientation;
                        let n = [ori[6], ori[7], ori[8]];
                        let d = ((p0[0] - org[0]) * n[0]
                            + (p0[1] - org[1]) * n[1]
                            + (p0[2] - org[2]) * n[2])
                            .abs();
                        Some((idx, d))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                let Some((sl_idx, dist_mm)) = best_sl else {
                    continue;
                };
                if dist_mm > 5.0 {
                    continue;
                }
                let sl = &series.slices[sl_idx];
                let Some(org) = sl.position else {
                    continue;
                };
                let (sp_y, sp_x) = sl.spacing.unwrap_or((1.0, 1.0));
                if sp_x <= 0.0 || sp_y <= 0.0 {
                    continue;
                }
                let ori = sl.orientation;
                let pts: Vec<Pos2> = contour
                    .points_lps
                    .iter()
                    .map(|p| {
                        let d = [p[0] - org[0], p[1] - org[1], p[2] - org[2]];
                        let col_mm = d[0] * ori[0] + d[1] * ori[1] + d[2] * ori[2];
                        let row_mm = d[0] * ori[3] + d[1] * ori[4] + d[2] * ori[5];
                        pos2((col_mm / sp_x) as f32, (row_mm / sp_y) as f32)
                    })
                    .collect();
                if pts.len() >= 3 {
                    let k = (sl.path.clone(), sl.frame);
                    let entry = pending
                        .entry(k.clone())
                        .or_insert_with(|| self.measures.get(&k).cloned().unwrap_or_default());
                    entry.push(Measure::Polygon(pts));
                    contour_count += 1;
                }
            }
        }

        if contour_count == 0 {
            self.message = Some(
                crate::i18n::l(
                    "No RTSTRUCT contours matched the active series geometry.",
                    "Ningún contorno RTSTRUCT coincidió con la geometría de la serie activa.",
                )
                .to_string(),
            );
            return;
        }
        let batch: Vec<((PathBuf, u32), Vec<Measure>)> = pending.into_iter().collect();
        self.apply_roi_batch(batch);
        self.message = Some(crate::i18n::lf(
            "Imported {n} RTSTRUCT contour(s) from {r} structure(s).",
            "Se importaron {n} contorno(s) RTSTRUCT de {r} estructura(s).",
            &[("n", &contour_count), ("r", &rois.len())],
        ));
    }

    /// Rigidly aligns all frames of the active series to the active reference slice to reduce
    /// in-plane patient motion (useful for dynamic / 4D / cine acquisitions).
    pub(crate) fn motion_correct_active_series(&mut self) {
        let vp_idx = self.active_viewport;
        let Some((si, ri)) = self.viewports[vp_idx].selected else {
            return;
        };
        let Some(series) = self
            .index
            .as_ref()
            .and_then(|idx| idx.studies.get(si))
            .and_then(|st| st.series.get(ri))
            .cloned()
        else {
            return;
        };
        let n_slices = series.slices.len();
        if n_slices < 2 {
            return;
        }
        let ref_slice = self.viewports[vp_idx].slice.min(n_slices - 1);
        let ref_key = SliceKey {
            scan_gen: self.scan_gen,
            study: si,
            series: ri,
            slice: ref_slice,
        };
        let ref_frame = match self.cache.get(&ref_key).cloned() {
            Some(f) => f,
            None => match crate::frame::load_frame(
                &series.slices[ref_slice].path,
                series.slices[ref_slice].frame,
            ) {
                Ok(f) => Arc::new(f),
                Err(_) => return,
            },
        };
        let (w, h) = (ref_frame.width as usize, ref_frame.height as usize);
        let to_gray = |f: &Frame| -> Vec<f32> {
            match &f.pixels {
                crate::frame::Pixels::Gray(g) => g.clone(),
                crate::frame::Pixels::Rgba(rgba) => rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| 0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32)
                    .collect(),
            }
        };
        let ref_gray = to_gray(&ref_frame);
        let mut aligned_count = 0usize;
        let mut max_shift = 0.0f32;
        let mut max_angle = 0.0f32;

        // Limit to 120 frames per invocation so UI stays responsive on huge 3D CTs.
        let limit = n_slices.min(120);
        for (sl_idx, sl) in series.slices.iter().enumerate().take(limit) {
            if sl_idx == ref_slice {
                continue;
            }
            let key = SliceKey {
                scan_gen: self.scan_gen,
                study: si,
                series: ri,
                slice: sl_idx,
            };
            let frame = match self.cache.get(&key).cloned() {
                Some(f) => f,
                None => match crate::frame::load_frame(&sl.path, sl.frame) {
                    Ok(f) => Arc::new(f),
                    Err(_) => continue,
                },
            };
            if frame.width as usize != w || frame.height as usize != h {
                continue;
            }
            let mov_gray = to_gray(&frame);
            let tf = crate::imaging::motion_correction::register_frame_2d(
                &ref_gray, &mov_gray, w, h, 12, 6.0,
            );
            let shift = (tf.dx * tf.dx + tf.dy * tf.dy).sqrt();
            if shift > max_shift {
                max_shift = shift;
            }
            if tf.angle_deg.abs() > max_angle {
                max_angle = tf.angle_deg.abs();
            }
            let mut updated = (*frame).clone();
            updated.pixels = match &frame.pixels {
                crate::frame::Pixels::Gray(g) => crate::frame::Pixels::Gray(
                    crate::imaging::motion_correction::resample_gray_rigid_2d(g, w, h, tf),
                ),
                crate::frame::Pixels::Rgba(rgba) => crate::frame::Pixels::Rgba(
                    crate::imaging::motion_correction::resample_rgba_rigid_2d(rgba, w, h, tf),
                ),
            };
            self.cache.insert(key, Arc::new(updated));
            aligned_count += 1;
        }
        self.viewports[vp_idx].rendered = None;
        self.viewports[vp_idx].last_gpu = None;
        let s_str = format!("{max_shift:.1}");
        let a_str = format!("{max_angle:.1}");
        self.message = Some(crate::i18n::lf(
            "Motion correction aligned {n} frame(s) to slice {ref_s} (max shift {s} px, max rot {a}°).",
            "Corrección de movimiento: {n} cuadro(s) alineados al corte {ref_s} (despl. máx {s} px, rot. máx {a}°).",
            &[
                ("n", &aligned_count),
                ("ref_s", &(ref_slice + 1)),
                ("s", &s_str),
                ("a", &a_str),
            ],
        ));
    }

    /// Runs 2D Region Growing seeded at the last Point/Probe ROI on the active slice
    /// (or image center if none), creating a closed `Measure::Polygon` ROI.
    pub(crate) fn grow_region_at_active_point(&mut self) {
        let vp = self.active_viewport;
        let Some(frame) = self.viewport_frame(vp).cloned() else {
            return;
        };
        let Some(key) = self.viewport_measure_key(vp) else {
            return;
        };
        let seed = self
            .measures
            .get(&key)
            .and_then(|list| {
                list.iter().rev().find_map(|m| match m {
                    Measure::Point(p) | Measure::Arrow { tip: p, .. } => Some(*p),
                    _ => None,
                })
            });
        let Some(seed_pt) = seed else {
            self.message = Some(crate::i18n::l("Place a Point/Probe ROI on the lesion first, then run Grow Region.", "Coloque primero un Punto/Sonda sobre la lesión y vuelva a ejecutar Crecer Región.").into());
            return;
        };
        let sx = (seed_pt.x.floor() as isize).clamp(0, frame.width as isize - 1) as usize;
        let sy = (seed_pt.y.floor() as isize).clamp(0, frame.height as isize - 1) as usize;
        let win = self.effective_window(vp, &frame);
        let tol = (win.width * 0.12).clamp(20.0, 180.0);
        let poly = crate::roi::grow_region_polygon(&frame, sx, sy, tol);
        if poly.len() < 3 {
            self.message = Some(crate::i18n::l("Grown region was too small to form a contour.", "Región demasiado pequeña para generar contorno.").into());
            return;
        }
        let pts: Vec<Pos2> = poly.into_iter().map(|(x, y)| pos2(x, y)).collect();
        self.commit_single_roi(key, Measure::Polygon(pts));
        self.message = Some(crate::i18n::lf("Region grown (±{tol} {v0})", "Región segmentada (±{tol} {v0})", &[("tol", &format!("{:.0}", tol)), ("v0", &frame.value_unit)]));
    }

    /// Linearly interpolates closed ROIs across intermediate empty slices of the active series.
    /// All generated slices are recorded as a single atomic undo/redo batch.
    pub(crate) fn interpolate_active_series_rois(&mut self) {
        let Some((si, ri)) = self.active_cell().selected else {
            return;
        };
        let Some(series) = self
            .index
            .as_ref()
            .and_then(|idx| idx.studies.get(si))
            .and_then(|st| st.series.get(ri))
            .cloned()
        else {
            return;
        };
        let measure_to_poly = |m: &Measure| -> Option<Vec<(f32, f32)>> {
            match m {
                Measure::Oval(a, b) => {
                    let cx = (a.x + b.x) * 0.5;
                    let cy = (a.y + b.y) * 0.5;
                    let rx = (b.x - a.x).abs() * 0.5;
                    let ry = (b.y - a.y).abs() * 0.5;
                    Some(
                        (0..32)
                            .map(|k| {
                                let t = (k as f32 / 32.0) * std::f32::consts::TAU;
                                (cx + rx * t.cos(), cy + ry * t.sin())
                            })
                            .collect(),
                    )
                }
                Measure::Rect(a, b) => Some(vec![(a.x, a.y), (b.x, a.y), (b.x, b.y), (a.x, b.y)]),
                Measure::Polygon(pts) | Measure::Pencil(pts) if pts.len() >= 3 => {
                    Some(pts.iter().map(|p| (p.x, p.y)).collect())
                }
                _ => None,
            }
        };

        let mut annotated: Vec<(usize, Vec<(f32, f32)>)> = Vec::new();
        for (idx, sl) in series.slices.iter().enumerate() {
            let key = (sl.path.clone(), sl.frame);
            if let Some(list) = self.measures.get(&key)
                && let Some(poly) = list.iter().rev().find_map(measure_to_poly)
            {
                annotated.push((idx, poly));
            }
        }
        if annotated.len() < 2 {
            self.message = Some(crate::i18n::l("Draw a closed ROI on at least two separate slices to interpolate.", "Dibuje una ROI cerrada en al menos dos cortes distintos para interpolar.").into());
            return;
        }
        let mut added = 0usize;
        let mut batch_edits: Vec<((PathBuf, u32), Vec<Measure>)> = Vec::new();
        for w in annotated.windows(2) {
            let (i0, ref p0) = w[0];
            let (i1, ref p1) = w[1];
            if i1 <= i0 + 1 {
                continue;
            }
            let span = (i1 - i0) as f32;
            for (mid, sl) in series.slices.iter().enumerate().take(i1).skip(i0 + 1) {
                let t = (mid - i0) as f32 / span;
                let interp = crate::roi::interpolate_polygon(p0, p1, t);
                if interp.len() >= 3 {
                    let key = (sl.path.clone(), sl.frame);
                    let pts: Vec<Pos2> = interp.into_iter().map(|(x, y)| pos2(x, y)).collect();
                    let mut list = self.measures.get(&key).cloned().unwrap_or_default();
                    list.push(Measure::Polygon(pts));
                    batch_edits.push((key, list));
                    added += 1;
                }
            }
        }
        self.apply_roi_batch(batch_edits);
        self.message = Some(crate::i18n::lf("Interpolated ROIs across {added} intermediate slice(s).", "ROIs interpoladas en {added} corte(s) intermedio(s).", &[("added", &added)]));
    }

    /// Exports all ROI measurements in the active study to a CSV spreadsheet.
    pub(crate) fn export_active_rois_csv(&mut self) {
        let Some((si, _)) = self.active_cell().selected else {
            return;
        };
        let Some(study) = self.study_at(si).cloned() else {
            return;
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter("CSV Spreadsheet", &["csv"])
            .set_file_name("rois.csv")
            .save_file()
        else {
            return;
        };
        let mut csv = String::from(
            "Series,Slice,Type,Length_or_Perim_cm,Area_cm2,Mean,SD,Min,Max,Unit\n",
        );
        let mut rows = 0usize;
        for (ri, se) in study.series.iter().enumerate() {
            let s_label = series_label(se).replace(',', ";");
            for (sl_idx, sl) in se.slices.iter().enumerate() {
                let key = (sl.path.clone(), sl.frame);
                let Some(list) = self.measures.get(&key) else {
                    continue;
                };
                let Ok(frame) = crate::frame::load_frame(&sl.path, sl.frame) else {
                    continue;
                };
                let sp = self
                    .series_spacing_override
                    .get(&(si, ri))
                    .copied()
                    .or(frame.spacing);
                for m in list {
                    let (kind_name, len_s, area_s, stats) = match m {
                        Measure::Length(a, b) => {
                            let ev = crate::roi::evaluate_length_with_spacing(
                                &frame,
                                crate::roi::RoiPoint::new(a.x as f64, a.y as f64),
                                crate::roi::RoiPoint::new(b.x as f64, b.y as f64),
                                sp,
                            );
                            (
                                "Length",
                                ev.length_cm_or_px.map(|v| format!("{v:.3}")).unwrap_or_default(),
                                String::new(),
                                None,
                            )
                        }
                        Measure::VolumeLength { a_lps, b_lps, .. } => {
                            let cm = crate::roi::patient_space::RoiPatientSpaceLength::new(
                                *a_lps, *b_lps,
                            )
                            .distance_mm()
                                * 0.1;
                            ("3D Length", format!("{cm:.3}"), String::new(), None)
                        }
                        Measure::VolumePath {
                            points_lps,
                            smoothed,
                            ..
                        } => {
                            let cm = crate::roi::patient_space::RoiPatientSpacePath::new(
                                points_lps.clone(),
                                *smoothed,
                            )
                            .length_mm()
                                * 0.1;
                            ("3D Path", format!("{cm:.3}"), String::new(), None)
                        }
                        Measure::Oval(a, b) => {
                            let cx = (a.x + b.x) * 0.5;
                            let cy = (a.y + b.y) * 0.5;
                            let rx = (b.x - a.x).abs() * 0.5;
                            let ry = (b.y - a.y).abs() * 0.5;
                            let pts: Vec<_> = (0..48)
                                .map(|k| {
                                    let t = (k as f32 / 48.0) * std::f32::consts::TAU;
                                    crate::roi::RoiPoint::new(
                                        (cx + rx * t.cos()) as f64,
                                        (cy + ry * t.sin()) as f64,
                                    )
                                })
                                .collect();
                            let ev = crate::roi::evaluate_region_with_spacing(
                                &frame,
                                crate::roi::RoiKind::Oval,
                                &pts,
                                None,
                                sp,
                            );
                            (
                                "Oval",
                                ev.length_cm_or_px.map(|v| format!("{v:.3}")).unwrap_or_default(),
                                ev.area_cm2_or_px2.map(|v| format!("{v:.3}")).unwrap_or_default(),
                                ev.stats,
                            )
                        }
                        Measure::Rect(a, b) => {
                            let pts = vec![
                                crate::roi::RoiPoint::new(a.x as f64, a.y as f64),
                                crate::roi::RoiPoint::new(b.x as f64, a.y as f64),
                                crate::roi::RoiPoint::new(b.x as f64, b.y as f64),
                                crate::roi::RoiPoint::new(a.x as f64, b.y as f64),
                            ];
                            let ev = crate::roi::evaluate_region_with_spacing(
                                &frame,
                                crate::roi::RoiKind::Rectangle,
                                &pts,
                                None,
                                sp,
                            );
                            (
                                "Rect",
                                ev.length_cm_or_px.map(|v| format!("{v:.3}")).unwrap_or_default(),
                                ev.area_cm2_or_px2.map(|v| format!("{v:.3}")).unwrap_or_default(),
                                ev.stats,
                            )
                        }
                        Measure::Polygon(pts) | Measure::Pencil(pts) if pts.len() >= 3 => {
                            let rpts: Vec<_> = pts
                                .iter()
                                .map(|p| crate::roi::RoiPoint::new(p.x as f64, p.y as f64))
                                .collect();
                            let ev = crate::roi::evaluate_region_with_spacing(
                                &frame,
                                crate::roi::RoiKind::ClosedPolygon,
                                &rpts,
                                None,
                                sp,
                            );
                            (
                                "Polygon",
                                ev.length_cm_or_px.map(|v| format!("{v:.3}")).unwrap_or_default(),
                                ev.area_cm2_or_px2.map(|v| format!("{v:.3}")).unwrap_or_default(),
                                ev.stats,
                            )
                        }
                        _ => continue,
                    };
                    let (mean_s, sd_s, min_s, max_s) = if let Some(s) = stats {
                        (
                            format!("{:.2}", s.mean),
                            format!("{:.2}", s.deviation),
                            format!("{:.2}", s.minimum),
                            format!("{:.2}", s.maximum),
                        )
                    } else {
                        (String::new(), String::new(), String::new(), String::new())
                    };
                    let unit = if frame.suv_factor.is_some() {
                        "SUV"
                    } else {
                        frame.value_unit
                    };
                    csv.push_str(&format!(
                        "\"{s_label}\",{},{kind_name},{len_s},{area_s},{mean_s},{sd_s},{min_s},{max_s},{unit}\n",
                        sl_idx + 1
                    ));
                    rows += 1;
                }
            }
        }
        match std::fs::write(&path, csv) {
            Ok(()) => {
                self.message = Some(crate::i18n::lf("Exported {rows} ROI(s) to CSV.", "Exportadas {rows} ROI(s) a CSV.", &[("rows", &rows)]));
            }
            Err(e) => {
                self.message = Some(format!("CSV export failed: {e}"));
            }
        }
    }

    /// Exports the active series as an `.mp4` (via `ffmpeg` if installed) or pure-Rust `.avi` movie.
    pub(crate) fn export_active_series_video(&mut self) {
        let vp_idx = self.active_viewport;
        let Some(series) = self.viewport_series(vp_idx).cloned() else {
            return;
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Video (.mp4 / .avi)", &["mp4", "avi"])
            .set_file_name("series.mp4")
            .save_file()
        else {
            return;
        };
        let vp = &self.viewports[vp_idx];
        let slices = match self.viewport_loop_trim(vp_idx) {
            Some(t) => &series.slices[t.range()],
            None => &series.slices[..],
        };
        match crate::export::export_series_video(
            slices,
            vp.window,
            vp.effective_invert(),
            &vp.clut_name,
            vp.convolution_idx,
            self.fps,
            &path,
        ) {
            Ok(n) => {
                self.message = Some(crate::i18n::lf("Exported video ({n} frames).", "Video exportado ({n} fotogramas).", &[("n", &n)]));
            }
            Err(e) => {
                self.message = Some(format!("Video export failed: {e}"));
            }
        }
    }

    /// Detects 4D temporal phases (repeated slice positions across time/cardiac phases) in the
    /// active series. Returns `Some((num_phases, current_phase_idx, slices_per_phase))`.
    pub(crate) fn active_series_4d_phases(&self) -> Option<(usize, usize, usize)> {
        let vp = self.active_viewport;
        let series = self.viewport_series(vp)?;
        let total = series.slices.len();
        if total < 4 {
            return None;
        }
        // Count how many slices share the first slice's Z/position within 0.25 mm.
        let p0 = series.slices[0].position?;
        let mut matches = 0usize;
        for sl in &series.slices {
            if let Some(p) = sl.position {
                let d2 = (p[0] - p0[0]).powi(2) + (p[1] - p0[1]).powi(2) + (p[2] - p0[2]).powi(2);
                if d2 <= 0.25 * 0.25 {
                    matches += 1;
                }
            }
        }
        if matches < 2 || !total.is_multiple_of(matches) {
            return None;
        }
        let slices_per_phase = total / matches;
        if slices_per_phase == 0 {
            return None;
        }
        let cur_slice = self.viewports[vp].slice.min(total - 1);
        let cur_phase = (cur_slice / slices_per_phase).min(matches - 1);
        Some((matches, cur_phase, slices_per_phase))
    }

    /// Steps the active viewport's 4D temporal phase by `delta` while preserving anatomical Z slice.
    pub(crate) fn step_active_4d_phase(&mut self, delta: isize) {
        let Some((num_phases, cur_phase, per_phase)) = self.active_series_4d_phases() else {
            return;
        };
        let vp = self.active_viewport;
        let cur_z = self.viewports[vp].slice % per_phase;
        let next_phase = ((cur_phase as isize + delta).rem_euclid(num_phases as isize)) as usize;
        let target_slice = next_phase * per_phase + cur_z;
        self.set_viewport_slice(vp, target_slice as isize, true);
    }

    /// Applies a matching saved `HangingProtocol` (if configured for the study's primary
    /// modality) when opening study `si`, optionally placing `lead_series` in viewport 0.
    pub(crate) fn apply_hanging_protocol_for_study(
        &mut self,
        si: usize,
        lead_series: Option<usize>,
    ) -> bool {
        let Some((modality, series_order)) = self.index.as_ref().and_then(|idx| {
            let st = idx.studies.get(si)?;
            let lead = lead_series.and_then(|r| st.series.get(r));
            let primary = lead.or_else(|| {
                st.series
                    .iter()
                    .max_by_key(|s| s.slices.len())
            })?;
            let mut order: Vec<usize> = (0..st.series.len()).collect();
            if let Some(lr) = lead_series
                && let Some(pos) = order.iter().position(|&i| i == lr)
            {
                order.remove(pos);
                order.insert(0, lr);
            }
            Some((primary.modality.clone(), order))
        }) else {
            return false;
        };

        let Some(hp) = self
            .hanging_protocols
            .iter()
            .find(|p| p.modality.eq_ignore_ascii_case(&modality))
            .cloned()
        else {
            if modality.eq_ignore_ascii_case("MG") || modality.eq_ignore_ascii_case("BTO") {
                return self.apply_mammography_hanging_for_study(si, false);
            }
            if self.smart_hanging_enabled && lead_series.is_none() {
                return self.apply_smart_hanging_for_study(si);
            }
            return false;
        };

        self.tiling = ViewportTiling::new(hp.rows.clamp(1, 4), hp.cols.clamp(1, 4));
        let count = self.tiling.cell_count();
        self.active_viewport = 0;
        for vp_idx in 0..count {
            if let Some(&ri) = series_order.get(vp_idx) {
                self.assign_series_to_viewport(vp_idx, Some((si, ri)));
                if !hp.auto_mpr {
                    self.viewports[vp_idx].mpr_enabled = false;
                    self.viewports[vp_idx].mpr_auto_applied = true;
                }
            } else {
                self.assign_series_to_viewport(vp_idx, None);
            }
        }
        true
    }

    /// Applies Smart Hanging Protocols (Multi-Phase CT, Brain/Body MR, or Multi-Kernel CT)
    /// to study `si`, arranging series in clinical order and linking slices automatically.
    pub(crate) fn apply_smart_hanging_for_study(&mut self, si: usize) -> bool {
        let Some(plan) = self
            .index
            .as_ref()
            .and_then(|idx| idx.studies.get(si))
            .and_then(crate::imaging::smart_hanging::plan_smart_hanging)
        else {
            return false;
        };
        self.tiling = ViewportTiling::new(plan.rows, plan.cols);
        self.active_viewport = 0;
        let count = self.tiling.cell_count();
        let mut badges = Vec::with_capacity(plan.cells.len());
        for vp_idx in 0..count {
            if let Some(&(ri, slot)) = plan.cells.get(vp_idx) {
                self.assign_series_to_viewport(vp_idx, Some((si, ri)));
                if let Some((lvl, wid)) = slot.recommended_window() {
                    self.viewports[vp_idx].window =
                        Some(crate::imaging::Window::new(lvl as f32, wid as f32));
                }
                badges.push(slot.badge());
            } else {
                self.assign_series_to_viewport(vp_idx, None);
            }
        }
        if plan.link_slices && plan.cells.len() >= 2 {
            self.link_cut = true;
        }
        let kind_lbl = plan.kind.label();
        let slots = badges.join(" | ");
        self.message = Some(crate::i18n::lf(
            "Smart Hanging ({kind}): {slots}",
            "Colgamiento Inteligente ({kind}): {slots}",
            &[("kind", &kind_lbl), ("slots", &slots)],
        ));
        true
    }

    /// Queries configured PACS / DICOMweb servers in the background for prior studies
    /// of the patient in study `si`.
    pub(crate) fn trigger_prior_prefetch_for_study(
        &mut self,
        si: usize,
        force: bool,
        ctx: &egui::Context,
    ) {
        if self.pacs_nodes.is_empty() && self.dicomweb_servers.is_empty() {
            return;
        }
        let Some((study_uid, patient_id, patient_name, primary_modality, local_uids)) =
            self.index.as_ref().and_then(|idx| {
                let st = idx.studies.get(si)?;
                let modality = st
                    .series
                    .iter()
                    .max_by_key(|s| s.slices.len())
                    .map(|s| s.modality.clone())
                    .unwrap_or_default();
                let locals: std::collections::HashSet<String> =
                    idx.studies.iter().map(|s| s.uid.clone()).collect();
                Some((
                    st.uid.clone(),
                    st.patient_id.clone(),
                    st.patient_name.clone(),
                    modality,
                    locals,
                ))
            })
        else {
            return;
        };
        if !force && self.prefetched_study_uids.contains(&study_uid) {
            return;
        }
        let Some(filter) = crate::net::prefetch::build_prior_query(
            &patient_id,
            &patient_name,
            &primary_modality,
            self.pacs_prefetch.same_modality_only,
        ) else {
            return;
        };
        self.prefetched_study_uids.insert(study_uid.clone());

        let nodes = self.pacs_nodes.clone();
        let web_servers = self.dicomweb_servers.clone();
        let secret = if self.dicomweb_secret.is_empty() {
            None
        } else {
            Some(self.dicomweb_secret.clone())
        };
        let listener = self.pacs_listener();
        let cfg = self.pacs_prefetch;
        let tx = self.pacs_tx.clone();
        let ctx_c = ctx.clone();

        std::thread::spawn(move || {
            let mut found: Vec<crate::net::prefetch::RemotePriorStudy> = Vec::new();
            for (idx, node) in nodes.iter().enumerate() {
                if let Ok(studies) = crate::net::pacs_ops::find_studies(node, &filter, &listener) {
                    for s in studies {
                        found.push(crate::net::prefetch::RemotePriorStudy {
                            study: s,
                            source: crate::net::prefetch::PrefetchSource::DimseNode(idx),
                            source_name: node.name.clone(),
                            retrieving: false,
                        });
                    }
                }
            }
            for (idx, srv) in web_servers.iter().enumerate() {
                if let Ok(studies) =
                    crate::net::dicomweb::qido_search_studies(srv, secret.as_deref(), &filter)
                {
                    for s in studies {
                        found.push(crate::net::prefetch::RemotePriorStudy {
                            study: s,
                            source: crate::net::prefetch::PrefetchSource::DicomWeb(idx),
                            source_name: srv.name.clone(),
                            retrieving: false,
                        });
                    }
                }
            }
            let filtered = crate::net::prefetch::filter_prior_candidates(
                found,
                &study_uid,
                &local_uids,
                cfg.same_modality_only,
                &primary_modality,
                cfg.max_priors,
            );
            let _ = tx.send(PacsBgResult::PrefetchFound {
                for_study_uid: study_uid,
                priors: filtered,
            });
            ctx_c.request_repaint();
        });
    }

    /// Downloads one discovered remote prior study into `pacs_retrieved/` in the background.
    pub(crate) fn retrieve_remote_prior(&mut self, study_uid: &str, ctx: &egui::Context) {
        let Some(pos) = self
            .remote_priors
            .iter()
            .position(|p| p.study.study_uid == study_uid && !p.retrieving)
        else {
            return;
        };
        self.remote_priors[pos].retrieving = true;
        let source = self.remote_priors[pos].source;
        let uid = study_uid.to_string();
        let safe_uid: String = uid
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let dest_dir = crate::db::managed_studies_dir()
            .join("pacs_retrieved")
            .join(safe_uid);
        let tx = self.pacs_tx.clone();
        let ctx_c = ctx.clone();

        match source {
            crate::net::prefetch::PrefetchSource::DimseNode(idx) => {
                let Some(node) = self.pacs_nodes.get(idx).cloned() else {
                    self.remote_priors[pos].retrieving = false;
                    return;
                };
                let listener = self.pacs_listener();
                std::thread::spawn(move || {
                    let res =
                        crate::net::pacs_ops::retrieve(&node, &uid, None, &dest_dir, &listener)
                            .map(|r| (dest_dir, r.files.len().max(r.completed as usize)));
                    let _ = tx.send(PacsBgResult::PrefetchRetrieved {
                        study_uid: uid,
                        res,
                    });
                    ctx_c.request_repaint();
                });
            }
            crate::net::prefetch::PrefetchSource::DicomWeb(idx) => {
                let Some(srv) = self.dicomweb_servers.get(idx).cloned() else {
                    self.remote_priors[pos].retrieving = false;
                    return;
                };
                let secret = if self.dicomweb_secret.is_empty() {
                    None
                } else {
                    Some(self.dicomweb_secret.clone())
                };
                std::thread::spawn(move || {
                    let res = crate::net::dicomweb::wado_retrieve_study(
                        &srv,
                        secret.as_deref(),
                        &uid,
                        &dest_dir,
                    )
                    .map(|n| (dest_dir, n))
                    .map_err(|e| format!("{e:#}"));
                    let _ = tx.send(PacsBgResult::PrefetchRetrieved {
                        study_uid: uid,
                        res,
                    });
                    ctx_c.request_repaint();
                });
            }
        }
    }

    /// Applies ACR/BI-RADS back-to-back Mammography / Tomosynthesis hanging (`RCC | LCC` over
    /// `RMLO | LMLO`) to study `si`.
    pub(crate) fn apply_mammography_hanging_for_study(
        &mut self,
        si: usize,
        prefer_tomo: bool,
    ) -> bool {
        let Some(plan) = self
            .index
            .as_ref()
            .and_then(|idx| idx.studies.get(si))
            .and_then(|st| crate::imaging::mammo_hanging::plan_mammography_hanging(st, prefer_tomo))
        else {
            return false;
        };
        self.tiling = ViewportTiling::new(plan.rows, plan.cols);
        self.active_viewport = 0;
        for (vp_idx, cell) in plan.cells.iter().enumerate() {
            if let Some((ri, _slot)) = cell {
                self.assign_series_to_viewport(vp_idx, Some((si, *ri)));
                self.viewports[vp_idx].mpr_enabled = false;
                self.viewports[vp_idx].mpr_auto_applied = true;
            } else {
                self.assign_series_to_viewport(vp_idx, None);
            }
        }
        let kind = if prefer_tomo { "DBT" } else { "MG" };
        self.message = Some(crate::i18n::lf(
            "Applied {kind} {r}×{c} mammography hanging (RCC/LCC/RMLO/LMLO).",
            "Colgamiento mamográfico {kind} {r}×{c} aplicado (RCC/LCC/RMLO/LMLO).",
            &[("kind", &kind), ("r", &plan.rows), ("c", &plan.cols)],
        ));
        true
    }

    /// Estimates ACR BI-RADS breast density (A–D) from the active mammogram frame.
    pub(crate) fn estimate_active_breast_density(&mut self) {
        let vp_idx = self.active_viewport;
        let Some(frame) = self.viewport_frame(vp_idx).cloned() else {
            return;
        };
        let mono1 = frame.inverts;
        let pixels: Vec<f32> = match &frame.pixels {
            crate::frame::Pixels::Gray(v) => v.clone(),
            crate::frame::Pixels::Rgba(rgba) => rgba
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| 0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32)
                .collect(),
        };
        match crate::imaging::mammo_hanging::estimate_breast_density(&pixels, mono1) {
            Some(est) => {
                let es = self.lang == crate::i18n::Lang::Es;
                let desc = est.description(es);
                let pct = format!("{:.1}", est.dense_percent);
                self.message = Some(crate::i18n::lf(
                    "Breast Density: {pct}% fibroglandular · {desc}",
                    "Densidad mamaria: {pct}% fibroglandular · {desc}",
                    &[("pct", &pct), ("desc", &desc)],
                ));
            }
            None => {
                self.message = Some(
                    crate::i18n::l(
                        "Could not estimate breast density on this image.",
                        "No se pudo estimar la densidad mamaria en esta imagen.",
                    )
                    .to_string(),
                );
            }
        }
    }

    /// Computes total 3D volume (cm³) of closed ROIs drawn across slices of the active series.
    pub(crate) fn compute_active_series_roi_volume(&mut self) {
        let vp_idx = self.active_viewport;
        let Some((si, ri)) = self.viewports[vp_idx].selected else {
            return;
        };
        let Some(ref idx) = self.index else {
            return;
        };
        let Some(se) = idx.studies.get(si).and_then(|st| st.series.get(ri)) else {
            return;
        };
        let mut slice_areas: Vec<(f64, f64)> = Vec::new();
        let mut fallback_thick = 1.0_f64;
        for (sl_i, sl) in se.slices.iter().enumerate() {
            let key = (sl.path.clone(), sl.frame);
            let Some(items) = self.measures.get(&key) else {
                continue;
            };
            let Some((sp_y, sp_x)) = sl.spacing else {
                continue;
            };
            if sp_x <= 0.0 || sp_y <= 0.0 {
                continue;
            }
            let mut area_mm2 = 0.0_f64;
            for m in items {
                let area_px2: f64 = match m {
                    Measure::Oval(a, b) => {
                        let rx = ((b.x - a.x) * 0.5).abs() as f64;
                        let ry = ((b.y - a.y) * 0.5).abs() as f64;
                        std::f64::consts::PI * rx * ry
                    }
                    Measure::Rect(a, b) => ((b.x - a.x).abs() * (b.y - a.y).abs()) as f64,
                    Measure::Polygon(pts) | Measure::Pencil(pts) if pts.len() >= 3 => {
                        let outline: Vec<crate::roi::RoiPoint> = pts
                            .iter()
                            .map(|p| crate::roi::RoiPoint::new(p.x as f64, p.y as f64))
                            .collect();
                        crate::roi::RoiPlanarGeometry::area_of_polygon(&outline) as f64
                    }
                    _ => 0.0,
                };
                area_mm2 += area_px2 * sp_x * sp_y;
            }
            if area_mm2 > 0.0 {
                let z = sl.slice_location.unwrap_or(sl_i as f64);
                slice_areas.push((z, area_mm2));
            }
        }
        if se.slices.len() >= 2
            && let (Some(a), Some(b)) = (se.slices[0].slice_location, se.slices[1].slice_location)
        {
            let d = (b - a).abs();
            if d > 0.0 {
                fallback_thick = d;
            }
        }
        match crate::roi::compute_roi_volume_cm3(&slice_areas, fallback_thick) {
            Some(vol_cm3) => {
                let n = slice_areas.len();
                self.message = Some(crate::i18n::lf("ROI Volume: {vol_cm3} cm³ ({n} slices)", "Volumen ROI: {vol_cm3} cm³ ({n} cortes)", &[("vol_cm3", &format!("{:.2}", vol_cm3)), ("n", &n)]));
            }
            None => {
                self.message = Some(
                    crate::i18n::l("Draw at least one closed ROI (Oval, Rect, Polygon, or Pencil) to compute volume", "Dibuje al menos una ROI cerrada (Óvalo, Rect, Polígono o Lápiz) para calcular el volumen")
                    .to_string(),
                );
            }
        }
    }

    /// Copy the active study into a chosen folder with a DICOMDIR index
    /// (`crate::dicomdir_write`, from Ruthos), for a CD or a USB stick.
    pub(crate) fn export_study_dicomdir(&mut self) {
        let Some((si, _)) = self.viewports[self.active_viewport].selected else {
            return;
        };
        let Some(study) = self.index.as_ref().and_then(|i| i.studies.get(si)).cloned() else {
            return;
        };
        let Some(dir) = rfd::FileDialog::new().pick_folder() else {
            return;
        };
        if dir.join(crate::dicomdir_write::FILE_NAME).exists() || dir.join("DICOM").exists() {
            self.message = Some(
                crate::i18n::l(
                    "That folder already holds a DICOMDIR or a DICOM folder: choose an empty one.",
                    "Esa carpeta ya tiene un DICOMDIR o una carpeta DICOM: elija una vacía.",
                )
                .to_string(),
            );
            return;
        }
        self.message = Some(match crate::dicomdir_write::export_study(&study, &dir) {
            Ok(n) => crate::i18n::lf(
                "Study exported with a DICOMDIR ({n} files): {dir}",
                "Estudio exportado con DICOMDIR ({n} archivos): {dir}",
                &[("n", &n), ("dir", &dir.display())],
            ),
            Err(e) => crate::i18n::lf("Export failed: {e}", "La exportación falló: {e}", &[("e", &e)]),
        });
    }

    pub(crate) fn export_active_anonymized_dicom(&mut self) {
        let vp_idx = self.active_viewport;
        let Some((si, ri)) = self.viewports[vp_idx].selected else {
            return;
        };
        let Some(ref idx) = self.index else {
            return;
        };
        let Some(se) = idx.studies.get(si).and_then(|st| st.series.get(ri)) else {
            return;
        };
        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
            let opts = crate::export::AnonymizeOptions {
                templates: crate::deid_mask::load_templates(),
                ..Default::default()
            };
            // Header anonymization cannot remove text burned into the pixels (ultrasound,
            // screen captures, `BurnedInAnnotation = YES`): ultrasound with image regions is
            // masked outside them (`crate::deid_mask`); otherwise warn so the user checks.
            let first = se.slices.first().map(|sl| sl.path.clone());
            let burned_in = first.as_deref().is_some_and(crate::export::has_likely_burned_in_text);
            let masked = first.as_deref().is_some_and(|p| {
                dicom_object::OpenFileOptions::new()
                    .read_until(dicom_dictionary_std::tags::PIXEL_DATA)
                    .open_file(p)
                    .is_ok_and(|o| !crate::deid_mask::regions_union(&crate::frame::read_us_regions(&o)).is_empty())
            });
            let mut note = String::new();
            if masked {
                note.push_str(crate::i18n::l(
                    " · Text outside the ultrasound image areas was blanked; check the images before sharing.",
                    " · Se borró el texto fuera de las áreas de imagen de la ecografía; revise las imágenes antes de compartir.",
                ));
            } else if burned_in {
                note.push_str(crate::i18n::l(
                    " · Warning: patient text may be burned into the pixels; check the images before sharing.",
                    " · Atención: puede haber texto del paciente grabado en la imagen; revíselas antes de compartir.",
                ));
            }
            let slices = se.slices.clone();
            match crate::export::anonymize_series(&slices, &dir, &opts) {
                Ok(copy) if copy.findings.is_empty() => {
                    self.message = Some(Self::anonymized_message(&copy, &dir, &note));
                }
                Ok(copy) => {
                    self.anon_review = Some(anon_review::AnonReview {
                        slices,
                        dir,
                        opts,
                        copy,
                        blank: Default::default(),
                        note,
                        register: None,
                    });
                }
                Err(e) => {
                    self.message = Some(crate::i18n::lf(
                        "Anonymized DICOM export failed: {e}",
                        "Error al exportar DICOM anonimizado: {e}",
                        &[("e", &e)],
                    ));
                }
            }
        }
    }

    fn set_copy_policy(&mut self, policy: crate::db::CopyToLibraryPolicy) {
        self.copy_policy = policy;
        if let Some(ref db) = self.db {
            let _ = db.set_setting("copy_to_library_policy", policy.as_str());
        }
    }

    fn copy_ephemeral_studies_to_library(&mut self) {
        let Some(ref mut index) = self.index else {
            return;
        };
        let mut zip_sources: Vec<(String, Vec<PathBuf>)> = Vec::new();
        for st in &mut index.studies {
            let is_zip = st.series.iter().any(|se| {
                se.slices.first().is_some_and(|sl| {
                    let p = sl.path.to_string_lossy();
                    p.contains("sekhmetx-zip-") || p.contains("rdicom-zip-cache")
                })
            });
            if is_zip {
                let zips: Vec<PathBuf> = st
                    .series
                    .iter()
                    .flat_map(|se| se.slices.iter())
                    .filter_map(|sl| crate::dicom_index::original_zip_for_extracted_path(&sl.path))
                    .collect();
                if !zips.is_empty() {
                    zip_sources.push((st.uid.clone(), zips));
                }
                let _ = crate::db::copy_study_into_library_with_format(st, self.study_storage_zip);
            }
        }
        if let Some(ref mut db) = self.db {
            let _ = db.save_index(index);
            for (uid, zips) in zip_sources {
                db.set_study_source_paths(&uid, &zips);
            }
        }
    }

    pub(crate) fn viewport_measure_key(&self, vp_idx: usize) -> Option<(PathBuf, u32)> {
        let vp = self.viewports.get(vp_idx)?;
        let series = self.viewport_series(vp_idx)?;
        if vp.mpr_enabled
            && let (Some(vol), Some(plane)) = (self.viewport_volume(vp_idx), &vp.mpr_plane)
            && dot3(plane.normal, vol.slice_dir).abs() <= 0.99
        {
            let n = plane.normal;
            return Some((
                PathBuf::from(format!(
                    "mpr://{}/{:.2}_{:.2}_{:.2}",
                    series.uid, n[0], n[1], n[2]
                )),
                vp.slice as u32,
            ));
        }
        let s = series.slices.get(vp.slice).or_else(|| series.slices.last())?;
        Some((s.path.clone(), s.frame))
    }

    /// Returns the original `.zip` path for study `si`, if it was opened from a `.zip` in this session.
    pub(crate) fn study_zip_origin(&self, si: usize) -> Option<PathBuf> {
        let st = self.study_at(si)?;
        st.series.iter().find_map(|se| {
            se.slices
                .first()
                .and_then(|sl| dicom_index::original_zip_for_extracted_path(&sl.path))
        })
    }

    /// Opens the manual `.zip` rename dialog for study `si`.
    pub(crate) fn open_rename_zip_for_study(&mut self, si: usize) {
        let Some(zip_path) = self.study_zip_origin(si) else {
            return;
        };
        let Some(st) = self.study_at(si) else {
            return;
        };
        let uid = st.uid.clone();
        let suggested = dicom_index::suggested_study_zip_stem(st);
        self.rename_zip_text = suggested;
        self.rename_zip_target = Some((uid, zip_path));
    }

    // ------------------------------------------------------- background work

    fn poll_background(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.update_rx
            && let Ok(res) = rx.try_recv() {
                self.update_rx = None;
                self.update_status = match res {
                    Ok(Some(info)) => crate::updater::UpdateStatus::Available(info),
                    Ok(None) => crate::updater::UpdateStatus::UpToDate(
                        env!("CARGO_PKG_VERSION").to_string(),
                    ),
                    Err(e) => crate::updater::UpdateStatus::Error(format!("{e:#}")),
                };
            }
        if let Some(rx) = &self.install_rx
            && let Ok(res) = rx.try_recv() {
                self.install_rx = None;
                self.update_status = match res {
                    Ok(tag) => crate::updater::UpdateStatus::Installed(tag),
                    Err(e) => crate::updater::UpdateStatus::Error(format!("{e:#}")),
                };
            }

        while let Ok(ev) = self.pacs_rx.try_recv() {
            self.pacs_busy = false;
            match ev {
                PacsBgResult::Qido(Ok(studies)) => {
                    let n = studies.len();
                    self.pacs_results = studies;
                    self.pacs_status = Some(crate::i18n::lf("Found {n} study(ies).", "{n} estudio(s) encontrados.", &[("n", &n)]));
                }
                PacsBgResult::Qido(Err(e)) => {
                    self.pacs_status = Some(crate::i18n::lf("QIDO-RS error: {e}", "Error QIDO-RS: {e}", &[("e", &e)]));
                }
                PacsBgResult::Wado(Ok((dir, count))) => {
                    self.pacs_status = Some(crate::i18n::lf("Retrieved {count} file(s). Opening study…", "{count} archivos descargados. Abriendo estudio…", &[("count", &count)]));
                    self.show_pacs_modal = false;
                    self.show_database_view = false;
                    self.start_scan(vec![dir]);
                }
                PacsBgResult::Wado(Err(e)) => {
                    self.pacs_status = Some(crate::i18n::lf("WADO-RS error: {e}", "Error WADO-RS: {e}", &[("e", &e)]));
                }
                PacsBgResult::Echo(Ok(ms)) => {
                    self.pacs_status = Some(crate::i18n::lf("C-ECHO succeeded ({ms} ms).", "C-ECHO exitoso ({ms} ms).", &[("ms", &ms)]));
                }
                PacsBgResult::Echo(Err(e)) => {
                    self.pacs_status = Some(crate::i18n::lf("C-ECHO failed: {e}", "Error C-ECHO: {e}", &[("e", &e)]));
                }
                PacsBgResult::Find(Ok(studies)) => {
                    let n = studies.len();
                    self.pacs_results = studies;
                    self.pacs_status = Some(crate::i18n::lf("C-FIND: found {n} study(ies).", "C-FIND: {n} estudio(s) encontrados.", &[("n", &n)]));
                }
                PacsBgResult::Find(Err(e)) => {
                    self.pacs_status = Some(crate::i18n::lf("C-FIND failed: {e}", "Error C-FIND: {e}", &[("e", &e)]));
                }
                PacsBgResult::Store(Ok(sent)) => {
                    let mut m = crate::i18n::lf("Sent {count} DICOM file(s) successfully.", "Enviados {count} archivo(s) DICOM exitosamente.", &[("count", &sent.sent)]);
                    if sent.warned > 0 {
                        m.push_str(&crate::i18n::lf(" {n} stored with a warning from the PACS.", " {n} guardados con un aviso del PACS.", &[("n", &sent.warned)]));
                    }
                    if sent.failed > 0 {
                        m.push_str(&crate::i18n::lf(
                            " {n} not taken ({first}).",
                            " {n} no aceptados ({first}).",
                            &[("n", &sent.failed), ("first", &sent.first_problem.clone().unwrap_or_default())],
                        ));
                    }
                    if self.pacs_commit && !sent.stored.is_empty() {
                        m.push_str(crate::i18n::l(" Asking the PACS to confirm…", " Pidiendo confirmación al PACS…"));
                        self.pacs_busy = true;
                    }
                    self.pacs_status = Some(m);
                }
                PacsBgResult::Store(Err(e)) => {
                    self.pacs_status = Some(crate::i18n::lf("Send failed: {e}", "Error al enviar: {e}", &[("e", &e)]));
                }
                PacsBgResult::Committed(r) => {
                    self.pacs_status = Some(match r {
                        Ok(m) => m,
                        Err(e) => crate::i18n::lf("Storage commitment failed: {e}", "Falló la confirmación de almacenamiento: {e}", &[("e", &e)]),
                    });
                }
                PacsBgResult::Retrieved(Ok((dir, r))) => {
                    if r.files.is_empty() {
                        self.pacs_status = Some(if self.scp_stop.is_some() {
                            crate::i18n::lf(
                                "{method}: the PACS reports {n} image(s) sent; they arrive through the receiver below.",
                                "{method}: el PACS informa {n} imagen(es) enviadas; llegan por el receptor de abajo.",
                                &[("method", &r.method), ("n", &r.completed)],
                            )
                        } else {
                            crate::i18n::lf(
                                "{method}: the PACS sends to this computer's receiver, which is off: start it below and retrieve again.",
                                "{method}: el PACS envía al receptor de este equipo, que está apagado: enciéndalo abajo y vuelva a traer.",
                                &[("method", &r.method)],
                            )
                        });
                    } else {
                        self.pacs_status = Some(crate::i18n::lf(
                            "{method}: {n} file(s) retrieved{failed}. Opening…",
                            "{method}: {n} archivo(s) recibidos{failed}. Abriendo…",
                            &[
                                ("method", &r.method),
                                ("n", &r.files.len()),
                                ("failed", &if r.failed > 0 { crate::i18n::lf(", {n} failed", ", {n} fallidos", &[("n", &r.failed)]) } else { String::new() }),
                            ],
                        ));
                        self.show_database_view = false;
                        self.start_scan(vec![dir]);
                    }
                }
                PacsBgResult::Retrieved(Err(e)) => {
                    self.pacs_status = Some(crate::i18n::lf("Retrieve failed: {e}", "Error al traer: {e}", &[("e", &e)]));
                }
                PacsBgResult::Series(uid, Ok(series)) => {
                    self.pacs_status = Some(crate::i18n::lf("{n} series.", "{n} series.", &[("n", &series.len())]));
                    self.pacs_series.insert(uid, series);
                }
                PacsBgResult::Series(_, Err(e)) => {
                    self.pacs_status = Some(crate::i18n::lf("Series search failed: {e}", "Error al buscar series: {e}", &[("e", &e)]));
                }
                PacsBgResult::Worklist(Ok(items)) => {
                    self.pacs_status = Some(crate::i18n::lf("Worklist: {n} scheduled procedure(s).", "Lista de trabajo: {n} procedimiento(s) programados.", &[("n", &items.len())]));
                    self.pacs_worklist = items;
                }
                PacsBgResult::Worklist(Err(e)) => {
                    self.pacs_status = Some(crate::i18n::lf("Worklist search failed: {e}", "Error al buscar la lista de trabajo: {e}", &[("e", &e)]));
                }
                PacsBgResult::Routing(m) => {
                    self.message = Some(m);
                }
                PacsBgResult::AutoRetrieved(dir) => {
                    self.auto_pending_scans.push(dir);
                }
                PacsBgResult::ScpReceived(dir, count) => {
                    self.routing_pending.push(dir.clone());
                    self.pacs_status = Some(crate::i18n::lf("Received {count} DICOM file(s) via C-STORE SCP. Opening…", "Recibidos {count} archivo(s) DICOM por C-STORE SCP. Abriendo…", &[("count", &count)]));
                    self.show_database_view = false;
                    self.start_scan(vec![dir]);
                }
                PacsBgResult::PrefetchFound {
                    for_study_uid,
                    priors,
                } => {
                    let count = priors.len();
                    self.remote_priors_for = Some(for_study_uid);
                    self.remote_priors = priors;
                    if count > 0 {
                        self.message = Some(crate::i18n::lf(
                            "PACS Prefetch: found {n} remote prior study(ies).",
                            "Precarga PACS: {n} estudio(s) previo(s) encontrados en PACS.",
                            &[("n", &count)],
                        ));
                        if self.pacs_prefetch.auto_retrieve {
                            let uids: Vec<String> = self
                                .remote_priors
                                .iter()
                                .take(self.pacs_prefetch.max_priors.clamp(1, 10))
                                .map(|p| p.study.study_uid.clone())
                                .collect();
                            for uid in uids {
                                self.retrieve_remote_prior(&uid, ctx);
                            }
                        }
                    }
                }
                PacsBgResult::PrefetchRetrieved { study_uid, res } => {
                    match res {
                        Ok((dir, count)) => {
                            self.remote_priors
                                .retain(|p| p.study.study_uid != study_uid);
                            self.auto_pending_scans.push(dir);
                            self.message = Some(crate::i18n::lf(
                                "Prefetched prior study ({count} files) added to library.",
                                "Estudio previo precargado ({count} archivos) agregado a la biblioteca.",
                                &[("count", &count)],
                            ));
                        }
                        Err(e) => {
                            if let Some(p) = self
                                .remote_priors
                                .iter_mut()
                                .find(|p| p.study.study_uid == study_uid)
                            {
                                p.retrieving = false;
                            }
                            self.message = Some(crate::i18n::lf(
                                "Prior prefetch failed: {e}",
                                "Falló la precarga de estudio previo: {e}",
                                &[("e", &e)],
                            ));
                        }
                    }
                }
            }
        }

        while let Ok(ev) = self.totalseg_rx.try_recv() {
            match ev {
                TotalSegBgResult::Progress(line) => {
                    self.totalseg_status = Some(line.clone());
                    self.totalseg_log.push(line);
                    if self.totalseg_log.len() > 8 {
                        self.totalseg_log.remove(0);
                    }
                }
                TotalSegBgResult::Segmented(Ok(ov)) => {
                    self.totalseg_busy = false;
                    let n = ov.structures.len();
                    let study_uid = self.study_at(ov.series_key.0).map(|s| s.uid.clone());
                    let auto_findings = crate::imaging::ai_models::derive_clinical_findings_for_pack(
                        crate::imaging::ai_models::AiModelPack::TotalSegmentator,
                        &ov,
                        [1.0, 1.0, 1.0],
                    );
                    self.anatomy_overlay = Some(ov);
                    self.anatomy_visible = true;
                    self.anatomy_rev = self.anatomy_rev.wrapping_add(1);
                    self.anatomy_slice_tex.clear();
                    if let Some(uid) = study_uid
                        && !auto_findings.is_empty()
                    {
                        self.ai_review.merge_findings(&uid, auto_findings);
                        self.ai_review
                            .save(&crate::crash_log::app_data_dir().join("ai_findings.json"));
                    }
                    let msg = crate::i18n::lf("Study Mode ready: {n} anatomical structure(s) loaded.", "Modo Estudio listo: {n} estructura(s) anatómica(s) cargadas.", &[("n", &n)]);
                    self.totalseg_status = Some(msg.clone());
                    self.message = Some(msg);
                }
                TotalSegBgResult::Segmented(Err(e)) => {
                    self.totalseg_busy = false;
                    self.totalseg_status = Some(crate::i18n::lf("TotalSegmentator error: {e}", "Error en TotalSegmentator: {e}", &[("e", &e)]));
                }
                TotalSegBgResult::PackInstalled(pack, Ok(path)) => {
                    self.totalseg_busy = false;
                    self.ai_pack_statuses = None;
                    if pack == crate::imaging::ai_models::AiModelPack::TotalSegmentator {
                        self.totalseg_exe_cache = Some(Some(path.clone()));
                    }
                    let name = pack.display_name();
                    let p = path.display().to_string();
                    self.totalseg_status = Some(crate::i18n::lf(
                        "{name} installed and offline-ready ({p})",
                        "{name} instalado y listo sin conexión ({p})",
                        &[("name", &name), ("p", &p)],
                    ));
                }
                TotalSegBgResult::PackInstalled(pack, Err(e)) => {
                    self.totalseg_busy = false;
                    self.ai_pack_statuses = None;
                    let name = pack.display_name();
                    self.totalseg_status = Some(crate::i18n::lf(
                        "{name} install failed: {e}",
                        "Error al instalar {name}: {e}",
                        &[("name", &name), ("e", &e)],
                    ));
                }
                TotalSegBgResult::PackSegmented(pack, Ok((ov, findings))) => {
                    self.totalseg_busy = false;
                    let n = ov.structures.len();
                    let study_uid = self.study_at(ov.series_key.0).map(|s| s.uid.clone());
                    self.anatomy_overlay = Some(ov);
                    self.anatomy_visible = true;
                    self.anatomy_rev = self.anatomy_rev.wrapping_add(1);
                    self.anatomy_slice_tex.clear();
                    if let Some(uid) = study_uid
                        && !findings.is_empty()
                    {
                        self.ai_review.merge_findings(&uid, findings);
                        self.ai_review
                            .save(&crate::crash_log::app_data_dir().join("ai_findings.json"));
                    }
                    let name = pack.display_name();
                    let msg = crate::i18n::lf(
                        "{name} complete: {n} structure(s) loaded & synced to AI Review.",
                        "{name} completado: {n} estructura(s) cargadas y sincronizadas en Revisión IA.",
                        &[("name", &name), ("n", &n)],
                    );
                    self.totalseg_status = Some(msg.clone());
                    self.message = Some(msg);
                }
                TotalSegBgResult::PackSegmented(pack, Err(e)) => {
                    self.totalseg_busy = false;
                    let name = pack.display_name();
                    self.totalseg_status = Some(crate::i18n::lf(
                        "{name} error: {e}",
                        "Error en {name}: {e}",
                        &[("name", &name), ("e", &e)],
                    ));
                }
            }
        }

        self.poll_watch_folders(ctx);
        if let Some(rx) = &self.horos_rx
            && let Ok(result) = rx.try_recv()
        {
            self.horos_rx = None;
            self.finish_horos_import(result);
        }

        if let Some(scan) = &self.scan {
            match scan.rx.try_recv() {
                Ok(index) => {
                    self.scan = None;
                    self.scan_gen += 1;
                    self.loader.reset();
                    self.cache.clear();
                    self.failed.clear();
                    self.volumes.clear();
                    self.volume_errors.clear();
                    self.pending_mpr_activate = None;
                    self.pending_plane_switch = None;
                    self.pending_force_mpr = None;
                    self.registrations.clear();
                    self.registrations_in_flight.clear();
                    self.locked_pairs.clear();
                    self.thumbnails.clear();
                    self.thumbnails_queued.clear();
                    for vp in &mut self.viewports {
                        vp.reset_series_state(None);
                    }
                    if index.studies.is_empty() {
                        if let Some(zerr) = dicom_index::take_last_zip_error() {
                            self.message = Some(format!("ZIP error: {zerr}"));
                        } else {
                            self.message = Some(format!(
                                "No DICOM images found ({} files checked).",
                                index.files_seen
                            ));
                        }
                    } else {
                        let _ = dicom_index::take_last_zip_error();
                        if self.auto_rename_zips {
                            let mut handled_zips = std::collections::HashSet::new();
                            let mut last_renamed: Option<String> = None;
                            for st in &index.studies {
                                if self.manually_renamed_zips.contains(&st.uid) {
                                    continue;
                                }
                                let orig_zip = st.series.iter().find_map(|se| {
                                    se.slices.first().and_then(|sl| {
                                        dicom_index::original_zip_for_extracted_path(&sl.path)
                                    })
                                });
                                if let Some(zip_path) = orig_zip
                                    && handled_zips.insert(zip_path.clone())
                                {
                                    let stem = dicom_index::suggested_study_zip_stem(st);
                                    if let Ok(new_path) =
                                        dicom_index::rename_zip_file(&zip_path, &stem)
                                        && new_path != zip_path
                                        && let Some(fname) =
                                            new_path.file_name().and_then(|n| n.to_str())
                                    {
                                        last_renamed = Some(fname.to_string());
                                    }
                                }
                            }
                            if let Some(fname) = last_renamed {
                                self.message = Some(crate::i18n::lf("Renamed ZIP to: {fname}", "ZIP renombrado a: {fname}", &[("fname", &fname)]));
                            }
                        }
                    }
                    let mut index = index;
                    let has_ephemeral_zip = index.studies.iter().any(|st| {
                        st.series.iter().any(|se| {
                            se.slices.first().is_some_and(|sl| {
                                let p = sl.path.to_string_lossy();
                                p.contains("sekhmetx-zip-") || p.contains("rdicom-zip-cache")
                            })
                        })
                    });
                    let mut zip_sources: Vec<(String, Vec<PathBuf>)> = Vec::new();
                    if self.copy_policy == crate::db::CopyToLibraryPolicy::Always {
                        for st in &mut index.studies {
                            let is_zip = st.series.iter().any(|se| {
                                se.slices.first().is_some_and(|sl| {
                                    let p = sl.path.to_string_lossy();
                                    p.contains("sekhmetx-zip-") || p.contains("rdicom-zip-cache")
                                })
                            });
                            if is_zip {
                                let zips: Vec<PathBuf> = st
                                    .series
                                    .iter()
                                    .flat_map(|se| se.slices.iter())
                                    .filter_map(|sl| {
                                        crate::dicom_index::original_zip_for_extracted_path(&sl.path)
                                    })
                                    .collect();
                                if !zips.is_empty() {
                                    zip_sources.push((st.uid.clone(), zips));
                                }
                                let _ = crate::db::copy_study_into_library_with_format(st, self.study_storage_zip);
                            }
                        }
                    } else if has_ephemeral_zip
                        && self.copy_policy == crate::db::CopyToLibraryPolicy::Ask
                    {
                        self.pending_copy_prompt = true;
                    }
                    let first = (!index.studies.is_empty()
                        && !index.studies[0].series.is_empty())
                    .then_some((0, 0));
                    let first_uid = index.studies.first().map(|s| s.uid.clone());
                    let merged = if let Some(db) = &mut self.db {
                        let _ = db.save_index(&index);
                        for (uid, zips) in zip_sources {
                            db.set_study_source_paths(&uid, &zips);
                        }
                        match db.load_index() {
                            Ok(saved) if !saved.studies.is_empty() => saved,
                            _ => index,
                        }
                    } else {
                        index
                    };
                    let target_sel = first_uid
                        .as_deref()
                        .and_then(|uid| {
                            merged
                                .studies
                                .iter()
                                .position(|s| s.uid == uid)
                                .filter(|&si| !merged.studies[si].series.is_empty())
                                .map(|si| (si, 0))
                        })
                        .or(first);
                    let now = Self::now_unix_secs();
                    let mut added_changed = false;
                    for st in &merged.studies {
                        if !self.study_added_at.contains_key(&st.uid) {
                            self.study_added_at.insert(st.uid.clone(), now);
                            added_changed = true;
                        }
                    }
                    if added_changed
                        && let Some(ref db) = self.db
                    {
                        crate::settings::AppSettings::new(db)
                            .set_study_added_at(&self.study_added_at);
                    }
                    self.index = Some(merged);
                    self.route_new_arrivals(ctx);
                    self.active_viewport = 0;
                    if let Some(sel) = target_sel {
                        self.assign_series_to_viewport(0, Some(sel));
                        self.populate_unassigned_viewports();
                    }
                }
                Err(_) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }

        self.poll_bone_removal(ctx);
        self.poll_angio_mode(ctx);

        for (key, result) in self.loader.poll() {
            if key.scan_gen != self.scan_gen {
                continue;
            }
            match result {
                Ok(mut frame) => {
                    // Check if any viewport has this series open and needs its reference default window.
                    let slice_len = self
                        .series_at((key.study, key.series))
                        .map_or(0, |s| s.slices.len());
                    let is_ref = Some(key.slice) == defaults::reference_index(slice_len);
                    if is_ref {
                        for vp in &mut self.viewports {
                            if vp.selected == Some((key.study, key.series))
                                && vp.series_default.is_none()
                            {
                                vp.series_default = Some(frame.default_window());
                            }
                        }
                        let tkey = (key.scan_gen, key.study, key.series);
                        if !self.thumbnails.contains_key(&tkey)
                            && let crate::frame::Pixels::Rgba(px) = &frame.pixels
                            && crate::imaging::colour_flow::shows_colour_flow(px)
                        {
                            self.thumb_colour_flow.insert(tkey);
                        }
                        self.thumbnails.entry(tkey).or_insert_with(|| {
                            let (tw, th, rgba) = frame.render_thumbnail(128);
                            let cimg = ColorImage::from_rgba_unmultiplied(
                                [tw as usize, th as usize],
                                &rgba,
                            );
                            
                            ctx.load_texture(
                                format!("thumb-{}-{}-{}", key.scan_gen, key.study, key.series),
                                cimg,
                                TextureOptions::LINEAR,
                            )
                        });
                    }
                    if !self.bone_undo.is_empty()
                        && let Some(st) = self.study_at(key.study)
                        && let Some(se) = st.series.get(key.series)
                    {
                        let st_uid = st.uid.as_str();
                        let se_uid = se.uid.as_str();
                        for edit in &self.bone_undo {
                            if edit.study_uid == st_uid && edit.series_uid == se_uid {
                                for sl in &edit.slices {
                                    if sl.index == key.slice {
                                        let f = Arc::make_mut(&mut frame);
                                        if let crate::frame::Pixels::Gray(ref mut pix) = f.pixels {
                                            sl.write(pix, true);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if self.cache.is_empty() {
                        let per = frame.bytes().max(1);
                        self.keep_radius = (CACHE_BUDGET_BYTES / per / 2).clamp(15, 5000);
                    }
                    self.cache.insert(key, frame);
                }
                Err(e) => {
                    self.failed.insert(key, e);
                }
            }
        }

        // Gather visible viewport focuses (and active fusion / MPR-group siblings) cleanly so
        // 3D volumes assemble one at a time without evicting their own slices mid-assembly.
        let cell_count = self.tiling.cell_count();
        // `(study, series, focus_slice, needs_2d_scroll_window)`
        let mut visible_focuses: Vec<(usize, usize, usize, bool)> =
            Vec::with_capacity(cell_count * 2);
        let mut sib_focuses: Vec<(usize, usize, usize)> = Vec::with_capacity(cell_count * 3);
        let mut vp_order: Vec<usize> = Vec::with_capacity(cell_count);
        if self.active_viewport < cell_count {
            vp_order.push(self.active_viewport);
        }
        for i in 0..cell_count {
            if i != self.active_viewport {
                vp_order.push(i);
            }
        }
        for &vp_idx in &vp_order {
            if let Some((st, se)) = self.viewports[vp_idx].selected {
                let raw_len = self.series_at((st, se)).map_or(1, |s| s.slices.len());
                let cur_s = self.viewports[vp_idx].slice.min(raw_len.saturating_sub(1));
                let needs_2d = !self.viewports[vp_idx].mpr_enabled
                    || self.viewports[vp_idx].convolution_idx.is_some();
                if let Some(existing) = visible_focuses
                    .iter_mut()
                    .find(|v| v.0 == st && v.1 == se)
                {
                    existing.3 |= needs_2d;
                } else {
                    visible_focuses.push((st, se, cur_s, needs_2d));
                }
                if self.viewports[vp_idx].fusion.enabled
                    && let Some((fst, fse)) = self.viewports[vp_idx].fusion.series
                    && !visible_focuses.iter().any(|v| v.0 == fst && v.1 == fse)
                {
                    let mid = self.series_at((fst, fse)).map_or(0, |s| s.slices.len() / 2);
                    visible_focuses.push((fst, fse, mid, true));
                }
                if let Some(study) = self.study_at(st)
                    && let Some(gid) = study.series.get(se).and_then(|s| s.mpr_group_id)
                    && let Some(group) = study.mpr_groups.get(gid)
                {
                    for &sib_se in &group.series_indices {
                        if sib_se != se
                            && !visible_focuses.iter().any(|v| v.0 == st && v.1 == sib_se)
                            && !sib_focuses.iter().any(|&(a, b, _)| a == st && b == sib_se)
                        {
                            let sib_mid =
                                study.series.get(sib_se).map_or(0, |s| s.slices.len() / 2);
                            sib_focuses.push((st, sib_se, sib_mid));
                        }
                    }
                }
            }
        }

        // Choose at most ONE series at a time to assemble its full `Volume3D`, checking that its
        // decoded `f32` frame buffer stays within `MAX_VOLUME_ASSEMBLE_FRAMES_BYTES`.
        let mut assembly_candidates: Vec<(usize, usize, usize)> =
            Vec::with_capacity(2 + visible_focuses.len() + sib_focuses.len());
        if let Some(ps) = self.pending_plane_switch
            && let Some(v) = visible_focuses.iter().find(|v| (v.0, v.1) == ps.key)
        {
            assembly_candidates.push((v.0, v.1, v.2));
        }
        if let Some((_, key, _)) = self.pending_mpr_activate
            && let Some(v) = visible_focuses.iter().find(|v| (v.0, v.1) == key)
        {
            assembly_candidates.push((v.0, v.1, v.2));
        }
        for &(st, se, sl, _) in &visible_focuses {
            assembly_candidates.push((st, se, sl));
        }
        for &(st, se, sl) in &sib_focuses {
            assembly_candidates.push((st, se, sl));
        }

        let mut assemble_target: Option<(usize, usize, usize)> = None;
        for (st, se, sl) in assembly_candidates {
            if self.volumes.contains_key(&(st, se)) || self.volume_errors.contains_key(&(st, se)) {
                continue;
            }
            let Some(se_ref) = self.series_at((st, se)) else {
                continue;
            };
            let forced = self.forced_mpr_series.contains(&(st, se));
            if !forced && (se_ref.slices.len() < 3 || se_ref.normal.is_none()) {
                continue;
            }
            let sample_bytes = self
                .cache
                .iter()
                .find(|(k, _)| k.study == st && k.series == se)
                .map(|(_, f)| f.bytes());
            let est_bytes = estimated_series_frame_bytes(se_ref, sample_bytes);
            if est_bytes > MAX_VOLUME_ASSEMBLE_FRAMES_BYTES {
                let est_mb = est_bytes / (1024 * 1024);
                crate::crash_log::log_line(
                    "WARN",
                    &format!(
                        "Skipping 3D volume assembly for series ({st},{se}): {} slices (~{est_mb} MB) exceeds {} MB budget",
                        se_ref.slices.len(),
                        MAX_VOLUME_ASSEMBLE_FRAMES_BYTES / (1024 * 1024)
                    ),
                );
                self.volume_errors.insert(
                    (st, se),
                    crate::volume::VolumeError::TooLargeForMemory {
                        slices: se_ref.slices.len(),
                        estimated_mb: est_mb,
                    },
                );
                continue;
            }
            assemble_target = Some((st, se, sl));
            break;
        }

        let assemble_key = assemble_target.map(|(st, se, _)| (st, se));
        let per_visible_keep = (self.keep_radius / visible_focuses.len().max(1)).clamp(64, 512);
        let volumes_ref = &self.volumes;
        self.cache.retain(|k, _| {
            let has_vol = volumes_ref.contains_key(&(k.study, k.series));
            should_retain_cached_slice(
                *k,
                assemble_key,
                &visible_focuses,
                has_vol,
                per_visible_keep,
            )
        });

        // Queue active 2D viewport windows plus the full slice set of `assemble_target`.
        let mut queue_targets: Vec<(usize, usize, usize, usize)> =
            Vec::with_capacity(visible_focuses.len() + 1);
        for &(st, se, cur_s, needs_2d) in &visible_focuses {
            let n = self.series_at((st, se)).map_or(0, |s| s.slices.len());
            if n == 0 {
                continue;
            }
            let rad = if Some((st, se)) == assemble_key {
                n
            } else if self.volumes.contains_key(&(st, se)) {
                if needs_2d { LOCAL_2D_KEEP_RADIUS } else { 0 }
            } else {
                per_visible_keep.min(LOCAL_2D_KEEP_RADIUS)
            };
            queue_targets.push((st, se, cur_s, rad));
        }
        if let Some((ast, ase, asl)) = assemble_target
            && !queue_targets.iter().any(|&(st, se, _, _)| st == ast && se == ase)
        {
            let n = self.series_at((ast, ase)).map_or(0, |s| s.slices.len());
            if n > 0 {
                queue_targets.push((ast, ase, asl, n));
            }
        }

        let loader_focuses: Vec<(usize, usize, usize)> = queue_targets
            .iter()
            .map(|&(st, se, sl, _)| (st, se, sl))
            .collect();
        let max_queue_radius = queue_targets
            .iter()
            .map(|&(_, _, _, r)| r)
            .max()
            .unwrap_or(0)
            .max(LOCAL_2D_KEEP_RADIUS);
        self.loader.update_focuses(&loader_focuses, max_queue_radius);

        let mut jobs = Vec::new();
        if let Some(index) = &self.index {
            for &(study, series, focus_slice, target_rad) in &queue_targets {
                let Some(se) = index.studies.get(study).and_then(|s| s.series.get(series)) else {
                    continue;
                };
                let n = se.slices.len();
                let max_d = target_rad.min(n);
                for d in 0..=max_d {
                    let indices: [Option<usize>; 2] = if d == 0 {
                        [Some(focus_slice), None]
                    } else {
                        [focus_slice.checked_sub(d), focus_slice.checked_add(d)]
                    };
                    for idx in indices.into_iter().flatten() {
                        if idx >= n {
                            continue;
                        }
                        let key = SliceKey {
                            scan_gen: self.scan_gen,
                            study,
                            series,
                            slice: idx,
                        };
                        if self.cache.contains_key(&key)
                            || self.failed.contains_key(&key)
                            || self.loader.is_pending(key)
                        {
                            continue;
                        }
                        let s = &se.slices[idx];
                        jobs.push(Job {
                            key,
                            path: s.path.clone(),
                            frame: s.frame,
                            urgent: d == 0,
                            distance: d,
                        });
                    }
                }
            }
        }
        for job in jobs {
            self.loader.request(job);
        }

        // Assemble `Volume3D` when all slices of `assemble_target` (or any ready visible series)
        // have arrived, then immediately free non-visible `f32` frames from `self.cache`.
        let mut newly_built_volume = false;
        let mut check_build: Vec<(usize, usize)> =
            visible_focuses.iter().map(|&(st, se, _, _)| (st, se)).collect();
        if let Some((ast, ase, _)) = assemble_target
            && !check_build.contains(&(ast, ase))
        {
            check_build.push((ast, ase));
        }
        let mut built_volumes: Vec<(usize, usize)> = Vec::new();
        for (study, series) in check_build {
            if self.volumes.contains_key(&(study, series)) {
                continue;
            }
            let Some(se) = self.series_at((study, series)).cloned() else {
                continue;
            };
            let n = se.slices.len();
            let forced = self.forced_mpr_series.contains(&(study, series));
            if !forced && (n < 3 || se.normal.is_none()) {
                continue;
            }
            let mut all_ready = true;
            let mut frames = Vec::with_capacity(n);
            for idx in 0..n {
                let key = SliceKey {
                    scan_gen: self.scan_gen,
                    study,
                    series,
                    slice: idx,
                };
                if let Some(f) = self.cache.get(&key) {
                    frames.push(f.clone());
                } else {
                    all_ready = false;
                    break;
                }
            }
            if all_ready {
                match Volume3D::from_series_checked(&se, &frames, forced) {
                    Ok(vol) => {
                        self.volume_errors.remove(&(study, series));
                        self.volumes.insert((study, series), vol);
                        newly_built_volume = true;
                        built_volumes.push((study, series));
                    }
                    Err(err) => {
                        self.volume_errors.insert((study, series), err);
                    }
                }
            }
        }
        if !built_volumes.is_empty() {
            self.cache.retain(|k, _| {
                if !built_volumes.contains(&(k.study, k.series)) {
                    return true;
                }
                visible_focuses.iter().any(|&(st, se, sl, needs_2d)| {
                    st == k.study
                        && se == k.series
                        && if needs_2d {
                            k.slice.abs_diff(sl) <= LOCAL_2D_KEEP_RADIUS
                        } else {
                            k.slice == sl
                        }
                })
            });
        }

        // Automatically enable 3D MPR on MPR-capable studies once their 3D volume is ready.
        for vp_idx in 0..cell_count {
            let Some(key) = self.viewports[vp_idx].selected else {
                continue;
            };
            if self.viewports[vp_idx].mpr_auto_applied || self.viewports[vp_idx].mpr_enabled {
                continue;
            }
            if self
                .pending_plane_switch
                .is_some_and(|ps| ps.vp_idx == vp_idx && ps.key == key)
            {
                continue;
            }
            let capable = self.series_at(key).is_some_and(|s| s.is_mpr_capable());
            if !capable {
                continue;
            }
            if let Some(vol) = self.volumes.get(&key).cloned() {
                self.viewports[vp_idx].mpr_auto_applied = true;
                let cur_s = self.viewports[vp_idx].slice.min(vol.depth.saturating_sub(1));
                let mut p = MprPlane3D::from_volume_native(&vol);
                let z_lps = vol.voxel_to_lps([
                    vol.width as f64 * 0.5,
                    vol.height as f64 * 0.5,
                    cur_s as f64,
                ]);
                p.offset_mm = dot3(sub3(z_lps, p.center_lps), p.normal);
                self.set_viewport_mpr_plane(vp_idx, p, false);
            }
        }

        if let Some(ps) = self.pending_plane_switch {
            if self.viewports[ps.vp_idx].selected != Some(ps.key) {
                self.pending_plane_switch = None;
            } else if let Some(vol) = self.volumes.get(&ps.key).cloned() {
                self.pending_plane_switch = None;
                self.viewports[ps.vp_idx].mpr_auto_applied = true;
                let is_native_target = self
                    .series_at(ps.key)
                    .is_some_and(|s| s.dominant_plane == ps.target_plane);
                let mut plane = if is_native_target {
                    MprPlane3D::from_volume_native(&vol)
                } else {
                    match ps.target_plane {
                        crate::dicom_index::DominantPlane::Axial => MprPlane3D::axial(vol.center_lps),
                        crate::dicom_index::DominantPlane::Coronal => {
                            MprPlane3D::coronal(vol.center_lps)
                        }
                        crate::dicom_index::DominantPlane::Sagittal => {
                            MprPlane3D::sagittal(vol.center_lps)
                        }
                        crate::dicom_index::DominantPlane::Oblique
                        | crate::dicom_index::DominantPlane::Unknown => {
                            MprPlane3D::from_volume_native(&vol)
                        }
                    }
                };
                if let Some(lps) = ps.target_lps {
                    let proj = dot3(sub3(lps, plane.center_lps), plane.normal);
                    let half = vol.projected_half_span_mm(plane.normal).max(1.0);
                    if proj.abs() <= half + 20.0 {
                        plane.offset_mm = proj;
                    }
                }
                self.set_viewport_mpr_plane(ps.vp_idx, plane, false);
            } else if !self.forced_mpr_series.contains(&ps.key)
                && self.volume_errors.contains_key(&ps.key)
            {
                self.pending_plane_switch = None;
                let is_native_target = self
                    .series_at(ps.key)
                    .is_some_and(|s| s.dominant_plane == ps.target_plane);
                if !is_native_target {
                    self.pending_force_mpr = Some(PendingForceMpr {
                        vp_idx: ps.vp_idx,
                        key: ps.key,
                        ortho: false,
                    });
                }
            }
        }

        if let Some((vp_idx, key, ortho)) = self.pending_mpr_activate {
            if self.viewports[vp_idx].selected != Some(key) {
                self.pending_mpr_activate = None;
            } else if self.volumes.contains_key(&key) {
                self.pending_mpr_activate = None;
                self.active_viewport = vp_idx;
                if ortho {
                    if !self.ortho_mpr_active {
                        self.toggle_orthogonal_mpr();
                    }
                } else if let Some(p) = self.effective_mpr_plane(vp_idx) {
                    self.set_viewport_mpr_plane(vp_idx, p, true);
                }
            } else if !self.forced_mpr_series.contains(&key) && self.volume_errors.contains_key(&key) {
                self.pending_mpr_activate = None;
                self.pending_force_mpr = Some(PendingForceMpr { vp_idx, key, ortho });
            }
        }

        // Drain completed background 3D registrations (one direction + exact inverse).
        let mut completed_reg = false;
        let mut completed_pairs: Vec<SeriesPair> = Vec::new();
        while let Ok((pair, reg)) = self.reg_rx.try_recv() {
            let inv = reg.inverse();
            self.registrations_in_flight.remove(&pair);
            self.registrations_in_flight.remove(&(pair.1, pair.0));
            // A hand-made lock that arrived while this was computing wins.
            if self.locked_pairs.contains(&pair) || self.locked_pairs.contains(&(pair.1, pair.0)) {
                continue;
            }
            crate::crash_log::log_line(
                "INFO",
                &format!(
                    "Registration finished: score {:.2}, outline-based {}, trusted {}",
                    reg.correlation,
                    reg.outline_based,
                    reg.is_reliable()
                ),
            );
            self.registrations.insert(pair, reg);
            self.registrations.insert((pair.1, pair.0), inv);
            completed_pairs.push(pair);
            completed_reg = true;
        }
        // A trusted alignment just arrived: with Cut linked, turn the other viewports
        // to match the viewport the comparison started from (no manual rotation needed).
        if !completed_pairs.is_empty() && self.link_cut && !self.ortho_mpr_active {
            let count = self.tiling.cell_count();
            let master = self.link_master.filter(|&m| m < count).unwrap_or(self.active_viewport.min(count.saturating_sub(1)));
            if let Some(master_sel) = self.viewports.get(master).and_then(|v| v.selected) {
                for other_idx in 0..count {
                    let Some(other_sel) = self.viewports[other_idx].selected else {
                        continue;
                    };
                    let pair = (master_sel, other_sel);
                    let just_done = completed_pairs.iter().any(|&p| p == pair || p == (other_sel, master_sel));
                    if other_idx != master
                        && just_done
                        && self.are_viewports_linked(master, other_idx)
                        && !self.locked_pairs.contains(&pair)
                        && self.registrations.get(&pair).is_some_and(|r| r.is_reliable())
                    {
                        self.align_plane_to(master, other_idx);
                    }
                }
            }
        }

        // Automatically compute 3D Rigid Registration between the active viewport's volume
        // and any other visible viewport's volume on a worker thread so the UI never freezes.
        if !self.ortho_mpr_active && cell_count > 1 {
            let leader_idx = self.active_viewport.min(cell_count - 1);
            if let (Some(leader_sel), Some(vol_a)) = (
                self.viewports[leader_idx].selected,
                self.viewport_volume(leader_idx).cloned(),
            ) {
                let mut auto_sync_needed = newly_built_volume || completed_reg;
                for other_idx in 0..cell_count {
                    if other_idx == leader_idx {
                        continue;
                    }
                    if let (Some(other_sel), Some(vol_b)) = (
                        self.viewports[other_idx].selected,
                        self.viewport_volume(other_idx).cloned(),
                    )
                        && other_sel != leader_sel
                            && !self.registrations.contains_key(&(leader_sel, other_sel))
                            && !self.registrations_in_flight.contains(&(leader_sel, other_sel))
                        {
                            let same_for = matches!(
                                (&vol_a.frame_of_reference_uid, &vol_b.frame_of_reference_uid),
                                (Some(a), Some(b)) if !a.is_empty() && a == b
                            );
                            if same_for {
                                let id = RigidTransform3D::identity(1.0);
                                self.registrations.insert((leader_sel, other_sel), id.clone());
                                self.registrations.insert((other_sel, leader_sel), id);
                                auto_sync_needed = true;
                            } else {
                                self.registrations_in_flight.insert((leader_sel, other_sel));
                                self.registrations_in_flight.insert((other_sel, leader_sel));
                                let va = vol_a.clone();
                                let vb = vol_b.clone();
                                let tx = self.reg_tx.clone();
                                let ctx_clone = ctx.clone();
                                std::thread::spawn(move || {
                                    let reg = RigidTransform3D::register(&va, &vb);
                                    let _ = tx.send(((leader_sel, other_sel), reg));
                                    ctx_clone.request_repaint();
                                });
                            }
                        }
                }
                if auto_sync_needed && self.sync_mode == SliceSynchronization::Absolute {
                    self.synchronize_mpr_followers(leader_idx);
                }
            }
        }

        // Cine playback on the active viewport (and synchronized followers).

        let active_count = self.viewport_slice_count(self.active_viewport);
        if self.playing && active_count > 1 {
            let now = ctx.input(|i| i.time);
            if now - self.last_tick >= 1.0 / self.fps as f64 {
                let cur = self.active_cell().slice;
                let (lo, hi) = match self.viewport_loop_trim(self.active_viewport) {
                    Some(t) if !self.active_cell().mpr_enabled => {
                        (t.first as usize, (t.last as usize).min(active_count.saturating_sub(1)))
                    }
                    _ => (0, active_count.saturating_sub(1)),
                };
                let next = if self.cine_bounce && hi > lo {
                    if self.cine_forward {
                        if cur >= hi {
                            self.cine_forward = false;
                            hi.saturating_sub(1)
                        } else {
                            (cur + 1).max(lo)
                        }
                    } else if cur <= lo {
                        self.cine_forward = true;
                        (lo + 1).min(hi)
                    } else {
                        cur.saturating_sub(1).min(hi)
                    }
                } else {
                    match self.viewport_loop_trim(self.active_viewport) {
                        Some(t) if !self.active_cell().mpr_enabled => t.after(cur as u32, 1) as usize,
                        _ => (cur + 1) % active_count,
                    }
                };
                let mpr_ready = self.active_cell().mpr_enabled
                    && self.active_cell().convolution_idx.is_none()
                    && self.viewport_volume(self.active_viewport).is_some();
                if mpr_ready
                    || self
                        .viewport_slice_key(self.active_viewport, next)
                        .is_some_and(|key| {
                            self.cache.contains_key(&key) || self.failed.contains_key(&key)
                        })
                {
                    self.set_viewport_slice(self.active_viewport, next as isize, true);
                    self.last_tick = now;
                    // A loop per tile (after Ruthos): every other tile showing an
                    // ultrasound loop plays at the same time, round its own loop.
                    for v in 0..self.tiling.cell_count().min(self.viewports.len()) {
                        if v == self.active_viewport || !self.viewport_is_loop(v) {
                            continue;
                        }
                        let (cur, n) = (self.viewports[v].slice, self.viewport_slice_count(v));
                        let next = match self.viewport_loop_trim(v) {
                            Some(t) => t.after(cur as u32, 1) as usize,
                            None => (cur + 1) % n,
                        };
                        if self.viewport_slice_key(v, next).is_some_and(|k| self.cache.contains_key(&k) || self.failed.contains_key(&k)) {
                            self.set_viewport_slice(v, next as isize, false);
                        }
                    }
                }
            }
            ctx.request_repaint();
        }
    }

    // ------------------------------------------------------------- input

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if !dropped.is_empty() {
            self.start_scan(dropped);
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        if ctx.input(|i| i.modifiers.command && i.modifiers.shift && i.key_pressed(Key::U)) {
            self.show_open_url_modal = true;
            return;
        }
        if !self.show_database_view && self.handle_dial_keys(ctx) {
            return;
        }
        if !self.show_database_view
            && ctx.input(|i| i.modifiers.command && i.modifiers.shift && i.key_pressed(Key::C))
        {
            self.copy_active_rois(self.active_viewport);
            return;
        }
        if !self.show_database_view
            && ctx.input(|i| i.modifiers.command && i.modifiers.shift && i.key_pressed(Key::V))
        {
            self.paste_rois_to_viewport(self.active_viewport);
            return;
        }
        if !self.show_database_view
            && ctx.input(|i| {
                i.events.iter().any(|e| matches!(e, egui::Event::Copy))
                    || (i.modifiers.command && !i.modifiers.shift && i.key_pressed(Key::C))
            })
        {
            self.request_copy_active_viewport(ctx);
            return;
        }
        if !self.show_database_view
            && ctx.input(|i| {
                (i.modifiers.command && i.modifiers.shift && i.key_pressed(Key::Z))
                    || (i.modifiers.command && i.key_pressed(Key::Y))
            })
        {
            self.redo_last_roi();
            return;
        }
        if !self.show_database_view
            && ctx.input(|i| i.modifiers.command && !i.modifiers.shift && i.key_pressed(Key::Z))
        {
            self.undo_last_roi();
            return;
        }
        // Check user-customized single-letter shortcuts first.
        if !self.custom_shortcuts.is_empty() {
            let mut matched_action: Option<String> = None;
            ctx.input(|i| {
                if i.modifiers.command || i.modifiers.ctrl || i.modifiers.alt {
                    return;
                }
                for (action, key_str) in &self.custom_shortcuts {
                    if let Some(k) = Key::from_name(key_str.trim())
                        && i.key_pressed(k)
                    {
                        matched_action = Some(action.clone());
                        break;
                    }
                }
            });
            if let Some(action) = matched_action {
                let vp = self.active_viewport;
                match action.as_str() {
                    "wl" => {
                        self.tool = Tool::WindowLevel;
                        self.drawing.clear();
                    }
                    "scroll" => {
                        self.tool = Tool::Scroll;
                        self.drawing.clear();
                    }
                    "pan" => {
                        self.tool = Tool::Pan;
                        self.drawing.clear();
                    }
                    "zoom" => {
                        self.tool = Tool::Zoom;
                        self.drawing.clear();
                    }
                    "length" => {
                        self.tool = Tool::Length;
                        self.drawing.clear();
                    }
                    "oval" => {
                        self.tool = Tool::Oval;
                        self.drawing.clear();
                    }
                    "reset" => {
                        self.viewports[vp].reset_view();
                        self.viewports[vp].reset_clut();
                        self.viewports[vp].invert = false;
                        self.set_active_window(None);
                    }
                    "key_image" => self.toggle_viewport_key_image(vp),
                    "pacs" => self.show_pacs_modal = !self.show_pacs_modal,
                    _ => {}
                }
                return;
            }
        }
        let keys = [
            Key::ArrowUp,
            Key::ArrowDown,
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::PageUp,
            Key::PageDown,
            Key::Home,
            Key::End,
            Key::I,
            Key::R,
            Key::H,
            Key::V,
            Key::P,
            Key::K,
            Key::Space,
            Key::Delete,
            Key::Backspace,
            Key::Escape,
            Key::F1,
            Key::Enter,
            Key::W,
            Key::S,
            Key::O,
            Key::M,
            Key::L,
            Key::A,
            Key::C,
            Key::E,
            Key::B,
            Key::G,
            Key::F,
            Key::T,
            Key::Y,
            Key::U,
            Key::X,
            Key::Z,
            Key::OpenBracket,
            Key::CloseBracket,
            Key::Num0,
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        let pressed: Vec<Key> =
            ctx.input(|i| keys.iter().copied().filter(|k| i.key_pressed(*k)).collect());
        let vp = self.active_viewport;
        for key in pressed {
            match key {
                Key::F1 => self.show_quickstart_modal = !self.show_quickstart_modal,
                Key::ArrowUp | Key::ArrowLeft => self.step_viewport_slice(vp, -1),
                Key::ArrowDown | Key::ArrowRight => self.step_viewport_slice(vp, 1),
                Key::PageUp => self.step_viewport_slice(vp, -10),
                Key::PageDown => self.step_viewport_slice(vp, 10),
                Key::Home => self.set_viewport_slice(vp, 0, true),
                Key::End => self.set_viewport_slice(vp, isize::MAX, true),
                Key::I => self.viewports[vp].invert = !self.viewports[vp].invert,
                Key::H => self.viewports[vp].x_flipped = !self.viewports[vp].x_flipped,
                Key::V => self.viewports[vp].y_flipped = !self.viewports[vp].y_flipped,
                Key::R => {
                    self.viewports[vp].reset_view();
                    self.viewports[vp].reset_clut();
                    self.viewports[vp].invert = false;
                    self.set_active_window(None);
                }
                Key::P | Key::Space => self.playing = !self.playing,
                Key::Delete | Key::Backspace => {
                    self.delete_selected_or_last_roi(vp);
                }
                Key::Escape => {
                    self.sculpt_mode = None;
                    self.sculpt_lasso.clear();
                    self.clear_roi_interaction_state();
                }
                Key::Enter => {
                    if self.tool == Tool::CurvedPath && self.drawing.len() >= 3 {
                        if let Some(f) = self.viewport_frame(vp).cloned() {
                            self.finish_curved_path(vp, &f);
                        }
                    } else if self.tool == Tool::Polygon && self.drawing.len() >= 3 {
                        let pts = std::mem::take(&mut self.drawing);
                        self.drawing_lps.clear();
                        if let Some(k) = self.viewport_measure_key(vp) {
                            self.commit_single_roi(k, Measure::Polygon(pts));
                        }
                    } else if self.tool == Tool::OpenPolygon
                        && (self.drawing.len() >= 2 || self.drawing_lps.len() >= 2)
                    {
                        let pts = std::mem::take(&mut self.drawing);
                        let lps_pts = std::mem::take(&mut self.drawing_lps);
                        let spans_slices = lps_pts.len() >= 2
                            && lps_pts.iter().any(|(_, k)| *k != lps_pts[0].1);
                        if spans_slices {
                            let anchor = lps_pts[0].1.clone();
                            let vertices: Vec<[f64; 3]> =
                                lps_pts.into_iter().map(|(p, _)| p).collect();
                            let series_uid = self
                                .viewport_series(vp)
                                .map(|s| s.uid.clone())
                                .unwrap_or_default();
                            let for_uid = self
                                .viewport_frame(vp)
                                .and_then(|f| f.frame_of_reference_uid.clone())
                                .unwrap_or_default();
                            let m = Measure::VolumePath {
                                points_lps: vertices,
                                smoothed: false,
                                series_uid,
                                frame_of_reference_uid: for_uid,
                                position_revision:
                                    crate::roi::patient_space::RoiPatientPositionRevision::CURRENT,
                            };
                            if !m.is_degenerate() {
                                self.commit_single_roi(anchor, m);
                            }
                        } else if pts.len() >= 2
                            && let Some(k) = self.viewport_measure_key(vp)
                        {
                            self.commit_single_roi(k, Measure::OpenPolygon(pts));
                        }
                    }
                }
                Key::W => {
                    self.tool = Tool::WindowLevel;
                    self.drawing.clear();
                    self.angle_pending = None;
                }
                Key::A => {
                    self.switch_viewport_to_plane(vp, crate::dicom_index::DominantPlane::Axial);
                }
                Key::K => {
                    self.toggle_viewport_key_image(vp);
                }
                Key::C => {
                    self.switch_viewport_to_plane(vp, crate::dicom_index::DominantPlane::Coronal);
                }
                Key::S => {
                    self.switch_viewport_to_plane(vp, crate::dicom_index::DominantPlane::Sagittal);
                }
                Key::O => {
                    self.tool = Tool::Orbit3D;
                    self.drawing.clear();
                    self.angle_pending = None;
                }
                Key::M | Key::L => {
                    self.tool = Tool::Length;
                    self.drawing.clear();
                    self.angle_pending = None;
                }
                Key::E => {
                    self.tool = Tool::Oval;
                    self.drawing.clear();
                    self.angle_pending = None;
                }
                Key::B => {
                    self.tool = Tool::Rect;
                    self.drawing.clear();
                    self.angle_pending = None;
                }
                Key::G => {
                    self.tool = Tool::Polygon;
                    self.drawing.clear();
                    self.angle_pending = None;
                }
                Key::F => {
                    self.tool = Tool::Pencil;
                    self.drawing.clear();
                    self.angle_pending = None;
                }
                Key::T => {
                    self.tool = Tool::Point;
                    self.drawing.clear();
                    self.angle_pending = None;
                    self.cobb_pending = None;
                }
                Key::U => {
                    self.tool = Tool::CurvedPath;
                    self.drawing.clear();
                }
                Key::X if self.viewports[vp].vr_enabled => {
                    // Scissors on (cut inside the loop) / off.
                    self.sculpt_mode = match self.sculpt_mode {
                        None => Some(crate::sculpt::CutSide::Inside),
                        Some(_) => None,
                    };
                    self.sculpt_lasso.clear();
                }
                Key::Y => {
                    self.tool = Tool::Arrow;
                    self.drawing.clear();
                    self.angle_pending = None;
                    self.cobb_pending = None;
                }
                Key::Z => {
                    self.tool = Tool::Zoom;
                    self.drawing.clear();
                    self.angle_pending = None;
                }
                Key::OpenBracket => {
                    if self.tool == Tool::Brush {
                        self.brush_radius = (self.brush_radius - 2.0).clamp(1.0, 64.0);
                    } else if self.tool == Tool::Repulsor {
                        self.repulsor_radius = (self.repulsor_radius - 3.0).clamp(4.0, 96.0);
                    } else {
                        self.step_active_series(-1);
                    }
                }
                Key::CloseBracket => {
                    if self.tool == Tool::Brush {
                        self.brush_radius = (self.brush_radius + 2.0).clamp(1.0, 64.0);
                    } else if self.tool == Tool::Repulsor {
                        self.repulsor_radius = (self.repulsor_radius + 3.0).clamp(4.0, 96.0);
                    } else {
                        self.step_active_series(1);
                    }
                }
                Key::Num0 => self.set_active_window(None),
                k => {
                    let preset = NUMBER_KEYS
                        .iter()
                        .position(|x| *x == k)
                        .and_then(|n| self.presets.hot_key(n))
                        .and_then(|e| e.window);
                    if let Some(w) = preset {
                        self.set_active_window(Some(w));
                    }
                }
            }
        }
    }

    // ----------------------------------------------------------------- UI

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let tr = crate::i18n::tr(self.lang);
        ui.horizontal(|ui| {
        if let Some(scan) = &self.scan {
                let done = scan.done.load(Ordering::Relaxed);
                let total = scan.total.load(Ordering::Relaxed);
                ui.spinner();
                if total == 0 {
                    ui.label(tr.refreshing_db);
                } else {
                    ui.add(
                        egui::ProgressBar::new(done as f32 / total as f32)
                            .desired_width(200.0)
                            .text(format!("{} {done} / {total} {}", tr.indexing_files, tr.files_word)),
                    );
                }
            } else if let Some(index) = &self.index {
                ui.label(format!(
                    "{} {} · {} {} · {} {} · {} {}",
                    index.studies.len(),
                    tr.studies,
                    index.image_count(),
                    tr.images,
                    index.files_skipped,
                    tr.other_files_skipped,
                    if self.gpu.is_some() { "GPU" } else { "CPU" },
                    tr.pipeline_word,
                ));
            }
            if let Some(msg) = &self.message {
                ui.separator();
                ui.colored_label(crate::ui::theme::warn_color(ui), msg);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let cog_resp = crate::ui::icons::small_tool_button(
                    ui,
                    crate::ui::icons::Icon::Gear,
                    self.show_settings_modal,
                );
                if cog_resp.on_hover_text(tr.settings_hover).clicked() {
                    self.show_settings_modal = !self.show_settings_modal;
                }
                ui.label(
                    egui::RichText::new(format!("v{}", crate::BUILD_VERSION))
                        .small()
                        .color(crate::ui::theme::dim_text(ui)),
                );
                match &self.update_status {
                    crate::updater::UpdateStatus::Available(info) => {
                        let lbl = crate::i18n::lf("Update to {v0}", "Actualizar a {v0}", &[("v0", &info.tag_name)]);
                        if ui
                            .small_button(
                                egui::RichText::new(lbl)
                                    .strong()
                                    .color(crate::ui::theme::ok_color(ui)),
                            )
                            .on_hover_text(crate::i18n::lf("Update {v0} available: click to install", "Hay una actualización ({v0}): clic para instalar", &[("v0", &info.tag_name)]))
                            .clicked()
                        {
                            self.show_update_modal = true;
                        }
                    }
                    crate::updater::UpdateStatus::Installed(tag) => {
                        let lbl = crate::i18n::lf("{tag} installed: restart", "{tag} instalada: reiniciar", &[("tag", &tag)]);
                        if ui
                            .small_button(
                                egui::RichText::new(lbl)
                                    .strong()
                                    .color(crate::ui::theme::ok_color(ui)),
                            )
                            .on_hover_text(crate::i18n::l("Update installed: click to restart SekhmetX", "Actualización instalada: clic para reiniciar SekhmetX"))
                            .clicked()
                        {
                            self.show_update_modal = true;
                        }
                    }
                    _ => {}
                }
                if self.previous_crash_pending {
                    let lbl = crate::i18n::l("Crash log", "Registro de fallo");
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(lbl).small().color(Color32::WHITE),
                            )
                            .fill(Color32::from_rgb(175, 65, 50)),
                        )
                        .clicked()
                    {
                        self.show_crash_modal = true;
                    }
                }
                if let Some(info) = self.cursor_info.as_ref().filter(|_| !self.show_database_view) {
                    ui.separator();
                    ui.monospace(info);
                }
            });
        });
    }


    // ------------------------------------------------------------ viewports


    /// Requests 3D MPR (`ortho = false`) or 3-pane Orthogonal MPR (`ortho = true`) on `vp_idx`.
    /// Normally 3D-capable series activate immediately (or as soon as decoding completes).
    /// Non-3D-capable series (too few slices or missing 3D geometry) prompt a Yes/No quality warning first.
    pub(crate) fn request_mpr_mode(&mut self, vp_idx: usize, ortho: bool) {
        let Some(key) = self.viewports[vp_idx].selected else {
            return;
        };
        let is_capable = self.series_at(key).is_some_and(|s| s.is_mpr_capable())
            && !self.volume_errors.contains_key(&key);
        let already_forced = self.forced_mpr_series.contains(&key);
        let has_vol = self.viewport_volume(vp_idx).is_some();

        if is_capable || already_forced || has_vol {
            if has_vol {
                self.active_viewport = vp_idx;
                if ortho {
                    if !self.ortho_mpr_active {
                        self.toggle_orthogonal_mpr();
                    }
                } else if let Some(p) = self.effective_mpr_plane(vp_idx) {
                    self.set_viewport_mpr_plane(vp_idx, p, true);
                }
            } else {
                self.pending_mpr_activate = Some((vp_idx, key, ortho));
            }
        } else {
            self.pending_force_mpr = Some(PendingForceMpr { vp_idx, key, ortho });
        }
    }

}

impl ViewerApp {
    /// Returns `(path, frame)` for the current slice in `vp_idx`.
    pub(crate) fn viewport_key_image_id(&self, vp_idx: usize) -> Option<(PathBuf, u32)> {
        let cur_slice = self.viewports.get(vp_idx)?.slice;
        let key = self.viewport_slice_key(vp_idx, cur_slice)?;
        let sref = self
            .index
            .as_ref()?
            .studies
            .get(key.study)?
            .series
            .get(key.series)?
            .slices
            .get(key.slice)?;
        Some((sref.path.clone(), sref.frame))
    }

    pub(crate) fn is_viewport_key_image(&self, vp_idx: usize) -> bool {
        self.viewport_key_image_id(vp_idx)
            .is_some_and(|id| self.key_images.contains(&id))
    }

    pub(crate) fn toggle_viewport_key_image(&mut self, vp_idx: usize) {
        let Some((path, frame)) = self.viewport_key_image_id(vp_idx) else {
            return;
        };
        let now_key = if self.key_images.contains(&(path.clone(), frame)) {
            self.key_images.remove(&(path.clone(), frame));
            false
        } else {
            self.key_images.insert((path.clone(), frame));
            true
        };
        if let Some(ref db) = self.db {
            let _ = db.set_key_image(&path, frame, now_key);
        }
        let stem = key_image_stem(&path, frame);
        let dir = key_image_dir();
        if now_key {
            // Keep the image as shown (measurements, colours, fusion), anonymized.
            if let Some(&rect) = self.viewport_rects.get(vp_idx)
                && rect.is_positive()
                && matches!(self.copy_shot, CopyShotState::Idle)
            {
                let label = self.viewport_series_label(vp_idx);
                let image_no = self.viewports[vp_idx].slice + 1;
                if let Some(slot) = self.viewport_callouts.get_mut(vp_idx) {
                    slot.clear();
                }
                self.shot_purpose = ShotPurpose::KeyImage { vp: vp_idx, stem, label, image_no };
                self.copy_shot = CopyShotState::Armed(rect);
            }
        } else {
            let _ = std::fs::remove_file(dir.join(format!("{stem}.png")));
            let _ = std::fs::remove_file(dir.join(format!("{stem}.txt")));
        }
        if self.key_images_only && !now_key && self.series_key_image_indices(vp_idx).is_empty() {
            self.key_images_only = false;
        }
        self.message = Some(if now_key { crate::i18n::l("★ Marked as Key Image", "★ Imagen marcada como clave").into() } else { crate::i18n::l("Key Image unmarked", "Imagen clave quitada").into() });
    }

    pub(crate) fn series_key_image_indices(&self, vp_idx: usize) -> Vec<usize> {
        let Some(se) = self.viewport_series(vp_idx) else {
            return Vec::new();
        };
        se.slices
            .iter()
            .enumerate()
            .filter(|(_, s)| self.key_images.contains(&(s.path.clone(), s.frame)))
            .map(|(i, _)| i)
            .collect()
    }

    pub(crate) fn study_key_image_count(&self, si: usize) -> usize {
        let Some(st) = self.study_at(si) else {
            return 0;
        };
        st.series
            .iter()
            .flat_map(|se| se.slices.iter())
            .filter(|s| self.key_images.contains(&(s.path.clone(), s.frame)))
            .count()
    }

    pub(crate) fn step_key_image(&mut self, vp_idx: usize, dir: isize) {
        let indices = self.series_key_image_indices(vp_idx);
        if indices.is_empty() {
            return;
        }
        let cur = self.viewports[vp_idx].slice;
        let next = if dir >= 0 {
            indices
                .iter()
                .copied()
                .find(|&i| i > cur)
                .unwrap_or(indices[0])
        } else {
            indices
                .iter()
                .rev()
                .copied()
                .find(|&i| i < cur)
                .unwrap_or(*indices.last().unwrap_or(&0))
        };
        self.set_viewport_slice(vp_idx, next as isize, true);
    }

    pub(crate) fn delete_selected_or_last_roi(&mut self, vp_idx: usize) {
        let target: Option<((PathBuf, u32), usize)> = if let Some((ref sp, sfr, idx)) =
            self.selected_roi
            && self
                .measures
                .get(&(sp.clone(), sfr))
                .is_some_and(|list| idx < list.len())
        {
            Some(((sp.clone(), sfr), idx))
        } else if let Some(k) = self.viewport_measure_key(vp_idx)
            && let Some(list) = self.measures.get(&k)
            && !list.is_empty()
        {
            Some((k, list.len() - 1))
        } else {
            None
        };

        let Some((k, idx)) = target else {
            return;
        };
        let mut after = self.measures.get(&k).cloned().unwrap_or_default();
        if idx >= after.len() {
            return;
        }
        after.remove(idx);
        if self.apply_roi_batch(vec![(k.clone(), after)]) {
            // Reindex or clear callout offsets for this slice so remaining callouts stay aligned.
            self.roi_callout_offsets.remove(&(k.0.clone(), k.1, idx));
            let shifted: Vec<(usize, Vec2)> = self
                .roi_callout_offsets
                .iter()
                .filter_map(|((p, fr, i), v)| {
                    if *p == k.0 && *fr == k.1 && *i > idx {
                        Some((*i, *v))
                    } else {
                        None
                    }
                })
                .collect();
            for (i, v) in shifted {
                self.roi_callout_offsets.remove(&(k.0.clone(), k.1, i));
                self.roi_callout_offsets.insert((k.0.clone(), k.1, i - 1), v);
            }
        }
    }

    pub(crate) fn effective_spacing_for_viewport(
        &self,
        vp_idx: usize,
        f: &Frame,
    ) -> Option<(f64, f64)> {
        self.viewports
            .get(vp_idx)
            .and_then(|v| v.selected)
            .and_then(|sel| self.series_spacing_override.get(&sel).copied())
            .or(f.spacing)
    }

    /// The keys a Surface Dial, ASUS Dial or ProArt DialPad is set to send
    /// (Ruthos `docs/dial.md`): Ctrl+Shift with ←/→ steps images, ↑/↓ widens
    /// or narrows the window, Page Up/Down raises or lowers the level. Whether
    /// one was handled.
    pub(crate) fn handle_dial_keys(&mut self, ctx: &egui::Context) -> bool {
        let (step, width, level) = ctx.input(|i| {
            if !(i.modifiers.command && i.modifiers.shift) {
                return (0, 0, 0);
            }
            let k = |a, b| i.key_pressed(b) as i32 - i.key_pressed(a) as i32;
            (k(Key::ArrowLeft, Key::ArrowRight), k(Key::ArrowDown, Key::ArrowUp), k(Key::PageDown, Key::PageUp))
        });
        if (step, width, level) == (0, 0, 0) {
            return false;
        }
        let vp = self.active_viewport;
        if step != 0 {
            self.step_viewport_slice(vp, step as isize);
        }
        if (width != 0 || level != 0)
            && let Some(f) = self.viewport_frame(vp).cloned()
        {
            let w = self.effective_window(vp, &f);
            let unit = (w.width * 0.05).max(1.0);
            self.viewports[vp].window = Some(Window::new(w.level + level as f32 * unit, (w.width + width as f32 * unit).max(1.0)));
        }
        true
    }

    /// Whether `vp_idx` shows an ultrasound loop: one multi-frame file.
    pub(crate) fn viewport_is_loop(&self, vp_idx: usize) -> bool {
        self.viewport_series(vp_idx).is_some_and(|se| {
            se.modality.eq_ignore_ascii_case("US")
                && se.slices.len() > 1
                && se.slices.iter().all(|sl| sl.path == se.slices[0].path)
        })
    }

    /// This computer's receiver, as a PACS must be told about it.
    pub(crate) fn pacs_listener(&self) -> crate::net::pacs_ops::Listener {
        crate::net::pacs_ops::Listener { port: self.scp_port.trim().parse().unwrap_or(11112), on: self.scp_stop.is_some() }
    }

    /// Handles a RIS deep link (`sekhmetx://`, `horos://`, `osirix://`) per IsiX `RISRequestRules`.
    pub(crate) fn handle_ris_link(&mut self, link: &crate::net::ris::RisLink) {
        use crate::net::ris::{SeriesIdentifiers, StudyIdentifiers, describe_request};
        let method = link.method.as_str();
        if method.eq_ignore_ascii_case("DisplayStudy") {
            let ids = StudyIdentifiers::from_params(&link.params);
            if ids.is_empty() {
                self.message = Some(crate::i18n::l("RIS link did not include a study identifier.", "El enlace RIS no incluyó ningún identificador de estudio.").to_string());
                return;
            }
            let found = self.index.as_ref().and_then(|idx| {
                idx.studies.iter().position(|st| {
                    ids.patient_id.as_deref().filter(|s| !s.is_empty()).is_none_or(|v| st.patient_id == v)
                        && ids.study_instance_uid.as_deref().filter(|s| !s.is_empty()).is_none_or(|v| st.uid == v)
                        && ids.accession_number.as_deref().filter(|s| !s.is_empty()).is_none_or(|v| st.accession == v)
                })
            });
            if let Some(si) = found {
                self.close_all_viewports_and_unload();
                if !self.apply_hanging_protocol_for_study(si, None) {
                    self.tile_study_series(si);
                }
                self.show_database_view = false;
            } else {
                if let Some(v) = ids.patient_id {
                    self.pacs_filter.patient_id = v;
                }
                if let Some(v) = ids.accession_number {
                    self.pacs_filter.accession_number = v;
                }
                self.show_pacs_modal = true;
                let desc = describe_request(Some(method), link.params.raw_map());
                self.pacs_status = Some(crate::i18n::lf(
                    "Study not in local library for RIS request: {req}",
                    "Estudio no encontrado en la biblioteca local para la solicitud RIS: {req}",
                    &[("req", &desc)],
                ));
            }
        } else if method.eq_ignore_ascii_case("DisplaySeries") {
            let ids = SeriesIdentifiers::from_params(&link.params);
            if ids.is_empty() {
                return;
            }
            let found = self.index.as_ref().and_then(|idx| {
                for (si, st) in idx.studies.iter().enumerate() {
                    if ids.patient_id.as_deref().filter(|s| !s.is_empty()).is_some_and(|v| st.patient_id != v) {
                        continue;
                    }
                    if let Some(sei) = st.series.iter().position(|se| {
                        ids.series_instance_uid.as_deref().filter(|s| !s.is_empty()).is_none_or(|v| se.uid == v)
                    }) {
                        return Some((si, sei));
                    }
                }
                None
            });
            if let Some((si, sei)) = found {
                self.close_all_viewports_and_unload();
                if !self.apply_hanging_protocol_for_study(si, Some(sei)) {
                    self.active_viewport = 0;
                    self.assign_series_to_viewport(0, Some((si, sei)));
                    self.populate_unassigned_viewports();
                }
                self.show_database_view = false;
            }
        }
    }

    /// Re-read albums, study comments, workflow statuses, protected studies, and hidden series from the library.
    pub(crate) fn reload_albums_and_comments(&mut self) {
        if let Some(db) = &self.db {
            self.albums = db.load_albums().unwrap_or_default();
            self.study_comments = db.load_comments().unwrap_or_default();
            self.study_statuses = db.load_study_statuses().unwrap_or_default();
            self.protected_studies = db.load_protected_studies().unwrap_or_default();
            self.hidden_series = db.load_hidden_series().unwrap_or_default();
            self.study_worklist = db.load_worklist().unwrap_or_default();
            self.study_pdfs = db.load_study_pdfs().unwrap_or_default();
        }
    }

    /// Prompts for a PDF file and attaches it to `study_uid` in the Library database.
    pub(crate) fn attach_pdf_to_study(&mut self, study_uid: &str) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("PDF", &["pdf"])
            .pick_file()
        else {
            return;
        };
        let label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Document.pdf")
            .to_string();
        if let Some(ref db) = self.db {
            match db.attach_study_pdf(study_uid, &path, &label) {
                Ok(id) => {
                    self.study_pdfs
                        .entry(study_uid.to_string())
                        .or_default()
                        .push(crate::db::AttachedPdf {
                            id,
                            study_uid: study_uid.to_string(),
                            path,
                            label: label.clone(),
                        });
                    self.message = Some(crate::i18n::lf(
                        "Attached PDF: {label}",
                        "PDF adjuntado: {label}",
                        &[("label", &label)],
                    ));
                }
                Err(e) => {
                    self.message = Some(format!("PDF attach failed: {e}"));
                }
            }
        }
    }

    /// Detaches an attached PDF row from `study_uid`.
    pub(crate) fn remove_attached_pdf(&mut self, study_uid: &str, pdf_id: i64) {
        if let Some(ref db) = self.db {
            let _ = db.remove_study_pdf(pdf_id);
        }
        if let Some(list) = self.study_pdfs.get_mut(study_uid) {
            list.retain(|p| p.id != pdf_id);
            if list.is_empty() {
                self.study_pdfs.remove(study_uid);
            }
        }
    }

    /// Opens an attached PDF file with the operating system's default viewer.
    pub(crate) fn open_external_pdf(&mut self, path: &std::path::Path) {
        if !path.exists() {
            self.message = Some(
                crate::i18n::l(
                    "Attached PDF file no longer exists on disk.",
                    "El archivo PDF adjunto ya no existe en el disco.",
                )
                .to_string(),
            );
            return;
        }
        #[cfg(target_os = "macos")]
        let res = std::process::Command::new("open").arg(path).spawn();
        #[cfg(target_os = "windows")]
        let res = std::process::Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(path)
            .spawn();
        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        let res = std::process::Command::new("xdg-open").arg(path).spawn();

        if let Err(e) = res {
            self.message = Some(format!("Could not open PDF: {e}"));
        }
    }

    pub(crate) fn apply_album_action(&mut self, action: AlbumAction) {
        if let Some(db) = &self.db {
            match &action {
                AlbumAction::Create(name, study) => {
                    if let Ok(id) = db.album_id(name.trim())
                        && let Some(uid) = study
                    {
                        let _ = db.set_in_album(id, uid, true);
                    }
                }
                AlbumAction::Delete(id) => {
                    let _ = db.delete_album(*id);
                    if self.browser_modality == format!("ALBUM:{id}") {
                        self.browser_modality = "ALL".into();
                    }
                }
                AlbumAction::Member(id, uid, member) => {
                    let _ = db.set_in_album(*id, uid, *member);
                }
                AlbumAction::EditComment(uid) => {
                    let text = self.study_comments.get(uid).cloned().unwrap_or_default();
                    self.comment_edit = Some((uid.clone(), text));
                }
                AlbumAction::EditSmart(id) => {
                    let found = id.and_then(|id| self.albums.iter().find(|a| a.id == id));
                    self.smart_album_edit = Some(match found {
                        Some(a) => (Some(a.id), a.name.clone(), a.rule.clone().unwrap_or_default()),
                        None => (None, String::new(), crate::smart_album::SmartRule::default()),
                    });
                }
            }
        }
        self.reload_albums_and_comments();
    }

    /// The window that makes or changes a smart album (Ruthos/Horos).
    pub(super) fn draw_smart_album_modal(&mut self, ctx: &egui::Context) {
        let Some((id, mut name, mut rule)) = self.smart_album_edit.take() else { return };
        let (mut save, mut keep) = (false, true);
        let modalities: Vec<String> = {
            let mut m: Vec<String> = self
                .index
                .as_ref()
                .map(|ix| ix.studies.iter().flat_map(|st| st.series.iter().map(|s| s.modality.trim().to_ascii_uppercase())).collect())
                .unwrap_or_default();
            m.retain(|x| !x.is_empty());
            m.sort();
            m.dedup();
            m
        };
        egui::Window::new(crate::i18n::l("Smart album", "Álbum inteligente"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(crate::i18n::l(
                    "Studies that match every condition are shown in it, as they arrive.",
                    "Muestra los estudios que cumplen todas las condiciones, a medida que llegan.",
                ));
                ui.add_space(6.0);
                egui::Grid::new("smart_album_grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.label(crate::i18n::l("Name", "Nombre"));
                    ui.add(egui::TextEdit::singleline(&mut name).desired_width(220.0));
                    ui.end_row();
                    ui.label(crate::i18n::l("Modality", "Modalidad"));
                    let any = crate::i18n::l("Any", "Cualquiera");
                    egui::ComboBox::from_id_salt("smart_album_mod")
                        .selected_text(if rule.modality.is_empty() { any.to_string() } else { rule.modality.clone() })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut rule.modality, String::new(), any);
                            let mut list = modalities.clone();
                            if !rule.modality.is_empty() && !list.contains(&rule.modality) {
                                list.push(rule.modality.clone());
                            }
                            for m in list {
                                ui.selectable_value(&mut rule.modality, m.clone(), m);
                            }
                        });
                    ui.end_row();
                    ui.label(crate::i18n::l("Contains", "Contiene"));
                    ui.add(
                        egui::TextEdit::singleline(&mut rule.text)
                            .desired_width(220.0)
                            .hint_text(crate::i18n::l("Name, ID, description or accession", "Nombre, ID, descripción o acceso")),
                    );
                    ui.end_row();
                    ui.label(crate::i18n::l("Study date", "Fecha del estudio"));
                    let label = |d: Option<u32>| match d {
                        None => crate::i18n::l("Any", "Cualquiera").to_string(),
                        Some(0) => crate::i18n::l("Today", "Hoy").to_string(),
                        Some(n) => crate::i18n::lf("Last {n} days", "Últimos {n} días", &[("n", &n.to_string())]),
                    };
                    egui::ComboBox::from_id_salt("smart_album_days").selected_text(label(rule.within_days)).show_ui(ui, |ui| {
                        for d in [None, Some(0), Some(7), Some(30), Some(365)] {
                            ui.selectable_value(&mut rule.within_days, d, label(d));
                        }
                    });
                    ui.end_row();
                    ui.label("");
                    ui.checkbox(&mut rule.has_comment, crate::i18n::l("Only studies with a comment", "Solo estudios con comentario"));
                    ui.end_row();
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ok = !name.trim().is_empty();
                    if ui.add_enabled(ok, egui::Button::new(crate::i18n::l("Save", "Guardar"))).clicked() {
                        save = true;
                        keep = false;
                    }
                    if ui.button(crate::i18n::l("Cancel", "Cancelar")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        keep = false;
                    }
                });
            });
        if save
            && let Some(db) = &self.db
        {
            match db.smart_album(id, name.trim(), &rule) {
                Ok(id) => {
                    self.reload_albums_and_comments();
                    self.browser_modality = format!("ALBUM:{id}");
                }
                Err(e) => {
                    self.message = Some(crate::i18n::lf("Could not save the album: {e}", "No se pudo guardar el álbum: {e}", &[("e", &e)]));
                }
            }
        }
        if keep {
            self.smart_album_edit = Some((id, name, rule));
        }
    }

    /// The window for a study's comment.
    pub(super) fn draw_comment_modal(&mut self, ctx: &egui::Context) {
        let Some((uid, mut text)) = self.comment_edit.take() else { return };
        let (mut save, mut keep) = (false, true);
        egui::Window::new(crate::i18n::l("Study comment", "Comentario del estudio"))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add(egui::TextEdit::multiline(&mut text).desired_width(320.0).desired_rows(4));
                ui.horizontal(|ui| {
                    if ui.button(crate::i18n::l("Save", "Guardar")).clicked() {
                        save = true;
                        keep = false;
                    }
                    if ui.button(crate::i18n::l("Cancel", "Cancelar")).clicked() {
                        keep = false;
                    }
                });
            });
        if save && let Some(db) = &self.db {
            let _ = db.set_comment(&uid, &text);
            self.study_comments = db.load_comments().unwrap_or_default();
        }
        if keep {
            self.comment_edit = Some((uid, text));
        }
    }

    /// The cine trim of the series in `vp_idx`, held to its current length.
    pub(crate) fn viewport_loop_trim(&self, vp_idx: usize) -> Option<crate::loop_trim::LoopTrim> {
        let se = self.viewport_series(vp_idx)?;
        self.loop_trims.get(&se.uid)?.within(se.slices.len() as u32)
    }

    /// Set the active series' trim start (`start`) or end at the current
    /// image; `None` clears it.
    pub(crate) fn set_loop_trim_here(&mut self, start: Option<bool>) {
        let vp = self.active_viewport;
        let Some(se) = self.viewport_series(vp) else { return };
        let (uid, n) = (se.uid.clone(), se.slices.len() as u32);
        let cur = self.viewports[vp].slice as u32;
        let old = self.viewport_loop_trim(vp);
        let trim = match start {
            None => None,
            Some(true) => crate::loop_trim::LoopTrim::new(cur, old.map_or(n.saturating_sub(1), |t| t.last), n),
            Some(false) => crate::loop_trim::LoopTrim::new(old.map_or(0, |t| t.first), cur, n),
        };
        match trim {
            Some(t) => {
                self.loop_trims.insert(uid.clone(), t);
            }
            None => {
                self.loop_trims.remove(&uid);
            }
        }
        if let Some(db) = &self.db {
            let _ = db.set_loop_trim(&uid, trim);
        }
    }

    /// What the viewport's measurements rest on: a hand calibration of its
    /// series, else the image's own basis (see `crate::scale_basis`).
    pub(crate) fn effective_scale_basis(&self, vp_idx: usize, f: &Frame) -> crate::scale_basis::ScaleBasis {
        let hand = self
            .viewports
            .get(vp_idx)
            .and_then(|v| v.selected)
            .is_some_and(|sel| self.series_spacing_override.contains_key(&sel));
        if hand { crate::scale_basis::ScaleBasis::Hand } else { f.scale_basis }
    }

    /// "CT Se 2 (Axial 2.5mm)" for the series shown in `vp_idx`.
    pub(crate) fn viewport_series_label(&self, vp_idx: usize) -> String {
        self.viewports
            .get(vp_idx)
            .and_then(|v| v.selected)
            .and_then(|sel| self.series_at(sel))
            .map(series_label)
            .unwrap_or_default()
    }

    /// Exports the active study's key images as a case report in a folder the user
    /// picks: each key image as shown when it was marked (measurements included,
    /// anonymized), or rendered from the file when no snapshot exists; `report.html`
    /// with the images, their series, image numbers and measurement values, and a
    /// findings box (opens in any browser, prints to PDF); and `case_summary.txt`.
    /// No patient name, ID or dates.
    pub(crate) fn export_key_images_png(&mut self) {
        let vp_idx = self.active_viewport;
        let Some((si, _)) = self.viewports[vp_idx].selected else {
            return;
        };
        let Some(st) = self.study_at(si) else {
            return;
        };
        let study_desc = st.description.clone();
        let mut entries: Vec<ReportEntry> = Vec::new();
        for se in &st.series {
            for (slice_idx, s) in se.slices.iter().enumerate() {
                if self.key_images.contains(&(s.path.clone(), s.frame)) {
                    entries.push(ReportEntry {
                        slice: s.clone(),
                        label: series_label(se),
                        image_no: slice_idx + 1,
                        measure_count: self.measures.get(&(s.path.clone(), s.frame)).map_or(0, Vec::len),
                    });
                }
            }
        }
        if entries.is_empty() {
            return;
        }
        let Some(dir) = rfd::FileDialog::new().pick_folder() else {
            return;
        };
        let es = self.lang == crate::i18n::Lang::Es;
        let vp = &self.viewports[vp_idx];
        let snap_dir = key_image_dir();
        let mut cards = Vec::new();
        let mut summary = String::from(crate::i18n::l("SekhmetX — Anonymized key images summary\n", "SekhmetX — Resumen anonimizado de imágenes clave\n"));
        summary.push_str("========================================\n\n");
        for (i, e) in entries.iter().enumerate() {
            let file = format!("key_{:02}.png", i + 1);
            let stem = key_image_stem(&e.slice.path, e.slice.frame);
            let snap = snap_dir.join(format!("{stem}.png"));
            // From the snapshot taken when it was marked: label, image number, then
            // the measurement texts shown.
            let meta: Vec<String> = std::fs::read_to_string(snap_dir.join(format!("{stem}.txt")))
                .map(|t| t.lines().map(str::to_string).collect())
                .unwrap_or_default();
            let wrote = if snap.exists() {
                std::fs::copy(&snap, dir.join(&file)).is_ok()
            } else {
                crate::frame::load_frame(&e.slice.path, e.slice.frame)
                    .ok()
                    .and_then(|f| {
                        let w = match vp.window {
                            Some(req) => f.requested(req).unwrap_or(f.full_window),
                            None => f.default_window(),
                        };
                        crate::export::export_frame_png(
                            &f,
                            w,
                            vp.effective_invert(),
                            &vp.clut_name,
                            vp.convolution_idx,
                            &dir.join(&file),
                        )
                        .ok()
                    })
                    .is_some()
            };
            let measurements: Vec<String> = meta.iter().skip(2).cloned().collect();
            summary.push_str(&format!(
                "{} #{:02} | {} | {} {}\n",
                crate::i18n::l("Key image", "Imagen clave"),
                i + 1,
                e.label,
                crate::i18n::l("Image", "Imagen"),
                e.image_no
            ));
            for m in &measurements {
                summary.push_str(&format!("  {m}\n"));
            }
            if measurements.is_empty() && e.measure_count > 0 {
                summary.push_str(&format!(
                    "  {}: {}\n",
                    crate::i18n::l("Measurements", "Mediciones"),
                    e.measure_count
                ));
            }
            cards.push(ReportCard {
                file: wrote.then_some(file),
                label: e.label.clone(),
                image_no: e.image_no,
                measurements,
                measure_count: e.measure_count,
            });
        }
        let html = report_html(&study_desc, &cards, es, &self.report_template);
        let ok = std::fs::write(dir.join("report.html"), html).is_ok()
            && std::fs::write(dir.join("case_summary.txt"), summary).is_ok();
        let count = cards.len();
        self.message = Some(match (es, ok) {
            (true, true) => format!("Informe exportado: {count} imágenes clave (report.html)"),
            (false, true) => format!("Report exported: {count} key images (report.html)"),
            (true, false) => "No se pudo escribir el informe en esa carpeta".into(),
            (false, false) => "Could not write the report to that folder".into(),
        });
    }

    /// Arm an anonymized HD screenshot of the currently active viewport for clipboard copy.
    pub(crate) fn request_copy_active_viewport(&mut self, ctx: &egui::Context) {
        let Some(&rect) = self.viewport_rects.get(self.active_viewport) else {
            return;
        };
        if !rect.is_positive() {
            return;
        }
        self.shot_purpose = ShotPurpose::Clipboard;
        self.copy_shot = CopyShotState::Armed(rect);
        ctx.request_repaint();
    }

    /// Drive the 2-frame anonymized clipboard screenshot capture and copy cropped RGBA to clipboard.
    fn process_copy_screenshot(&mut self, ctx: &egui::Context) {
        if let Ok(image) = self.copy_shot_rx.try_recv()
            && let CopyShotState::WaitingForImage(rect) = self.copy_shot
        {
            self.copy_shot = CopyShotState::Idle;
            self.copy_anonymize_frame = false;
            let ppp = ctx.pixels_per_point();
            let iw = image.width();
            let ih = image.height();
            if iw > 0 && ih > 0 {
                let x0 = ((rect.min.x * ppp).round() as isize).clamp(0, iw as isize) as usize;
                let y0 = ((rect.min.y * ppp).round() as isize).clamp(0, ih as isize) as usize;
                let x1 = ((rect.max.x * ppp).round() as isize).clamp(0, iw as isize) as usize;
                let y1 = ((rect.max.y * ppp).round() as isize).clamp(0, ih as isize) as usize;
                let cw = x1.saturating_sub(x0);
                let ch = y1.saturating_sub(y0);
                if cw > 0 && ch > 0 {
                    let mut bytes = Vec::with_capacity(cw * ch * 4);
                    for y in y0..y1 {
                        let row_start = y * iw + x0;
                        for px in &image.pixels[row_start..row_start + cw] {
                            bytes.extend_from_slice(&px.to_array());
                        }
                    }
                    if let ShotPurpose::KeyImage { vp, stem, label, image_no } =
                        std::mem::replace(&mut self.shot_purpose, ShotPurpose::Clipboard)
                    {
                        let dir = key_image_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = image::save_buffer(
                            dir.join(format!("{stem}.png")),
                            &bytes,
                            cw as u32,
                            ch as u32,
                            image::ColorType::Rgba8,
                        );
                        let mut meta = format!("{label}\n{image_no}\n");
                        for line in self.viewport_callouts.get(vp).map(Vec::as_slice).unwrap_or(&[]) {
                            meta.push_str(line);
                            meta.push('\n');
                        }
                        let _ = std::fs::write(dir.join(format!("{stem}.txt")), meta);
                        return;
                    }
                    match arboard::Clipboard::new().and_then(|mut cb| {
                        cb.set_image(arboard::ImageData {
                            width: cw,
                            height: ch,
                            bytes: std::borrow::Cow::Owned(bytes),
                        })
                    }) {
                        Ok(()) => {
                            self.message = Some(crate::i18n::lf("Copied anonymized HD image ({cw}×{ch})", "Imagen HD anonimizada copiada ({cw}×{ch})", &[("cw", &cw), ("ch", &ch)]));
                        }
                        Err(err) => {
                            self.message = Some(format!("Clipboard error: {err}"));
                        }
                    }
                }
            }
        }
        if let CopyShotState::Armed(rect) = self.copy_shot {
            self.copy_anonymize_frame = true;
            self.copy_shot = CopyShotState::WaitingForImage(rect);
            let tx = self.copy_shot_tx.clone();
            let ctx_clone = ctx.clone();
            ctx.request_screenshot(move |image| {
                let _ = tx.send(image);
                ctx_clone.request_repaint();
            });
        }
    }

    /// Releases all cached frames, 3D volumes, and registrations that are no longer
    /// referenced by any currently visible viewport (0..tiling.cell_count()) or its fusion overlay.
    pub(crate) fn prune_unreferenced_memory(&mut self) {
        let cell_count = self.tiling.cell_count();
        let mut keep: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
        for vp in self.viewports.iter().take(cell_count) {
            if let Some(sel) = vp.selected {
                keep.insert(sel);
                if let Some(idx) = &self.index
                    && let Some(st) = idx.studies.get(sel.0)
                {
                    for grp in &st.mpr_groups {
                        if grp.series_indices.contains(&sel.1) {
                            for &ri in &grp.series_indices {
                                keep.insert((sel.0, ri));
                            }
                        }
                    }
                }
            }
            if vp.fusion.enabled
                && let Some(fsel) = vp.fusion.series
            {
                keep.insert(fsel);
            }
        }
        self.cache.retain(|k, _| keep.contains(&(k.study, k.series)));
        self.failed.retain(|k, _| keep.contains(&(k.study, k.series)));
        self.volumes.retain(|k, _| keep.contains(k));
        self.volume_errors.retain(|k, _| keep.contains(k));
        self.registrations
            .retain(|(a, b), _| keep.contains(a) && keep.contains(b));
        self.registrations_in_flight
            .retain(|(a, b)| keep.contains(a) && keep.contains(b));
        self.locked_pairs
            .retain(|(a, b)| keep.contains(a) && keep.contains(b));
    }

    /// Completely closes every viewport and unloads all study frames, volumes, textures,
    /// link states, and pending background decode jobs from memory.
    pub(crate) fn close_all_viewports_and_unload(&mut self) {
        self.loader.reset();
        self.scan_gen = self.scan_gen.wrapping_add(1);
        self.tiling = ViewportTiling::default();
        self.active_viewport = 0;
        self.maximized_viewport = None;
        self.key_images_only = false;
        self.show_calibrate_modal = false;
        self.selected_roi = None;
        self.dragging_roi_handle = None;
        self.dragging_roi_body = None;
        self.drawing.clear();
        self.drawing_lps.clear();
        self.tool = Tool::Scroll;
        self.spine_stamp.active = false;
        self.angle_pending = None;
        self.cobb_pending = None;
        self.arrow_edit_target = None;
        self.show_roi_histogram = false;
        self.playing = false;
        self.cpr = None;
        self.sculpt_mode = None;
        self.sculpt_lasso.clear();
        self.link_zoom = false;
        self.link_wl = false;
        self.link_cut = false;
        self.link_master = None;
        self.pending_zoom_match = None;
        self.pending_relock = None;
        self.ortho_mpr_active = false;
        self.ortho_crosshair_lps = None;
        self.ortho_saved_tiling = None;
        self.crosshair_drag = None;
        self.crosshair_tilt_drag = None;
        self.pending_mpr_activate = None;
        self.pending_plane_switch = None;
        self.pending_force_mpr = None;
        self.show_metadata_inspector = false;
        self.metadata_cache = None;
        self.show_vr_tf_editor = false;
        self.vr_histogram_cache = None;
        self.anatomy_overlay = None;
        self.anatomy_slice_tex.clear();
        self.show_slides_modal = false;
        for vp in &mut self.viewports {
            vp.reset_series_state(None);
            vp.link_group = 0;
        }
        self.cache.clear();
        self.volumes.clear();
        self.volume_errors.clear();
        self.failed.clear();
        self.registrations.clear();
        self.registrations_in_flight.clear();
        self.locked_pairs.clear();
    }

    /// Return to the full Database Library view and completely close/unload the active study.
    pub(crate) fn return_to_library(&mut self) {
        self.show_database_view = true;
        self.message = None;
        self.close_all_viewports_and_unload();
    }

    pub(crate) fn persist_markups_3d(&self) {
        if let Some(ref db) = self.db
            && let Ok(json) = serde_json::to_string(&self.markups_3d)
        {
            let _ = db.set_setting("markups_3d_json", &json);
        }
    }

    /// Drops a persistent 3D Markup at the hovered pixel (or last Point ROI / image center) of `vp_idx`.
    pub(crate) fn add_3d_landmark_at_viewport(&mut self, vp_idx: usize) {
        let Some((si, _)) = self.viewports.get(vp_idx).and_then(|v| v.selected) else {
            return;
        };
        let Some(study_uid) = self.study_at(si).map(|s| s.uid.clone()) else {
            return;
        };
        let Some(frame) = self.viewport_frame(vp_idx).cloned() else {
            return;
        };
        let px = self
            .hover_px
            .unwrap_or_else(|| pos2(frame.width as f32 * 0.5, frame.height as f32 * 0.5));
        let Some(lps) = frame.patient_coords_at(px.x as f64, px.y as f64) else {
            self.message = Some(
                crate::i18n::l("This image has no 3D patient coordinates to place a 3D landmark.", "Esta imagen no tiene coordenadas 3D del paciente para colocar un marcador 3D.")
                .into(),
            );
            return;
        };
        let study_count = self
            .markups_3d
            .iter()
            .filter(|m| m.study_uid == study_uid)
            .count();
        let label = if self.new_markup_label.trim().is_empty() {
            format!("L{}", study_count + 1)
        } else {
            self.new_markup_label.trim().to_string()
        };
        let color = crate::imaging::totalseg::palette_color((study_count + 1) as u16);
        self.markups_3d.push(Markup3D {
            study_uid,
            label: label.clone(),
            lps,
            color,
        });
        self.persist_markups_3d();
        self.message = Some(crate::i18n::lf("Added 3D Landmark '{label}' at ({v0}, {v1}, {v2}) mm", "Marcador 3D '{label}' añadido en ({v0}, {v1}, {v2}) mm", &[("label", &label), ("v0", &format!("{:.1}", lps[0])), ("v1", &format!("{:.1}", lps[1])), ("v2", &format!("{:.1}", lps[2]))]));
    }

    /// Tiles all multi-frame / dynamic runs in the active study into a grid (2×2 / 3×3 / 4×4)
    /// and starts simultaneous playback (Cath-Lab Runs Grid Overview / Echo multi-loop view).
    pub(crate) fn open_cine_runs_grid(&mut self) {
        let Some((si, _)) = self.active_cell().selected else {
            return;
        };
        let Some(study) = self.study_at(si) else {
            return;
        };
        let runs: Vec<usize> = study
            .series
            .iter()
            .enumerate()
            .filter(|(_, s)| s.slices.len() > 1)
            .map(|(ri, _)| ri)
            .collect();
        if runs.is_empty() {
            self.message = Some(
                crate::i18n::l(
                    "No multi-frame runs found in this study.",
                    "No se encontraron series dinámicas en este estudio.",
                )
                .into(),
            );
            return;
        }
        let n = runs.len().min(16);
        let (rows, cols) = if n <= 1 {
            (1, 1)
        } else if n <= 2 {
            (1, 2)
        } else if n <= 4 {
            (2, 2)
        } else if n <= 6 {
            (2, 3)
        } else if n <= 9 {
            (3, 3)
        } else {
            (4, 4)
        };
        self.set_tiling(ViewportTiling { rows, columns: cols });
        for (vp_idx, &ri) in runs.iter().take(rows * cols).enumerate() {
            if vp_idx < self.viewports.len() {
                self.assign_series_to_viewport(vp_idx, Some((si, ri)));
            }
        }
        self.playing = true;
        self.message = Some(crate::i18n::lf(
            "Runs Grid Overview: playing {n} series in {r}×{c} layout.",
            "Vista de corridas: reproduciendo {n} series en cuadrícula {r}×{c}.",
            &[("n", &n), ("r", &rows), ("c", &cols)],
        ));
    }

    /// Drops the next sequential Spine / Rib Auto-Stamp 3D landmark at pixel `px` on `frame`.
    pub(crate) fn stamp_spine_landmark_at(&mut self, vp_idx: usize, frame: &Frame, px: Pos2) {
        let Some((si, _)) = self.viewports.get(vp_idx).and_then(|v| v.selected) else {
            return;
        };
        let Some(study_uid) = self.study_at(si).map(|s| s.uid.clone()) else {
            return;
        };
        let Some(lps) = frame.patient_coords_at(px.x as f64, px.y as f64) else {
            self.message = Some(
                crate::i18n::l(
                    "This image has no 3D patient coordinates to place a 3D landmark.",
                    "Esta imagen no tiene coordenadas 3D del paciente para colocar un marcador 3D.",
                )
                .into(),
            );
            return;
        };
        let Some((label, color)) = self.spine_stamp.take_next() else {
            self.spine_stamp.active = false;
            return;
        };
        self.markups_3d.push(Markup3D {
            study_uid,
            label: label.to_string(),
            lps,
            color,
        });
        self.persist_markups_3d();
        if self.spine_stamp.peek_label().is_none() {
            self.message = Some(crate::i18n::lf(
                "Stamped '{label}' — sequence complete.",
                "Sellado '{label}' — secuencia completa.",
                &[("label", &label)],
            ));
        } else {
            self.message = Some(crate::i18n::lf(
                "Stamped '{label}' at ({v0}, {v1}, {v2}) mm",
                "Sellado '{label}' en ({v0}, {v1}, {v2}) mm",
                &[
                    ("label", &label),
                    ("v0", &format!("{:.1}", lps[0])),
                    ("v1", &format!("{:.1}", lps[1])),
                    ("v2", &format!("{:.1}", lps[2])),
                ],
            ));
        }
    }

    /// Removes the last stamped level for the active study and steps the auto-stamp counter back.
    pub(crate) fn undo_last_spine_stamp(&mut self) {
        if self.spine_stamp.next_index == 0 {
            return;
        }
        self.spine_stamp.step_back();
        if let Some(lbl) = self.spine_stamp.peek_label()
            && let Some((si, _)) = self.viewports.get(self.active_viewport).and_then(|v| v.selected)
            && let Some(suid) = self.study_at(si).map(|s| s.uid.clone())
            && let Some(pos) = self
                .markups_3d
                .iter()
                .rposition(|m| m.study_uid == suid && m.label == lbl)
        {
            self.markups_3d.remove(pos);
            self.persist_markups_3d();
        }
    }

    /// Scrolls all open 2D and MPR viewports straight to the given 3D patient LPS point.
    pub(crate) fn jump_to_3d_landmark(&mut self, lps: [f64; 3]) {
        if self.ortho_mpr_active {
            self.ortho_crosshair_lps = Some(lps);
        }
        let n_vp = self.tiling.cell_count().min(self.viewports.len());
        for vp_idx in 0..n_vp {
            if self.viewports[vp_idx].vr_enabled {
                continue;
            }
            if self.viewports[vp_idx].mpr_enabled
                && let Some(ref mut plane) = self.viewports[vp_idx].mpr_plane
            {
                let rel = sub3(lps, plane.center_lps);
                plane.offset_mm = dot3(rel, plane.normal);
                self.viewports[vp_idx].mpr_cached = None;
                continue;
            }
            if let Some(series) = self.viewport_series(vp_idx) {
                let best_idx = series
                    .slices
                    .iter()
                    .enumerate()
                    .filter_map(|(i, sl)| {
                        let p = sl.position?;
                        let d2 = (p[0] - lps[0]).powi(2)
                            + (p[1] - lps[1]).powi(2)
                            + (p[2] - lps[2]).powi(2);
                        Some((i, d2))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i);
                if let Some(idx) = best_idx {
                    self.set_viewport_slice(vp_idx, idx as isize, false);
                }
            }
        }
    }

    /// Runs 3D seeded lesion volumetry (3D Slicer *Grow from Seeds* style) seeded at the
    /// last Point/Arrow ROI placed on the active slice (or active 3D Landmark), loading the
    /// resulting 3D lesion mask into Study Mode with exact `cm³` volume & HU stats.
    pub(crate) fn grow_3d_lesion_at_active_point(&mut self) {
        let vp_idx = self.active_viewport;
        let Some(sel) = self.viewports[vp_idx].selected else {
            return;
        };
        let Some(vol) = self.viewport_volume(vp_idx).cloned() else {
            self.grow3d_last_summary = Some(
                crate::i18n::l("Active series does not have a 3D volume loaded yet.", "Esta serie no tiene volumen 3D cargado todavía.")
                .into(),
            );
            return;
        };
        let seed_vox: Option<[usize; 3]> = self
            .viewport_measure_key(vp_idx)
            .and_then(|k| {
                self.measures.get(&k).and_then(|list| {
                    list.iter().rev().find_map(|m| match m {
                        Measure::Point(p) | Measure::Arrow { tip: p, .. } => Some(*p),
                        _ => None,
                    })
                })
            })
            .and_then(|pt| {
                let frame = self.viewport_frame(vp_idx)?;
                if let Some(lps) = frame.patient_coords_at(pt.x as f64, pt.y as f64) {
                    let v = vol.lps_to_voxel(lps);
                    Some([
                        v[0].round().clamp(0.0, vol.width.saturating_sub(1) as f64) as usize,
                        v[1].round().clamp(0.0, vol.height.saturating_sub(1) as f64) as usize,
                        v[2].round().clamp(0.0, vol.depth.saturating_sub(1) as f64) as usize,
                    ])
                } else {
                    Some([
                        (pt.x.floor() as isize).clamp(0, vol.width as isize - 1) as usize,
                        (pt.y.floor() as isize).clamp(0, vol.height as isize - 1) as usize,
                        self.viewports[vp_idx].slice.min(vol.depth.saturating_sub(1)),
                    ])
                }
            });
        let Some(seed) = seed_vox else {
            self.grow3d_last_summary = Some(
                crate::i18n::l("Place a Point (T) or Arrow (Y) ROI inside the lesion first, then click Grow.", "Coloque primero un Punto (T) o Flecha (Y) dentro de la lesión y vuelva a pulsar Crecer.")
                .into(),
            );
            return;
        };
        match crate::imaging::grow_seeds::grow_3d_lesion_from_seed(
            &vol,
            sel,
            seed,
            self.grow3d_tolerance,
            self.grow3d_radius_mm,
            &self.grow3d_name,
        ) {
            Some(res) => {
                let summary = crate::i18n::lf("Vol: {v0} cm³  ·  Mean: {v1} HU ({v2}..{v3})  ·  {v4} × {v5} × {v6} mm", "Vol: {v0} cm³  ·  Media: {v1} HU ({v2}..{v3})  ·  {v4} × {v5} × {v6} mm", &[("v0", &format!("{:.2}", res.volume_cm3)), ("v1", &format!("{:.1}", res.mean_hu)), ("v2", &format!("{:.0}", res.min_hu)), ("v3", &format!("{:.0}", res.max_hu)), ("v4", &format!("{:.1}", res.bbox_mm[0])), ("v5", &format!("{:.1}", res.bbox_mm[1])), ("v6", &format!("{:.1}", res.bbox_mm[2]))]);
                self.anatomy_overlay = Some(res.overlay);
                self.anatomy_visible = true;
                self.anatomy_rev = self.anatomy_rev.wrapping_add(1);
                self.anatomy_slice_tex.clear();
                self.grow3d_last_summary = Some(summary.clone());
                self.message = Some(summary);
            }
            None => {
                self.grow3d_last_summary = Some(
                    crate::i18n::l("Could not segment lesion at the selected point.", "No se pudo segmentar la lesión en el punto seleccionado.")
                    .into(),
                );
            }
        }
    }
}

impl eframe::App for ViewerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        crate::gpu_start::first_frame_drawn();
        let ctx = ui.ctx().clone();
        if self.last_layout_save_at.elapsed() >= std::time::Duration::from_millis(1500) {
            let (outer_pos, inner_sz, maximized) = ctx.input(|i| {
                let vp = i.viewport();
                (
                    vp.outer_rect.map(|r| [r.min.x.round(), r.min.y.round()]),
                    vp.inner_rect
                        .map(|r| [r.width().round(), r.height().round()]),
                    vp.maximized.unwrap_or(false),
                )
            });
            if let Some(size) = inner_sz
                && size[0] >= 800.0
                && size[1] >= 500.0
            {
                let cur = crate::settings::WindowLayout {
                    pos: outer_pos,
                    size,
                    maximized,
                    tiling_rows: self.tiling.rows,
                    tiling_cols: self.tiling.columns,
                };
                if self.last_saved_window_layout.as_ref() != Some(&cur) {
                    if let Some(ref db) = self.db {
                        crate::settings::AppSettings::new(db).set_window_layout(&cur);
                    }
                    self.last_saved_window_layout = Some(cur);
                    self.last_layout_save_at = Instant::now();
                }
            }
        }
        let (cmd_held, pointer_down) =
            ctx.input(|i| (i.modifiers.command || i.modifiers.ctrl, i.pointer.any_down()));
        self.solo_adjust = cmd_held;
        // A viewport moved alone with Ctrl/Cmd: keep it linked at its new offset.
        if !cmd_held
            && !pointer_down
            && let Some(vp) = self.pending_relock.take()
            && self.link_cut
            && self.tiling.cell_count() > 1
            && vp < self.tiling.cell_count()
        {
            let prev_active = self.active_viewport;
            self.active_viewport = vp;
            self.lock_current_3d_alignment();
            self.active_viewport = prev_active;
        }
        self.process_copy_screenshot(&ctx);
        self.poll_background(&ctx);
        self.handle_dropped_files(&ctx);
        self.handle_keys(&ctx);
        if matches!(self.copy_shot, CopyShotState::Armed(_)) {
            ctx.request_repaint();
        }

        crate::ui::theme::sync_native_titlebar(&ctx);
        let chrome = crate::ui::theme::chrome_fill(&ctx);
        let divider = crate::ui::theme::hairline(ui);
        let tb_resp = egui::Panel::top("toolbar")
            .frame(
                egui::Frame::new()
                    .fill(chrome)
                    .stroke(Stroke::NONE)
                    .inner_margin(egui::Margin::symmetric(8, 4)),
            )
            .show(ui, |ui| self.toolbar(ui));
        let tb_r = tb_resp.response.rect;
        ui.painter().hline(tb_r.x_range(), tb_r.max.y, Stroke::new(1.0, divider));
        let sb_resp = egui::Panel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(chrome)
                    .stroke(Stroke::NONE)
                    .inner_margin(egui::Margin::symmetric(8, 3)),
            )
            .show(ui, |ui| self.status_bar(ui));
        let sb_r = sb_resp.response.rect;
        ui.painter().hline(sb_r.x_range(), sb_r.min.y, Stroke::new(1.0, divider));
        if self.show_database_view {
            egui::CentralPanel::default().show(ui, |ui| self.database_view(ui));
        } else {
            if self.show_browser {
                if self.sidebar_compact {
                    egui::Panel::left("browser_compact")
                        .resizable(false)
                        .exact_size(96.0)
                        .show(ui, |ui| self.browser(ui));
                } else {
                    egui::Panel::left("browser")
                        .resizable(true)
                        .default_size(290.0)
                        .min_size(220.0)
                        .show(ui, |ui| self.browser(ui));
                }
            }
            if self.show_metadata_inspector {
                egui::Panel::right("metadata_inspector")
                    .resizable(true)
                    .default_size(430.0)
                    .min_size(300.0)
                    .show(ui, |ui| self.metadata_inspector_panel(ui));
            }
            egui::CentralPanel::no_frame().show(ui, |ui| self.viewport_grid(ui));
            self.finish_pending_zoom_match(&ctx);
        }
        self.draw_force_mpr_modal(&ctx);
        self.draw_update_modal(&ctx);
        self.draw_settings_modal(&ctx);
        self.draw_pacs_modal(&ctx);
        self.draw_slides_export_modal(&ctx);
        self.draw_report_editor(&ctx);
        self.draw_film_composer(&ctx);
        self.draw_totalseg_modal(&ctx);
        self.draw_markups_modal(&ctx);
        self.draw_quickstart_modal(&ctx);
        if let Some(ref rx) = self.open_url_rx {
            if let Ok(res) = rx.try_recv() {
                self.open_url_busy = false;
                self.open_url_rx = None;
                match res {
                    Ok(path) => {
                        self.open_url_status = None;
                        self.show_open_url_modal = false;
                        self.start_scan(vec![path]);
                    }
                    Err(e) => {
                        self.open_url_status = Some(e);
                    }
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        if let Some(ref rx) = self.compress_rx {
            if let Ok((label, report)) = rx.try_recv() {
                self.compress_rx = None;
                self.compress_busy = false;
                self.compress_report_modal = Some((label, report));
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
        self.draw_compress_report_modal(&ctx);
        self.draw_open_url_modal(&ctx);
        self.draw_guided_modal(&ctx);
        self.draw_rename_zip_modal(&ctx);
        self.draw_cpr_window(&ctx);
        self.draw_calibrate_modal(&ctx);
        self.draw_photo_modal(&ctx);
        self.draw_comment_modal(&ctx);
        self.draw_smart_album_modal(&ctx);
        self.draw_routing_editor(&ctx);
        self.poll_routing(&ctx);
        self.poll_auto_queries(&ctx);
        self.draw_anon_review(&ctx);
        self.draw_teaching_modal(&ctx);
        self.draw_remove_study_modal(&ctx);
        self.draw_clear_library_modal(&ctx);
        self.draw_arrow_edit_modal(&ctx);
        self.draw_roi_histogram_modal(&ctx);
        self.draw_vr_tf_editor(&ctx);
        self.draw_crash_modal(&ctx);
        self.draw_first_run_notice_modal(&ctx);

        if self.show_detached_library {
            let mut keep_open = true;
            let sys_theme = self.theme_mode.system_theme();
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of("sekhmetx_detached_library"),
                egui::ViewportBuilder::default()
                    .with_title(crate::i18n::l("SekhmetX — Library (Multi-Monitor)", "SekhmetX — Biblioteca (Multi-Monitor)"))
                    .with_inner_size([1080.0, 680.0]),
                |vp_ui, _class| {
                    vp_ui.ctx().send_viewport_cmd(egui::ViewportCommand::SetTheme(sys_theme));
                    if vp_ui.ctx().input(|i| i.viewport().close_requested()) {
                        keep_open = false;
                    }
                    egui::CentralPanel::default().show(vp_ui, |ui| {
                        self.database_view(ui);
                    });
                },
            );
            self.show_detached_library = keep_open;
        }
    }
}

impl Drop for ViewerApp {
    fn drop(&mut self) {
        self.save_active_study_session();
        dicom_index::cleanup_zip_cache();
        crate::crash_log::cleanup_on_clean_exit(self.previous_crash_pending);
    }
}

#[cfg(test)]
mod measure_tests {
    use super::Measure;
    use eframe::egui::pos2;

    #[test]
    fn collapsed_shapes_are_degenerate_and_normal_ones_are_not() {
        assert!(Measure::Oval(pos2(10.0, 10.0), pos2(10.4, 30.0)).is_degenerate());
        assert!(Measure::Rect(pos2(5.0, 5.0), pos2(5.0, 5.0)).is_degenerate());
        assert!(!Measure::Oval(pos2(10.0, 10.0), pos2(20.0, 30.0)).is_degenerate());
        assert!(Measure::Length(pos2(1.0, 1.0), pos2(1.5, 1.0)).is_degenerate());
        assert!(!Measure::Length(pos2(1.0, 1.0), pos2(9.0, 1.0)).is_degenerate());
        // Three points on one line enclose nothing.
        assert!(Measure::Polygon(vec![pos2(0.0, 0.0), pos2(5.0, 0.0), pos2(10.0, 0.0)]).is_degenerate());
        assert!(!Measure::Polygon(vec![pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(0.0, 10.0)]).is_degenerate());
        assert!(!Measure::Point(pos2(3.0, 3.0)).is_degenerate());
    }
}

/// "CT Se 2 (Axial 2.5mm)".
fn series_label(se: &Series) -> String {
    if se.description.is_empty() {
        format!("{} Se {}", se.modality, se.number)
    } else {
        format!("{} Se {} ({})", se.modality, se.number, se.description)
    }
}

/// Where key-image snapshots are kept (in the app's data folder).
fn key_image_dir() -> PathBuf {
    crate::crash_log::app_data_dir().join("key_images")
}

/// A file name for a key image's snapshot, from its file and frame (no patient data).
fn key_image_stem(path: &std::path::Path, frame: u32) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    frame.hash(&mut h);
    format!("{:016x}", h.finish())
}

struct ReportEntry {
    slice: SliceRef,
    label: String,
    image_no: usize,
    measure_count: usize,
}

/// One key image in the report.
pub(crate) struct ReportCard {
    /// Image file beside `report.html`, if it could be written.
    pub(crate) file: Option<String>,
    pub(crate) label: String,
    pub(crate) image_no: usize,
    pub(crate) measurements: Vec<String>,
    pub(crate) measure_count: usize,
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The case report page: the key images with their series, image numbers and
/// measurement values, a findings box to type into, and a print button. No patient
/// name, ID or dates.
pub(crate) fn report_html(study_desc: &str, cards: &[ReportCard], es: bool, template: &str) -> String {
    let t = |en: &'static str, sp: &'static str| if es { sp } else { en };
    let mut h = String::new();
    h.push_str("<!doctype html>\n<html lang=\"");
    h.push_str(crate::i18n::l("en", "es"));
    h.push_str("\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>");
    h.push_str(t("Key images report", "Informe de imágenes clave"));
    h.push_str("</title>\n<style>\n\
:root{color-scheme:light;--ink:#1d2330;--dim:#5b6475;--line:#d9dde5;--accent:#2f6fd6}\n\
body{margin:0;background:#f4f5f8;color:var(--ink);font:15px/1.5 system-ui,-apple-system,Segoe UI,Roboto,sans-serif}\n\
main{max-width:980px;margin:0 auto;padding:28px 16px 48px}\n\
h1{font-size:22px;margin:0 0 4px}.sub{color:var(--dim);margin:0 0 20px}\n\
.card{background:#fff;border:1px solid var(--line);border-radius:10px;padding:14px;margin:0 0 18px;break-inside:avoid}\n\
.card img{display:block;max-width:100%;height:auto;border-radius:6px;background:#000;margin:0 auto}\n\
.meta{font-weight:600;margin:10px 0 4px}.meta span{color:var(--dim);font-weight:400}\n\
ul{margin:4px 0 0;padding-left:20px}li{font-family:ui-monospace,Consolas,monospace;font-size:13.5px}\n\
.findings{min-height:120px;border:1px solid var(--line);border-radius:8px;padding:10px;background:#fff;white-space:pre-wrap}\n\
.findings:empty:before{content:attr(data-placeholder);color:var(--dim)}\n\
.bar{display:flex;gap:10px;align-items:center;justify-content:space-between;margin-bottom:18px;flex-wrap:wrap}\n\
button{font:inherit;border:1px solid var(--accent);background:var(--accent);color:#fff;border-radius:7px;padding:6px 14px;cursor:pointer}\n\
footer{color:var(--dim);font-size:12.5px;margin-top:24px}\n\
@media print{body{background:#fff}button{display:none}.card{border-color:#bbb}}\n\
</style></head><body><main>\n<div class=\"bar\"><div><h1>");
    h.push_str(t("Key images report", "Informe de imágenes clave"));
    h.push_str("</h1><p class=\"sub\">");
    if !study_desc.is_empty() {
        h.push_str(&html_escape(study_desc));
        h.push_str(" · ");
    }
    h.push_str(&format!("{} {}", cards.len(), t("key images", "imágenes clave")));
    h.push_str("</p></div><button onclick=\"window.print()\">");
    h.push_str(t("Print / save as PDF", "Imprimir / guardar como PDF"));
    h.push_str("</button></div>\n");
    for (i, c) in cards.iter().enumerate() {
        h.push_str("<section class=\"card\">");
        if let Some(f) = &c.file {
            h.push_str(&format!("<img src=\"{}\" alt=\"{} {}\">", html_escape(f), t("Key image", "Imagen clave"), i + 1));
        }
        h.push_str(&format!(
            "<p class=\"meta\">{} {} — {} <span>· {} {}</span></p>",
            t("Key image", "Imagen clave"),
            i + 1,
            html_escape(&c.label),
            t("image", "imagen"),
            c.image_no
        ));
        if !c.measurements.is_empty() {
            h.push_str("<ul>");
            for m in &c.measurements {
                h.push_str(&format!("<li>{}</li>", html_escape(m)));
            }
            h.push_str("</ul>");
        } else if c.measure_count > 0 {
            h.push_str(&format!("<p>{}: {}</p>", t("Measurements", "Mediciones"), c.measure_count));
        }
        h.push_str("</section>\n");
    }
    h.push_str("<h2 style=\"font-size:17px\">");
    h.push_str(t("Findings", "Hallazgos"));
    h.push_str(&format!(
        "</h2><div class=\"findings\" contenteditable=\"true\" data-placeholder=\"{}\">{}</div>\n",
        t("Type your findings here before printing…", "Escriba aquí sus hallazgos antes de imprimir…"),
        html_escape(template.trim())
    ));
    h.push_str("<footer>");
    h.push_str(t(
        "Made with SekhmetX. Anonymized: no patient name, ID or dates. Not a medical device; not for primary diagnosis.",
        "Hecho con SekhmetX. Anonimizado: sin nombre, ID ni fechas del paciente. No es un dispositivo médico; no apto para diagnóstico primario.",
    ));
    h.push_str("</footer>\n</main></body></html>\n");
    h
}

#[cfg(test)]
mod report_tests {
    use super::*;

    #[test]
    fn report_lists_images_and_measurements_and_escapes_text() {
        let cards = vec![
            ReportCard {
                file: Some("key_01.png".into()),
                label: "CT Se 2 (Axial <2.5mm>)".into(),
                image_no: 41,
                measurements: vec!["2.31 cm (23.1 mm)".into(), "Mean: 45.2 HU  SD: 9.80".into()],
                measure_count: 2,
            },
            ReportCard { file: None, label: "PT Se 50".into(), image_no: 7, measurements: vec![], measure_count: 1 },
        ];
        let html = report_html("CT TORAX", &cards, false, "IMPRESSION:\n- Normal");
        assert!(html.contains("<img src=\"key_01.png\""));
        assert!(html.contains("Axial &lt;2.5mm&gt;"), "names are escaped");
        assert!(html.contains("<li>2.31 cm (23.1 mm)</li>"));
        assert!(html.contains("Measurements: 1"));
        assert!(html.contains("2 key images"));
        assert!(html.contains("IMPRESSION:"));
        let es = report_html("", &cards, true, "");
        assert!(es.contains("Hallazgos") && es.contains("Imprimir"));
    }
}

/// Estimates total decoded `f32` frame cache bytes for `se` (4 bytes/pixel).
fn estimated_series_frame_bytes(se: &dicom_index::Series, sample_bytes: Option<usize>) -> usize {
    let per = sample_bytes.unwrap_or_else(|| {
        let rows = (se.rows as usize).max(512);
        let cols = (se.columns as usize).max(512);
        rows.saturating_mul(cols).saturating_mul(4)
    });
    se.slices.len().saturating_mul(per.max(1))
}

/// Decides whether a cached 2D slice `key` should stay in `self.cache`:
/// slices of the single actively-assembling `Volume3D` (`assemble_key`) are never evicted,
/// already-built MPR viewports keep only their active slice (or ±`LOCAL_2D_KEEP_RADIUS` in 2D),
/// and hidden siblings are dropped once built or while waiting behind `assemble_key`.
fn should_retain_cached_slice(
    key: SliceKey,
    assemble_key: Option<(usize, usize)>,
    visible_focuses: &[(usize, usize, usize, bool)],
    has_volume: bool,
    per_visible_keep: usize,
) -> bool {
    if Some((key.study, key.series)) == assemble_key {
        return true;
    }
    visible_focuses.iter().any(|&(st, se, sl, needs_2d)| {
        if key.study != st || key.series != se {
            return false;
        }
        if has_volume {
            if needs_2d {
                key.slice.abs_diff(sl) <= LOCAL_2D_KEEP_RADIUS
            } else {
                key.slice == sl
            }
        } else {
            key.slice.abs_diff(sl) <= per_visible_keep
        }
    })
}

#[cfg(test)]
mod cache_retention_tests {
    use super::*;

    fn slice_key(study: usize, series: usize, slice: usize) -> SliceKey {
        SliceKey {
            scan_gen: 1,
            study,
            series,
            slice,
        }
    }

    #[test]
    fn assembling_volume_slices_are_never_evicted_even_past_keep_radius() {
        let visible = vec![(0, 0, 0, true), (1, 0, 0, true)];
        assert!(should_retain_cached_slice(
            slice_key(0, 0, 2400),
            Some((0, 0)),
            &visible,
            false,
            256,
        ));
        assert!(!should_retain_cached_slice(
            slice_key(1, 0, 2400),
            Some((0, 0)),
            &visible,
            false,
            256,
        ));
    }

    #[test]
    fn built_mpr_volume_evicts_non_visible_frames_while_2d_keeps_local_window() {
        let visible = vec![(0, 0, 500, false), (1, 0, 500, true)];
        // Built MPR viewport keeps only active slice 500.
        assert!(should_retain_cached_slice(
            slice_key(0, 0, 500),
            None,
            &visible,
            true,
            256,
        ));
        assert!(!should_retain_cached_slice(
            slice_key(0, 0, 505),
            None,
            &visible,
            true,
            256,
        ));
        // Built 2D viewport keeps ±LOCAL_2D_KEEP_RADIUS.
        assert!(should_retain_cached_slice(
            slice_key(1, 0, 500 + LOCAL_2D_KEEP_RADIUS),
            None,
            &visible,
            true,
            256,
        ));
        assert!(!should_retain_cached_slice(
            slice_key(1, 0, 500 + LOCAL_2D_KEEP_RADIUS + 1),
            None,
            &visible,
            true,
            256,
        ));
        // Hidden sibling series is evicted once built.
        assert!(!should_retain_cached_slice(
            slice_key(0, 2, 100),
            None,
            &visible,
            true,
            256,
        ));
    }

    #[test]
    fn measure_mirror_horizontal_flips_2d_shapes_and_brush() {
        let len = Measure::Length(pos2(10.0, 20.0), pos2(30.0, 40.0));
        let mirrored_len = len.mirror_horizontal(512).unwrap();
        assert_eq!(
            mirrored_len,
            Measure::Length(pos2(501.0, 20.0), pos2(481.0, 40.0))
        );
        // Mirroring twice returns the exact original coordinates.
        assert_eq!(mirrored_len.mirror_horizontal(512).unwrap(), len);

        let oval = Measure::Oval(pos2(50.0, 100.0), pos2(90.0, 140.0));
        let mirrored_oval = oval.mirror_horizontal(256).unwrap();
        assert_eq!(
            mirrored_oval,
            Measure::Oval(pos2(205.0, 100.0), pos2(165.0, 140.0))
        );

        let mask = crate::roi::brush::RoiBrushMask::from_region(
            2,
            4,
            3,
            2,
            vec![0xFF, 0, 0, 0, 0xFF, 0xFF],
        );
        let brush = Measure::Brush {
            name: "Lesion".into(),
            mask,
            color: [255, 0, 0],
        };
        let mirrored_brush = brush.mirror_horizontal(10).unwrap();
        match mirrored_brush {
            Measure::Brush { mask, .. } => {
                assert_eq!(mask.up_left_x, 5);
                assert_eq!(mask.up_left_y, 4);
                assert_eq!(mask.buffer, vec![0, 0, 0xFF, 0xFF, 0xFF, 0]);
            }
            _ => panic!("expected mirrored Brush"),
        }

        let vol = Measure::VolumeLength {
            a_lps: [0.0, 0.0, 0.0],
            b_lps: [10.0, 0.0, 0.0],
            series_uid: "1.2".into(),
            frame_of_reference_uid: "1.3".into(),
            position_revision: 1,
        };
        assert!(vol.mirror_horizontal(512).is_none());
    }
}
