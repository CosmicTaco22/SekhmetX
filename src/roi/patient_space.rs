//! Cross-slice patient-space ROI measurements (`IsiXROI`):
//! - `RoiPatientPositionRevision`: tracks corner-of-first-pixel patient-space coordinates
//!   (revision 2) and upgrades pre-revision-2 measurements once on load.
//! - `RoiImagePlane` and `RoiPlaneCrossing`: project patient-space points and line segments onto
//!   any image or MPR plane with slab clipping and handle visibility.
//! - `RoiPatientSpaceLength`: 3D cross-slice linear measurement in patient space (mm).
//! - `RoiPatientSpacePath`: 3D cross-slice open polygon / spline curve with exact mm length,
//!   cross-slice visibility (handles, in-slab runs, plane crossings, projected outline), and
//!   patient-space vertex/body editing.
//!
//! Ported from IsiX (`ROIPatientPositionRevision.swift`, `ROIPatientSpaceLength.swift`,
//! `ROIPatientSpacePath.swift`) under LGPL-3.0-or-later.

use crate::frame::Frame;

/// Revision rules for patient-space positions of cross-slice measurements
/// (`ROIPatientPositionRevision.swift`).
///
/// Pixel coordinates start at the upper-left corner of pixel `(0, 0)`, whereas DICOM
/// `ImagePositionPatient` `(0020,0032)` gives the centre of pixel `(0, 0)` at `(0.5, 0.5)`.
/// Revision `CURRENT` (2) stores the exact clicked patient-space positions counted from the
/// corner of the first pixel. Older measurements (revision < 2) were offset forward by half a
/// pixel along the row and column directions and are upgraded once on load.
pub struct RoiPatientPositionRevision;

/// Image row/column direction cosines and pixel spacing (mm) defining half a pixel in patient space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RevisionPlane {
    pub orientation: [f64; 6],
    pub spacing_x: f64,
    pub spacing_y: f64,
}

impl RevisionPlane {
    /// Returns `None` unless all 6 direction cosines are finite and both spacings are finite and positive.
    pub fn new(orientation: &[f64], spacing_x: f64, spacing_y: f64) -> Option<Self> {
        if orientation.len() < 6
            || !orientation[..6].iter().all(|v| v.is_finite())
            || !spacing_x.is_finite()
            || !spacing_y.is_finite()
            || spacing_x <= 0.0
            || spacing_y <= 0.0
        {
            return None;
        }
        Some(Self {
            orientation: [
                orientation[0],
                orientation[1],
                orientation[2],
                orientation[3],
                orientation[4],
                orientation[5],
            ],
            spacing_x,
            spacing_y,
        })
    }

    /// Builds a `RevisionPlane` from a `Frame` when it has 3D orientation and positive pixel spacing.
    pub fn from_frame(frame: &Frame) -> Option<Self> {
        if !frame.is_3d_plane {
            return None;
        }
        let (spacing_y, spacing_x) = frame.spacing?;
        Self::new(&frame.orientation, spacing_x, spacing_y)
    }

    /// Vector from the centre of a pixel to its upper-left corner, in mm.
    pub fn half_pixel_back(&self) -> [f64; 3] {
        let u = -0.5 * self.spacing_x;
        let v = -0.5 * self.spacing_y;
        let o = self.orientation;
        [
            v.mul_add(o[3], u * o[0]),
            v.mul_add(o[4], u * o[1]),
            v.mul_add(o[5], u * o[2]),
        ]
    }
}

impl RoiPatientPositionRevision {
    /// Payload key recording the coordinate revision (absent before `CURRENT`).
    pub const KEY: &'static str = "positionRevision";
    /// The revision whose stored patient-space positions are the exact points clicked.
    pub const CURRENT: i32 = 2;

    /// Corner of the first pixel for an image whose first pixel centre is `centre`.
    pub fn corner_of_first_pixel_centre(centre: [f64; 3], plane: &RevisionPlane) -> [f64; 3] {
        let back = plane.half_pixel_back();
        [centre[0] + back[0], centre[1] + back[1], centre[2] + back[2]]
    }

    /// True when `revision` is already at or above `CURRENT`.
    pub const fn is_current(revision: i32) -> bool {
        revision >= Self::CURRENT
    }

