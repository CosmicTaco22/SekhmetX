// SPDX-License-Identifier: LGPL-3.0-only
//! Saving a study's measurements and key images into the study as DICOM
//! documents (a TID 1500 measurement report and a key object selection).
//! The values and outlines follow Ruthos `crates/ruthos-core/src/structured.rs`
//! (`build`, `outline`, `tool_name`); the documents are written by
//! `crate::sr_write`. Ruthos (github.com/Ruthos/Ruthos64) is LGPL-3.0-only.
//! `load_measurements_from_reports` reads them back (Ruthos `structured.rs`
//! `from_outline`).

use super::*;
use crate::sr_write::{code, ImageRef, Outline, SrMeasurement, SrReport};

/// One measurement as (name, concept, value, UCUM unit, outline), in the
/// image's pixel spacing `(row, column)`; `None` for what has no value
/// (an arrow, a point) or needs a spacing the image does not have.
pub(super) fn measure_values(
    m: &Measure,
    spacing: Option<(f64, f64)>,
) -> Option<(String, crate::sr_write::Code, f64, &'static str, Option<Outline>)> {
    let p = |q: Pos2| [q.x, q.y];
    let (row, col) = spacing.unwrap_or((1.0, 1.0));
    let mm = |a: Pos2, b: Pos2| (((b.x - a.x) as f64 * col).powi(2) + ((b.y - a.y) as f64 * row).powi(2)).sqrt();
    let area_mm2 = |pts: &[Pos2]| {
        let twice: f64 = (0..pts.len())
            .map(|i| {
                let (u, v) = (pts[i], pts[(i + 1) % pts.len()]);
                (u.x * v.y - v.x * u.y) as f64
            })
            .sum();
        twice.abs() / 2.0 * row * col
    };
    let closed = |pts: &[Pos2]| {
        let mut v: Vec<[f32; 2]> = pts.iter().map(|q| p(*q)).collect();
        if let Some(first) = v.first().copied() {
            v.push(first);
        }
        Outline::Polyline(v)
    };
    let length = code("410668003", "SCT", "Length");
    let area = code("42798000", "SCT", "Area");
    // An angle in the image's millimetres, 0–180°.
    let angle = |a: Pos2, v: Pos2, b: Pos2| {
        let (ux, uy) = ((a.x - v.x) as f64 * col, (a.y - v.y) as f64 * row);
        let (wx, wy) = ((b.x - v.x) as f64 * col, (b.y - v.y) as f64 * row);
        (ux * wy - uy * wx).atan2(ux * wx + uy * wy).abs().to_degrees()
    };
    Some(match m {
        Measure::Length(a, b) => {
            spacing?;
            ("Length".into(), length, mm(*a, *b), "mm", Some(Outline::Polyline(vec![p(*a), p(*b)])))
        }
        Measure::VolumeLength { a_lps, b_lps, .. } => {
            let dist =
                crate::roi::patient_space::RoiPatientSpaceLength::new(*a_lps, *b_lps).distance_mm();
            ("3D Length".into(), length, dist, "mm", None)
        }
        Measure::VolumePath {
            points_lps,
            smoothed,
            ..
        } if points_lps.len() >= 2 => {
            let total = crate::roi::patient_space::RoiPatientSpacePath::new(
                points_lps.clone(),
                *smoothed,
            )
            .length_mm();
            ("3D Path length".into(), length, total, "mm", None)
        }
        Measure::OpenPolygon(pts) if pts.len() >= 2 => {
            spacing?;
            let total = pts.windows(2).map(|w| mm(w[0], w[1])).sum();
            ("Length of a path".into(), length, total, "mm", Some(Outline::Polyline(pts.iter().map(|q| p(*q)).collect())))
        }
        Measure::Angle(a, v, b) => (
            "Angle".into(),
            code("angle", crate::sr_write::SCHEME, "Angle"),
            angle(*a, *v, *b),
            "deg",
            Some(Outline::Polyline(vec![p(*a), p(*v), p(*b)])),
        ),
        Measure::Cobb(a1, b1, a2, b2) => {
            // The angle between the two lines, 0–90°.
            let d1 = ((b1.x - a1.x) as f64 * col, (b1.y - a1.y) as f64 * row);
            let d2 = ((b2.x - a2.x) as f64 * col, (b2.y - a2.y) as f64 * row);
            let mut deg = (d1.0 * d2.1 - d1.1 * d2.0).atan2(d1.0 * d2.0 + d1.1 * d2.1).abs().to_degrees();
            if deg > 90.0 {
                deg = 180.0 - deg;
            }
            ("Cobb angle".into(), code("cobb", crate::sr_write::SCHEME, "Cobb angle"), deg, "deg", None)
        }
        Measure::Oval(a, b) => {
            spacing?;
            let (cx, cy) = ((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
            let (ax, ay) = (((b.x - a.x) / 2.0).abs(), ((b.y - a.y) / 2.0).abs());
            let outline = if ax >= ay {
                Outline::Ellipse([[cx - ax, cy], [cx + ax, cy], [cx, cy - ay], [cx, cy + ay]])
            } else {
                Outline::Ellipse([[cx, cy - ay], [cx, cy + ay], [cx - ax, cy], [cx + ax, cy]])
            };
            let mm2 = std::f64::consts::PI * ax as f64 * col * ay as f64 * row;
            ("Area".into(), area, mm2, "mm2", Some(outline))
        }
        Measure::Rect(a, b) => {
            spacing?;
            let corners = [*a, pos2(b.x, a.y), *b, pos2(a.x, b.y)];
            ("Area".into(), area, area_mm2(&corners), "mm2", Some(closed(&corners)))
        }
        Measure::Polygon(pts) | Measure::Pencil(pts) if pts.len() >= 3 => {
            spacing?;
            ("Area".into(), area, area_mm2(pts), "mm2", Some(closed(pts)))
        }
        Measure::Brush { name, mask, .. } if !mask.is_empty() => {
            spacing?;
            let mm2 = mask.pixel_count() as f64 * col * row;
            let contour = mask.trace_outer_contour();
            let outline = if contour.len() >= 3 {
                let pts: Vec<Pos2> = crate::roi::brush::BrushRoiOperations::polygon_points(
                    &contour,
                    (mask.up_left_x, mask.up_left_y),
                    contour.len().clamp(12, 48),
                )
                .into_iter()
                .map(|pt| pos2(pt.x as f32, pt.y as f32))
                .collect();
                Some(closed(&pts))
            } else {
                None
            };
            let label = if name.trim().is_empty() {
                "Brush Area".to_string()
            } else {
                format!("{name} Area")
            };
            (label, area, mm2, "mm2", outline)
        }
        _ => return None,
    })
}

impl ViewerApp {
    /// Write the active study's measurements (DICOM SR) and key images (KOS)
    /// into the folder of its first image, so they travel with the study.
    pub(crate) fn save_measurements_to_study(&mut self) {
        let Some((si, _)) = self.viewports[self.active_viewport].selected else {
            return;
        };
        let Some(study) = self.index.as_ref().and_then(|i| i.studies.get(si)).cloned() else {
            return;
        };
        let mut report = SrReport::default();
        let mut keys: Vec<ImageRef> = Vec::new();
        let mut template: Option<PathBuf> = None;
        for (ri, se) in study.series.iter().enumerate() {
            let spacing_override = self.series_spacing_override.get(&(si, ri)).copied();
            for sl in &se.slices {
                let key = (sl.path.clone(), sl.frame);
                let list = self.measures.get(&key);
                let is_key = self.key_images.contains(&key);
                if list.is_none_or(|l| l.is_empty()) && !is_key {
                    continue;
                }
                let Ok(r) = crate::sr_write::image_ref(&sl.path, sl.frame) else {
                    continue;
                };
                template.get_or_insert_with(|| sl.path.clone());
                if is_key {
                    keys.push(r.clone());
                }
                for m in list.into_iter().flatten() {
                    if let Some((name, concept, value, unit, outline)) =
                        measure_values(m, spacing_override.or(sl.spacing))
                    {
                        report.measurements.push(SrMeasurement {
                            name,
                            concept,
                            value,
                            unit: unit.into(),
                            image: Some(r.clone()),
                            outline,
                        });
                    }
                }
            }
        }
        let Some(template) = template else {
            self.message = Some(
                crate::i18n::l(
                    "This study has no measurements or key images to save.",
                    "Este estudio no tiene mediciones ni imágenes clave que guardar.",
                )
                .to_string(),
            );
            return;
        };
        let folder = template.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
        let mut written = Vec::new();
        let mut errors = Vec::new();
        if !report.measurements.is_empty() {
            match crate::sr_write::write_sr(&template, &report, &folder) {
                Ok(p) => written.push(p),
                Err(e) => errors.push(e.to_string()),
            }
        }
        if !keys.is_empty() {
            match crate::sr_write::write_kos(&template, &keys, &folder) {
                Ok(p) => written.push(p),
                Err(e) => errors.push(e.to_string()),
            }
        }
        self.message = Some(if errors.is_empty() {
            crate::i18n::lf(
                "Saved into the study folder: {n} measurements (DICOM SR) and {k} key images (KOS) — {dir}",
                "Guardado en la carpeta del estudio: {n} mediciones (DICOM SR) y {k} imágenes clave (KOS) — {dir}",
                &[("n", &report.measurements.len()), ("k", &keys.len()), ("dir", &folder.display())],
            )
        } else {
            crate::i18n::lf(
                "Could not save into the study folder: {e}",
                "No se pudo guardar en la carpeta del estudio: {e}",
                &[("e", &errors.join("; "))],
            )
        });
    }
}

/// A measurement from a report's outline (Ruthos `from_outline`): two points
/// are a length; a closed line a rectangle (when its sides are straight) or a
/// polygon; three points in degrees an angle; other open lines a path.
pub(super) fn measure_from_outline(o: &Outline, unit: &str) -> Option<Measure> {
    let p = |q: [f32; 2]| pos2(q[0], q[1]);
    Some(match o {
        Outline::Polyline(v) if v.len() == 2 => Measure::Length(p(v[0]), p(v[1])),
        Outline::Polyline(v) if v.len() >= 4 && v.first() == v.last() => {
            let pts: Vec<Pos2> = v[..v.len() - 1].iter().map(|q| p(*q)).collect();
            let straight = pts.len() == 4
                && (0..4).all(|i| {
                    let (a, b) = (pts[i], pts[(i + 1) % 4]);
                    a.x == b.x || a.y == b.y
                });
            if straight { Measure::Rect(pts[0], pts[2]) } else { Measure::Polygon(pts) }
        }
        Outline::Polyline(v) if v.len() == 3 && unit == "deg" => Measure::Angle(p(v[0]), p(v[1]), p(v[2])),
        Outline::Polyline(v) if v.len() >= 2 => Measure::OpenPolygon(v.iter().map(|q| p(*q)).collect()),
        Outline::Ellipse(e) => {
            let xs = e.iter().map(|q| q[0]);
            let ys = e.iter().map(|q| q[1]);
            let (x0, x1) = xs.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
            let (y0, y1) = ys.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
            Measure::Oval(pos2(x0, y0), pos2(x1, y1))
        }
        _ => return None,
    })
}

impl ViewerApp {
    /// Read the measurement reports in the active study and draw their
    /// measurements on the images they name (not twice).
    pub(crate) fn load_measurements_from_reports(&mut self) {
        let Some((si, _)) = self.viewports[self.active_viewport].selected else { return };
        let Some(study) = self.index.as_ref().and_then(|i| i.studies.get(si)).cloned() else { return };
        let images: Vec<PathBuf> = study.series.iter().flat_map(|se| se.slices.iter().map(|sl| sl.path.clone())).collect();
        let mut found = Vec::new();
        for doc in crate::sr_write::documents_beside(&images, &study.uid) {
            if let Ok(f) = crate::sr_write::read_outlines(&doc) {
                found.extend(f);
            }
        }
        if found.is_empty() {
            self.message = Some(
                crate::i18n::l("No measurement reports with outlines in this study.", "No hay informes de mediciones con contornos en este estudio.").to_string(),
            );
            return;
        }
        // Which file each referenced image is.
        let wanted: std::collections::HashSet<&str> = found.iter().map(|f| f.sop_instance.as_str()).collect();
        let mut where_is: HashMap<String, PathBuf> = HashMap::new();
        'files: for se in &study.series {
            for sl in &se.slices {
                if where_is.len() == wanted.len() {
                    break 'files;
                }
                if sl.frame != 0 || where_is.values().any(|p| *p == sl.path) {
                    continue;
                }
                if let Ok(r) = crate::sr_write::image_ref(&sl.path, 0)
                    && wanted.contains(r.sop_instance.as_str())
                {
                    where_is.insert(r.sop_instance, sl.path.clone());
                }
            }
        }
        let mut added = 0usize;
        let mut touched = Vec::new();
        for f in &found {
            let (Some(path), Some(m)) = (where_is.get(&f.sop_instance), measure_from_outline(&f.outline, &f.unit)) else { continue };
            let key = (path.clone(), f.frame);
            let list = self.measures.entry(key.clone()).or_default();
            let as_json = |m: &Measure| serde_json::to_string(&m.to_persisted()).unwrap_or_default();
            let new = as_json(&m);
            if !list.iter().any(|x| as_json(x) == new) {
                list.push(m);
                added += 1;
                touched.push(key);
            }
        }
        touched.dedup();
        for k in &touched {
            self.persist_measures_for(k);
        }
        self.message = Some(crate::i18n::lf(
            "{n} measurements loaded from the study's reports.",
            "{n} mediciones cargadas de los informes del estudio.",
            &[("n", &added)],
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_follow_the_pixel_spacing() {
        let sp = Some((0.5, 0.5));
        let (_, _, v, u, _) = measure_values(&Measure::Length(pos2(0.0, 0.0), pos2(30.0, 40.0)), sp).unwrap();
        assert_eq!((v, u), (25.0, "mm"));
        let (_, _, v, _, o) = measure_values(&Measure::Rect(pos2(0.0, 0.0), pos2(10.0, 20.0)), sp).unwrap();
        assert!((v - 50.0).abs() < 1e-9, "{v}");
        assert!(matches!(o, Some(Outline::Polyline(ref p)) if p.len() == 5 && p[0] == p[4]));
        let (_, _, v, u, _) = measure_values(&Measure::Angle(pos2(10.0, 0.0), pos2(0.0, 0.0), pos2(0.0, 10.0)), None).unwrap();
        assert!((v - 90.0).abs() < 1e-9 && u == "deg");
        // Cobb: lines at 0° and 120° meet at 60°.
        let c = Measure::Cobb(pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(0.0, 0.0), pos2(-5.0, 8.660254));
        let (_, _, v, _, _) = measure_values(&c, None).unwrap();
        assert!((v - 60.0).abs() < 1e-4, "{v}");
        // Back from outlines, as written.
        for m in [
            Measure::Length(pos2(0.0, 0.0), pos2(30.0, 40.0)),
            Measure::Rect(pos2(0.0, 0.0), pos2(10.0, 20.0)),
            Measure::Angle(pos2(10.0, 0.0), pos2(0.0, 0.0), pos2(0.0, 10.0)),
            Measure::Oval(pos2(2.0, 3.0), pos2(12.0, 9.0)),
            Measure::OpenPolygon(vec![pos2(0.0, 0.0), pos2(5.0, 1.0), pos2(9.0, 7.0), pos2(12.0, 2.0)]),
        ] {
            let (_, _, _, unit, outline) = measure_values(&m, sp).unwrap();
            let back = measure_from_outline(&outline.unwrap(), unit).unwrap();
            assert_eq!(serde_json::to_string(&back.to_persisted()).unwrap(), serde_json::to_string(&m.to_persisted()).unwrap());
        }
        // No spacing: lengths and areas are left out, an arrow has no value.
        assert!(measure_values(&Measure::Length(pos2(0.0, 0.0), pos2(1.0, 1.0)), None).is_none());
        assert!(measure_values(&Measure::Point(pos2(1.0, 1.0)), sp).is_none());
    }
}
