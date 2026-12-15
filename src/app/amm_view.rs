//! "Anatomical M-mode along this line": reads a strip from the loop shown in
//! a viewport along the last length or open polygon drawn on it
//! (`crate::amm`, from Ruthos), saves it into the study and opens it.

use super::*;

impl ViewerApp {
    /// The last straight or open line drawn on the image shown in `vp_idx`,
    /// as points, when its series is a loop of several frames.
    pub(crate) fn mmode_line(&self, vp_idx: usize) -> Option<Vec<[f64; 2]>> {
        if self.viewport_slice_count(vp_idx) < 2 {
            return None;
        }
        let key = self.viewport_measure_key(vp_idx)?;
        self.measures.get(&key)?.iter().rev().find_map(|m| match m {
            Measure::Length(a, b) => Some(vec![[a.x as f64, a.y as f64], [b.x as f64, b.y as f64]]),
            Measure::OpenPolygon(p) if p.len() >= 2 => Some(p.iter().map(|q| [q.x as f64, q.y as f64]).collect()),
            _ => None,
        })
    }

    pub(crate) fn make_anatomical_mmode(&mut self, vp_idx: usize) {
        let l = crate::i18n::l;
        let Some(points) = self.mmode_line(vp_idx) else {
            return;
        };
        let Some(se) = self.viewport_series(vp_idx).cloned() else {
            return;
        };
        let slices = match self.viewport_loop_trim(vp_idx) {
            Some(t) => se.slices[t.range()].to_vec(),
            None => se.slices.clone(),
        };
        let Some(first) = slices.first() else { return };
        let regions = dicom_object::OpenFileOptions::new()
            .read_until(dicom_dictionary_std::tags::PIXEL_DATA)
            .open_file(&first.path)
            .map(|o| crate::frame::read_us_regions(&o))
            .unwrap_or_default();
        let scale = match crate::amm::calibration(&regions, crate::amm::frame_time_ms(&first.path), &points) {
            Ok(s) => s,
            Err(why) => {
                self.message = Some(
                    match why {
                        crate::amm::NoScale::NoFrameTime => l(
                            "This loop does not say how long a frame lasts, so an M-mode strip has no time scale.",
                            "Este bucle no indica cuánto dura un fotograma, así que el modo M no tiene escala de tiempo.",
                        ),
                        crate::amm::NoScale::NoPoints => l("Draw a line on the loop first.", "Dibuje primero una línea sobre el bucle."),
                        crate::amm::NoScale::NotInRegion => l(
                            "The line does not start inside a calibrated 2D ultrasound region, so the strip has no depth scale.",
                            "La línea no empieza dentro de una región 2D calibrada de la ecografía, así que el modo M no tiene escala de profundidad.",
                        ),
                        crate::amm::NoScale::LeavesRegion => {
                            l("The line leaves the 2D image region: keep it inside the sector.", "La línea sale de la región de imagen 2D: manténgala dentro del sector.")
                        }
                    }
                    .to_string(),
                );
                return;
            }
        };
        let mut frames = Vec::with_capacity(slices.len());
        for sl in &slices {
            match crate::frame::load_frame(&sl.path, sl.frame) {
                Ok(f) => frames.push(std::sync::Arc::new(f)),
                Err(e) => {
                    self.message = Some(crate::i18n::lf("Could not read the loop: {e}", "No se pudo leer el bucle: {e}", &[("e", &e)]));
                    return;
                }
            }
        }
        let strip = crate::amm::read_strip(&frames, &points, scale);
        let w = self.effective_window(vp_idx, &frames[0]);
        let folder = first.path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
        match crate::amm::write_strip(&first.path, &strip, (w.level, w.width), &folder) {
            Ok(file) => {
                let fps = format!("{:.0}", strip.frames_per_second());
                self.start_scan(vec![file]);
                let mut m = crate::i18n::lf(
                    "Anatomical M-mode saved into the study ({frames} frames at {fps} fps, {mm} mm along the line).",
                    "Modo M anatómico guardado en el estudio ({frames} fotogramas a {fps} fps, {mm} mm a lo largo de la línea).",
                    &[("frames", &strip.frames), ("fps", &fps), ("mm", &format!("{:.1}", strip.length_mm()))],
                );
                if strip.low_rate() {
                    m.push_str(l(
                        " Under 30 frames a second: fast events can fall between frames.",
                        " Menos de 30 fotogramas por segundo: los eventos rápidos pueden caer entre fotogramas.",
                    ));
                }
                self.message = Some(m);
            }
            Err(e) => self.message = Some(crate::i18n::lf("Could not save the strip: {e}", "No se pudo guardar el modo M: {e}", &[("e", &e)])),
        }
    }
}