    /// Shifts `point` half a pixel back on `plane`, returning `None` if any coordinate is non-finite.
    pub fn moved_back(point: [f64; 3], plane: &RevisionPlane) -> Option<[f64; 3]> {
        if !point.iter().all(|v| v.is_finite()) {
            return None;
        }
        let back = plane.half_pixel_back();
        Some([point[0] + back[0], point[1] + back[1], point[2] + back[2]])
    }

    /// Upgrades a pre-revision-2 length `(a, b)` once using per-endpoint or series planes.
    /// Returns `None` if already current or if neither endpoint can be shifted yet.
    pub fn upgrade_length(
        a: [f64; 3],
        b: [f64; 3],
        revision: i32,
        ref_a: Option<&RevisionPlane>,
        ref_b: Option<&RevisionPlane>,
        series_plane: Option<&RevisionPlane>,
    ) -> Option<([f64; 3], [f64; 3])> {
        if Self::is_current(revision) {
            return None;
        }
        let plane_a = ref_a.or(series_plane);
        let plane_b = ref_b.or(series_plane);
        let next_a = plane_a.and_then(|p| Self::moved_back(a, p)).unwrap_or(a);
        let next_b = plane_b.and_then(|p| Self::moved_back(b, p)).unwrap_or(b);
        Some((next_a, next_b))
    }

    /// Upgrades pre-revision-2 path vertices once using `series_plane`.
    /// Returns `None` if already current or if `series_plane` is not available yet.
    pub fn upgrade_path(
        points: &[[f64; 3]],
        revision: i32,
        series_plane: Option<&RevisionPlane>,
    ) -> Option<Vec<[f64; 3]>> {
        if Self::is_current(revision) {
            return None;
        }
        let plane = series_plane?;
        Some(
            points
                .iter()
                .map(|&pt| Self::moved_back(pt, plane).unwrap_or(pt))
                .collect(),
        )
    }
}

/// The plane of one image in patient space: origin (corner of first pixel for corner-origin ROI
/// coordinates), row and column direction cosines, pixel spacing in mm, and whether the image has
/// a `FrameOfReferenceUID` (`ROIImagePlane` in `ROIPatientSpaceLength.swift`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoiImagePlane {
    pub origin: [f64; 3],
    pub orientation: [f64; 9],
    pub spacing_x: f64,
    pub spacing_y: f64,
    pub has_frame_of_reference: bool,
}

impl RoiImagePlane {
    /// Constructs a plane directly from `origin`, 9-element `orientation`, spacings, and FoR flag.
    pub fn new(
        origin: [f64; 3],
        orientation: [f64; 9],
        spacing_x: f64,
        spacing_y: f64,
        has_frame_of_reference: bool,
    ) -> Self {
        Self {
            origin,
            orientation,
            spacing_x,
            spacing_y,
            has_frame_of_reference,
        }
    }

    /// Constructs a plane from a `Frame`, placing `origin` at the upper-left corner of pixel
    /// `(0, 0)` so corner-origin ROI coordinates `(0..width, 0..height)` map directly to clicked
    /// patient-space coordinates.
    pub fn from_frame(frame: &Frame) -> Option<Self> {
        if !frame.is_3d_plane {
            return None;
        }
        let centre = frame.origin?;
        let (spacing_y, spacing_x) = frame.spacing?;
        let rev_plane = RevisionPlane::new(&frame.orientation, spacing_x, spacing_y)?;
        let corner = RoiPatientPositionRevision::corner_of_first_pixel_centre(centre, &rev_plane);
        let plane = Self::new(
            corner,
            frame.orientation,
            spacing_x,
            spacing_y,
            frame
                .frame_of_reference_uid
                .as_deref()
                .is_some_and(|s| !s.is_empty()),
        );
        plane.is_valid().then_some(plane)
    }

    /// Constructs a plane from a `Frame` even when `frame_of_reference_uid` is absent (for
    /// intra-series / MPR projection where plane geometry itself is valid).
    pub fn from_frame_geometry(frame: &Frame) -> Option<Self> {
        if !frame.is_3d_plane {
            return None;
        }
        let centre = frame.origin?;
        let (spacing_y, spacing_x) = frame.spacing?;
        let rev_plane = RevisionPlane::new(&frame.orientation, spacing_x, spacing_y)?;
        let corner = RoiPatientPositionRevision::corner_of_first_pixel_centre(centre, &rev_plane);
        let plane = Self::new(corner, frame.orientation, spacing_x, spacing_y, true);
        plane.is_valid().then_some(plane)
    }

