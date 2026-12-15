// SPDX-License-Identifier: LGPL-3.0-only
//! Saving a study's measurements and key images into the study as DICOM
//! documents (a TID 1500 measurement report and a key object selection).
//! The values and outlines follow Ruthos `crates/ruthos-core/src/structured.rs`
//! (`build`, `outline`, `tool_name`); the documents are written by
//! `crate::sr_write`. Ruthos (github.com/Ruthos/Ruthos64) is LGPL-3.0-only.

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
        // No spacing: lengths and areas are left out, an arrow has no value.
        assert!(measure_values(&Measure::Length(pos2(0.0, 0.0), pos2(1.0, 1.0)), None).is_none());
        assert!(measure_values(&Measure::Point(pos2(1.0, 1.0)), sp).is_none());
    }
}