    /// Whether a length or path can be measured on this plane: positive finite spacing, a frame
    /// of reference, orthonormal row and column cosines, and a finite origin.
    pub fn is_valid(&self) -> bool {
        if !self.spacing_x.is_finite()
            || !self.spacing_y.is_finite()
            || self.spacing_x <= 0.0
            || self.spacing_y <= 0.0
            || !self.has_frame_of_reference
            || !self.origin.iter().all(|v| v.is_finite())
            || !self.orientation[..6].iter().all(|v| v.is_finite())
        {
            return false;
        }
        let o = self.orientation;
        let mut row = 0.0;
        let mut col = 0.0;
        let mut dot = 0.0;
        for i in 0..3 {
            row = o[i].mul_add(o[i], row);
            col = o[i + 3].mul_add(o[i + 3], col);
            dot = o[i].mul_add(o[i + 3], dot);
        }
        (row - 1.0).abs() < 1e-4 && (col - 1.0).abs() < 1e-4 && dot.abs() < 1e-4
    }

    /// Patient-space `(x, y, z)` in mm of an image point in pixels; `None` on an invalid plane or
    /// non-finite point.
    pub fn patient_point(&self, point: [f64; 2]) -> Option<[f64; 3]> {
        if !self.is_valid() || !point[0].is_finite() || !point[1].is_finite() {
            return None;
        }
        let o = self.orientation;
        let u = point[0] * self.spacing_x;
        let v = point[1] * self.spacing_y;
        Some([
            v.mul_add(o[3], u.mul_add(o[0], self.origin[0])),
            v.mul_add(o[4], u.mul_add(o[1], self.origin[1])),
            v.mul_add(o[5], u.mul_add(o[2], self.origin[2])),
        ])
    }

    /// Projects a patient-space position `(x, y, z)` onto the plane, returning `(pixel_xy, depth_mm)`
    /// where `depth_mm` is the signed distance along the slice normal `row × col`.
    pub fn project(&self, patient: [f64; 3]) -> ([f64; 2], f64) {
        let o = self.orientation;
        let d = [
            patient[0] - self.origin[0],
            patient[1] - self.origin[1],
            patient[2] - self.origin[2],
        ];
        let n = [
            o[1].mul_add(o[5], -(o[2] * o[4])),
            o[2].mul_add(o[3], -(o[0] * o[5])),
            o[0].mul_add(o[4], -(o[1] * o[3])),
        ];
        let depth = dot3(d, n);
        let px = dot3(d, [o[0], o[1], o[2]]) / self.spacing_x;
        let py = dot3(d, [o[3], o[4], o[5]]) / self.spacing_y;
        ([px, py], depth)
    }

    /// Unit row direction cosine.
    pub fn row_axis(&self) -> [f64; 3] {
        [self.orientation[0], self.orientation[1], self.orientation[2]]
    }

    /// Unit column direction cosine.
    pub fn col_axis(&self) -> [f64; 3] {
        [self.orientation[3], self.orientation[4], self.orientation[5]]
    }
}

/// Depth range an image shows, in mm from its plane (`ROIPatientSpacePath.Slab`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoiPathSlab {
    pub half: f64,
    pub lower: f64,
    pub upper: f64,
    pub stacked: bool,
}

impl RoiPathSlab {
    pub const fn new(half: f64, lower: f64, upper: f64, stacked: bool) -> Self {
        Self {
            half,
            lower,
            upper,
            stacked,
        }
    }

    /// Single thin slice, `half` mm on each side of its plane.
    pub const fn thin(half: f64) -> Self {
        Self {
            half,
            lower: -half,
            upper: half,
            stacked: false,
        }
    }

    /// Derives a slab from a `Frame` and optional thick-slab thickness in mm.
    pub fn for_frame(frame: &Frame, slab_thickness_mm: Option<f64>) -> Self {
        let base_half = frame
            .slice_thickness
            .filter(|t| t.is_finite() && *t > 0.0)
            .map(|t| (t * 0.5).max(0.25))
            .unwrap_or(0.5);
        if let Some(thick) = slab_thickness_mm.filter(|t| t.is_finite() && *t > base_half * 2.0) {
            let h = thick * 0.5;
            Self::new(base_half, -h, h, true)
        } else {
            Self::thin(base_half)
        }
    }
}

/// How a patient-space line segment projects onto an image slice or slab (`ROIPlaneCrossing`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoiPlaneCrossing {
    pub visible: bool,
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub intersection: [f64; 2],
    pub handle_a: bool,
    pub handle_b: bool,
    pub crosses_plane: bool,
}

impl RoiPlaneCrossing {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        a: [f64; 2],
        b: [f64; 2],
        depth_a: f64,
        depth_b: f64,
        half: f64,
        lower: f64,
        upper: f64,
        stacked: bool,
    ) -> Self {
        if depth_a.max(depth_b) < lower || depth_a.min(depth_b) > upper {
            return Self {
                visible: false,
                a: [0.0, 0.0],
                b: [0.0, 0.0],
                intersection: [0.0, 0.0],
                handle_a: false,
                handle_b: false,
                crosses_plane: false,
            };
        }
        let mut out_a = a;
        let mut out_b = b;
        let handle_a = !stacked && depth_a.abs() <= half;
        let handle_b = !stacked && depth_b.abs() <= half;
        let mut crosses_plane = false;
        let mut intersection = [0.0, 0.0];
        let span = depth_b - depth_a;
        if span.abs() > 1e-9 {
            let t = -depth_a / span;
            crosses_plane = (0.0..=1.0).contains(&t);
            intersection = lerp2(a, b, t);
            if stacked {
                let t0 = (lower - depth_a) / span;
                let t1 = (upper - depth_a) / span;
                let start = t0.min(t1).max(0.0);
                let end = t0.max(t1).min(1.0);
                out_a = lerp2(a, b, start);
                out_b = lerp2(a, b, end);
            }
        }
        Self {
            visible: true,
            a: out_a,
            b: out_b,
            intersection,
            handle_a,
            handle_b,
            crosses_plane,
        }
    }
}

/// Cross-slice 3D patient-space length measurement (`ROIPatientSpaceLength`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoiPatientSpaceLength {
    pub a: [f64; 3],
    pub b: [f64; 3],
    pub position_revision: i32,
}

impl RoiPatientSpaceLength {
    pub const fn new(a: [f64; 3], b: [f64; 3]) -> Self {
        Self {
            a,
            b,
            position_revision: RoiPatientPositionRevision::CURRENT,
        }
    }

    /// True when both endpoints are finite and separated by more than `1e-6` mm.
    pub fn is_valid(&self) -> bool {
        self.a.iter().all(|v| v.is_finite())
            && self.b.iter().all(|v| v.is_finite())
            && self.squared_distance_mm() > 1e-12
    }

    pub fn squared_distance_mm(&self) -> f64 {
        let mut sum = 0.0;
        for i in 0..3 {
            let d = self.a[i] - self.b[i];
            sum = d.mul_add(d, sum);
        }
        sum
    }

    /// Exact 3D Euclidean distance between endpoints in mm.
    pub fn distance_mm(&self) -> f64 {
        self.squared_distance_mm().sqrt()
    }

    /// Projects this 3D length onto `plane` within `slab`.
    pub fn crossing_on(&self, plane: &RoiImagePlane, slab: RoiPathSlab) -> RoiPlaneCrossing {
        if !plane.is_valid() {
            return RoiPlaneCrossing {
                visible: false,
                a: [0.0, 0.0],
                b: [0.0, 0.0],
                intersection: [0.0, 0.0],
                handle_a: false,
                handle_b: false,
                crosses_plane: false,
            };
        }
        let (pa, da) = plane.project(self.a);
        let (pb, db) = plane.project(self.b);
        RoiPlaneCrossing::new(
            pa,
            pb,
            da,
            db,
            slab.half,
            slab.lower,
            slab.upper,
            slab.stacked,
        )
    }

    pub fn moving_endpoint(mut self, index: usize, point: [f64; 3]) -> Self {
        match index {
            0 => self.a = point,
            1 => self.b = point,
            _ => {}
        }
        self
    }

    pub fn translated(self, offset: [f64; 3]) -> Self {
        Self {
            a: add3(self.a, offset),
            b: add3(self.b, offset),
            position_revision: self.position_revision,
        }
    }
}

/// Sampled 3D curve along a `RoiPatientSpacePath` (`ROIPatientSpacePath.Curve`).
#[derive(Clone, Debug, PartialEq)]
pub struct RoiPathCurve {
    pub points: Vec<[f64; 3]>,
    /// Index in `points` of each original vertex, in order.
    pub vertex_samples: Vec<usize>,
}

impl RoiPathCurve {
    /// Total arc length along the sampled curve in mm.
    pub fn length_mm(&self) -> f64 {
        self.points
            .windows(2)
            .map(|w| dist3(w[0], w[1]))
            .sum()
    }
}

/// A vertex lying within the current image slice and its projected pixel coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoiPathHandle {
    pub vertex: usize,
    pub point: [f64; 2],
}

/// What one image slice/slab displays of a 3D `RoiPatientSpacePath` (`ROIPatientSpacePath.Appearance`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoiPathAppearance {
    /// Vertices inside the current thin slice (draggable).
    pub handles: Vec<RoiPathHandle>,
    /// Stretches of the path inside the slab, clipped where the path enters/leaves it.
    pub runs: Vec<Vec<[f64; 2]>>,
    /// Points where the path crosses the image plane (`depth == 0`).
    pub crossings: Vec<[f64; 2]>,
    /// Projection of the entire path onto the image plane (empty when not visible on this slice).
    pub outline: Vec<[f64; 2]>,
}

impl RoiPathAppearance {
    pub fn is_visible(&self) -> bool {
        !self.handles.is_empty() || !self.runs.is_empty() || !self.crossings.is_empty()
    }
}

/// A 3D open polygon / spline path whose vertices lie in patient space (mm)
/// (`ROIPatientSpacePath.swift`).
#[derive(Clone, Debug, PartialEq)]
pub struct RoiPatientSpacePath {
    pub vertices: Vec<[f64; 3]>,
    pub smoothed: bool,
    pub position_revision: i32,
}

impl RoiPatientSpacePath {
    /// Smooth spline sample density (samples per millimetre).
    pub const SAMPLES_PER_MILLIMETRE: f64 = 4.0;

    pub fn new(vertices: Vec<[f64; 3]>, smoothed: bool) -> Self {
        Self {
            vertices,
            smoothed,
            position_revision: RoiPatientPositionRevision::CURRENT,
        }
    }

    /// True when there are at least 2 finite vertices not all at the same location.
    pub fn is_valid(&self) -> bool {
        if self.vertices.len() < 2 {
            return false;
        }
        if !self
            .vertices
            .iter()
            .all(|v| v.iter().all(|c| c.is_finite()))
        {
            return false;
        }
        let first = self.vertices[0];
        self.vertices.iter().any(|&v| dist3(v, first) > 1e-6)
    }

    /// Returns the sampled curve (cubic spline when `smoothed` and possible, otherwise polyline).
    pub fn curve(&self) -> RoiPathCurve {
        if self.smoothed
            && let Some(smooth) = Self::smooth(&self.vertices, Self::SAMPLES_PER_MILLIMETRE)
        {
            return smooth;
        }
        RoiPathCurve {
            vertex_samples: (0..self.vertices.len()).collect(),
            points: self.vertices.clone(),
        }
    }

    /// Exact path length in mm along `curve()`.
    pub fn length_mm(&self) -> f64 {
        self.curve().length_mm()
    }

    /// Cubic spline through `vertices` parameterized by chord length, matching IsiX
    /// `ROIPatientSpacePath.smooth(_:density:)` and planar `RoiSpline`.
    pub fn smooth(vertices: &[[f64; 3]], density: f64) -> Option<RoiPathCurve> {
        let total = vertices.len();
        if total < 3 || !density.is_finite() || density <= 0.0 {
            return None;
        }
        let count = total + 2;
        let mut p = vec![[0.0; 3]; count];
        p[1..=total].copy_from_slice(vertices);
        p[0] = p[count - 3];
        p[count - 1] = p[2];
        for i in 1..count {
            if p[i] == p[i - 1] {
                return None;
            }
        }

        let mut h = vec![0.0; count];
        let mut d = vec![0.0; count];
        for i in 0..(count - 1) {
            h[i] = dist3(p[i + 1], p[i]) * density;
            d[i + 1] = d[i] + h[i];
        }

        let mut a = vec![0.0; count];
        let mut c = vec![0.0; count];
        for i in 2..(count - 1) {
            a[i] = 2.0 * h[i - 1] / (h[i] + h[i - 1]);
        }
        for i in 1..(count - 2) {
            c[i] = 2.0 * h[i] / (h[i] + h[i - 1]);
        }

        let mut g = vec![[0.0; 3]; count];
        let mut u = vec![[0.0; 3]; count];
        let mut gamma = vec![0.0; count + 1];
        for i in 1..(count - 1) {
            let left = scale3(sub3(p[i - 1], p[i]), 1.0 / (d[i - 1] - d[i]));
            let right = scale3(sub3(p[i], p[i + 1]), 1.0 / (d[i] - d[i + 1]));
            g[i] = scale3(sub3(left, right), 6.0 / (d[i - 1] - d[i + 1]));
        }

        let b = 4.0;
        let mut beta = b;
        u[1] = scale3(g[1], 1.0 / b);
        for j in 2..(count - 1) {
            gamma[j] = c[j - 1] / beta;
            beta = b - a[j] * gamma[j];
            u[j] = scale3(sub3(g[j], scale3(u[j - 1], a[j])), 1.0 / beta);
        }
        for j in (1..=(count - 2)).rev() {
            u[j] = sub3(u[j], scale3(u[j + 1], gamma[j + 1]));
        }

        let mut points = Vec::new();
        let mut vertex_samples = Vec::with_capacity(total);
        for i in 1..(count - 2) {
            let cubic = scale3(sub3(u[i + 1], u[i]), 1.0 / (3.0 * h[i]));
            let linear = sub3(
                scale3(sub3(p[i + 1], p[i]), 1.0 / h[i]),
                scale3(add3(u[i + 1], scale3(u[i], 2.0)), h[i] / 3.0),
            );
            vertex_samples.push(points.len());
            points.push(p[i]);
            if h[i] >= 1e6 {
                continue;
            }
            let mut t = 1.0;
            while t <= h[i] {
                let t2 = t * t;
                let t3 = t2 * t;
                let pt = add3(
                    add3(p[i], scale3(linear, t)),
                    add3(scale3(u[i], t2), scale3(cubic, t3)),
                );
                points.push(pt);
                t += 1.0;
            }
        }
        vertex_samples.push(points.len());
        points.push(vertices[total - 1]);
        Some(RoiPathCurve {
            points,
            vertex_samples,
        })
    }

    /// Computes what `plane` shows of `curve` within `slab`.
    pub fn appearance(
        curve: &RoiPathCurve,
        plane: &RoiImagePlane,
        slab: RoiPathSlab,
    ) -> RoiPathAppearance {
        let mut shown = RoiPathAppearance::default();
        if !plane.is_valid() || curve.points.is_empty() {
            return shown;
        }
        let mut image = Vec::with_capacity(curve.points.len());
        let mut depth = Vec::with_capacity(curve.points.len());
        for &pt in &curve.points {
            let (px, d) = plane.project(pt);
            image.push(px);
            depth.push(d);
        }

        let mut is_shown_vertex = std::collections::HashSet::new();
        if !slab.stacked {
            for (vertex, &sample) in curve.vertex_samples.iter().enumerate() {
                if sample < depth.len() && depth[sample].abs() <= slab.half {
                    shown.handles.push(RoiPathHandle {
                        vertex,
                        point: image[sample],
                    });
                    is_shown_vertex.insert(sample);
                }
            }
        }

        let between = |i: usize, j: usize, level: f64| -> [f64; 2] {
            let t = (level - depth[i]) / (depth[j] - depth[i]);
            lerp2(image[i], image[j], t)
        };
        let inside = |value: f64| value >= slab.lower && value <= slab.upper;
        let limit_beyond = |value: f64| if value > slab.upper { slab.upper } else { slab.lower };

        let mut run: Vec<[f64; 2]> = Vec::new();
        let close = |run: &mut Vec<[f64; 2]>, runs: &mut Vec<Vec<[f64; 2]>>| {
            if run.len() >= 2 && run.iter().any(|&pt| pt != run[0]) {
                runs.push(std::mem::take(run));
            } else {
                run.clear();
            }
        };

        if inside(depth[0]) {
            run.push(image[0]);
        }
        for i in 1..depth.len() {
            let from = depth[i - 1];
            let to = depth[i];
            match (inside(from), inside(to)) {
                (true, true) => run.push(image[i]),
                (true, false) => {
                    run.push(between(i - 1, i, limit_beyond(to)));
                    close(&mut run, &mut shown.runs);
                }
                (false, true) => {
                    run.clear();
                    run.push(between(i - 1, i, limit_beyond(from)));
                    run.push(image[i]);
                }
                (false, false) => {
                    if (from < slab.lower && to > slab.upper)
                        || (from > slab.upper && to < slab.lower)
                    {
                        run.clear();
                        run.push(between(i - 1, i, limit_beyond(from)));
                        run.push(between(i - 1, i, limit_beyond(to)));
                        close(&mut run, &mut shown.runs);
                    }
                }
            }

            if (from < 0.0 && to > 0.0) || (from > 0.0 && to < 0.0) {
                shown.crossings.push(between(i - 1, i, 0.0));
            } else if to == 0.0
                && i + 1 < depth.len()
                && from * depth[i + 1] < 0.0
                && !is_shown_vertex.contains(&i)
            {
                shown.crossings.push(image[i]);
            }
        }
        close(&mut run, &mut shown.runs);
        if shown.is_visible() {
            shown.outline = image;
        }
        shown
    }

    pub fn moving_vertex(mut self, index: usize, point: [f64; 3]) -> Self {
        if index < self.vertices.len() {
            self.vertices[index] = point;
        }
        self
    }

    pub fn translated(mut self, offset: [f64; 3]) -> Self {
        for v in &mut self.vertices {
            *v = add3(*v, offset);
        }
        self
    }
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[2].mul_add(b[2], a[0].mul_add(b[0], a[1] * b[1]))
}

fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale3(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = sub3(a, b);
    dot3(d, d).sqrt()
}

fn lerp2(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    [
        t.mul_add(b[0] - a[0], a[0]),
        t.mul_add(b[1] - a[1], a[1]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axial_plane(z: f64, spacing_x: f64, spacing_y: f64) -> RoiImagePlane {
        let rev = RevisionPlane::new(&[1.0, 0.0, 0.0, 0.0, 1.0, 0.0], spacing_x, spacing_y).unwrap();
        let corner = RoiPatientPositionRevision::corner_of_first_pixel_centre([0.0, 0.0, z], &rev);
        RoiImagePlane::new(
            corner,
            [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            spacing_x,
            spacing_y,
            true,
        )
    }

    #[test]
    fn first_pixel_centre_maps_to_dicom_image_position_patient() {
        let plane = axial_plane(10.0, 0.5, 0.25);
        // Pixel (0.5, 0.5) is the centre of the first pixel -> exact DICOM IPP [0, 0, 10].
        let p = plane.patient_point([0.5, 0.5]).unwrap();
        assert!((p[0] - 0.0).abs() < 1e-12);
        assert!((p[1] - 0.0).abs() < 1e-12);
        assert!((p[2] - 10.0).abs() < 1e-12);

        // Round-trip projection back to pixel coords.
        let (px, depth) = plane.project([10.0, 5.0, 10.0]);
        assert!((px[0] - 20.5).abs() < 1e-12);
        assert!((px[1] - 20.5).abs() < 1e-12);
        assert!(depth.abs() < 1e-12);
    }

    #[test]
    fn revision_upgrade_shifts_legacy_positions_half_pixel_back_once() {
        let rev = RevisionPlane::new(&[1.0, 0.0, 0.0, 0.0, 1.0, 0.0], 0.8, 0.4).unwrap();
        // Legacy length (revision 0) stored [10.4, 20.2, 0.0] instead of clicked [10.0, 20.0, 0.0].
        let (a, b) = RoiPatientPositionRevision::upgrade_length(
            [10.4, 20.2, 0.0],
            [13.4, 24.2, 12.0],
            0,
            Some(&rev),
            Some(&rev),
            None,
        )
        .unwrap();
        assert!((a[0] - 10.0).abs() < 1e-12 && (a[1] - 20.0).abs() < 1e-12);
        assert!((b[0] - 13.0).abs() < 1e-12 && (b[1] - 24.0).abs() < 1e-12 && (b[2] - 12.0).abs() < 1e-12);

        // Already current -> None (never upgraded twice).
        assert!(RoiPatientPositionRevision::upgrade_length(
            a,
            b,
            RoiPatientPositionRevision::CURRENT,
            Some(&rev),
            Some(&rev),
            None,
        )
        .is_none());

        // Path waits for series_plane.
        assert!(RoiPatientPositionRevision::upgrade_path(&[[10.4, 20.2, 0.0]], 1, None).is_none());
        let upgraded_path =
            RoiPatientPositionRevision::upgrade_path(&[[10.4, 20.2, 0.0]], 1, Some(&rev)).unwrap();
        assert!((upgraded_path[0][0] - 10.0).abs() < 1e-12);
        assert!((upgraded_path[0][1] - 20.0).abs() < 1e-12);
    }

    #[test]
    fn cross_slice_length_projects_handles_and_crossing_accurately() {
        let len = RoiPatientSpaceLength::new([10.0, 10.0, 0.0], [10.0, 14.0, 3.0]);
        assert!(len.is_valid());
        assert!((len.distance_mm() - 5.0).abs() < 1e-12);

        // On z = 0 slice: handle A visible, handle B not on slice.
        let p0 = axial_plane(0.0, 1.0, 1.0);
        let c0 = len.crossing_on(&p0, RoiPathSlab::thin(0.5));
        assert!(c0.visible && c0.handle_a && !c0.handle_b && c0.crosses_plane);

        // On intermediate z = 1.5 slice: crosses plane halfway at (10, 12) -> pixel (10.5, 12.5).
        let p_mid = axial_plane(1.5, 1.0, 1.0);
        let cm = len.crossing_on(&p_mid, RoiPathSlab::thin(0.5));
        assert!(cm.visible && !cm.handle_a && !cm.handle_b && cm.crosses_plane);
        assert!((cm.intersection[0] - 10.5).abs() < 1e-12);
        assert!((cm.intersection[1] - 12.5).abs() < 1e-12);

        // On far slice z = 20: not visible.
        let p_far = axial_plane(20.0, 1.0, 1.0);
        assert!(!len.crossing_on(&p_far, RoiPathSlab::thin(0.5)).visible);

        // On thick slab [-1, 2]: clips segment to z in [0, 2] and disables handles.
        let c_slab = len.crossing_on(&p0, RoiPathSlab::new(0.5, -1.0, 2.0, true));
        assert!(c_slab.visible && !c_slab.handle_a && !c_slab.handle_b);
        assert!((c_slab.a[1] - 10.5).abs() < 1e-12);
        assert!((c_slab.b[1] - (10.5 + 4.0 * (2.0 / 3.0))).abs() < 1e-9);
    }

    #[test]
    fn cross_slice_path_smooth_curve_and_appearance() {
        let vertices = vec![[0.0, 0.0, 0.0], [10.0, 0.0, 5.0], [10.0, 10.0, 10.0]];
        let straight = RoiPatientSpacePath::new(vertices.clone(), false);
        assert!(straight.is_valid());
        let expected_straight = (100.0f64 + 25.0).sqrt() * 2.0;
        assert!((straight.length_mm() - expected_straight).abs() < 1e-9);

        let smooth = RoiPatientSpacePath::new(vertices, true);
        let curve = smooth.curve();
        assert!(curve.points.len() > 3);
        assert_eq!(curve.vertex_samples.len(), 3);
        assert_eq!(curve.points[curve.vertex_samples[0]], [0.0, 0.0, 0.0]);
        assert_eq!(curve.points[curve.vertex_samples[1]], [10.0, 0.0, 5.0]);
        assert_eq!(curve.points[curve.vertex_samples[2]], [10.0, 10.0, 10.0]);
        assert!(smooth.length_mm() >= expected_straight - 1e-6);

        // On z = 5 slice: middle vertex is a handle; crossings & runs are present; outline matches curve.
        let p5 = axial_plane(5.0, 1.0, 1.0);
        let app = RoiPatientSpacePath::appearance(&curve, &p5, RoiPathSlab::thin(0.5));
        assert!(app.is_visible());
        assert_eq!(app.handles.len(), 1);
        assert_eq!(app.handles[0].vertex, 1);
        assert!(!app.runs.is_empty());
        assert_eq!(app.outline.len(), curve.points.len());

        // Editing vertex 1 leaves vertices 0 and 2 untouched.
        let edited = straight.moving_vertex(1, [20.0, 0.0, 5.0]);
        assert_eq!(edited.vertices[0], [0.0, 0.0, 0.0]);
        assert_eq!(edited.vertices[1], [20.0, 0.0, 5.0]);
        assert_eq!(edited.vertices[2], [10.0, 10.0, 10.0]);
    }
}
