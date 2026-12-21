use super::*;

impl ViewerApp {
    pub(super) fn draw_reference_lines(
        &self,
        painter: &egui::Painter,
        vp_idx: usize,
        img: Rect,
        self_frame: &Frame,
    ) {
        if !self_frame.is_3d_plane {
            return;
        }
        let Some(self_se) = self.viewport_series(vp_idx) else {
            return;
        };
        let self_sel = self.viewports[vp_idx].selected;
        let (self_rs, self_cs) = self_frame.spacing.unwrap_or((1.0, 1.0));
        let self_orient = self_frame.orientation.map(|v| v as f32);
        let self_origin = self_frame.origin.unwrap_or([0.0; 3]).map(|v| v as f32);

        // Which other viewport's plane(s) should we project onto `vp_idx`?
        // - If `vp_idx` is a follower viewport, project the active viewport's current slice
        //   (plus its first/last bounding slices).
        // - If `vp_idx` is the active viewport, project any non-parallel follower viewport's current slice.
        let cell_count = self.tiling.cell_count();
        for other_idx in 0..cell_count {
            if other_idx == vp_idx {
                continue;
            }
            if vp_idx != self.active_viewport && other_idx != self.active_viewport {
                continue;
            }
            let Some(other_se) = self.viewport_series(other_idx) else {
                continue;
            };
            let (other_orient, other_origin, other_rs, other_cs, other_cols, other_rows, other_is_3d) =
                if self.viewports[other_idx].mpr_enabled
                    && let (Some(vol), Some(plane)) = (
                        self.viewport_volume(other_idx),
                        &self.viewports[other_idx].mpr_plane,
                    )
                {
                    let g = vol.mpr_plane_geometry(plane);
                    (
                        g.orientation.map(|v| v as f32),
                        g.top_left_lps.map(|v| v as f32),
                        g.out_sp_v,
                        g.out_sp_u,
                        g.width as isize,
                        g.height as isize,
                        true,
                    )
                } else if let Some(of) = self.viewport_frame(other_idx) {
                    let (rs, cs) = of.spacing.unwrap_or((1.0, 1.0));
                    (
                        of.orientation.map(|v| v as f32),
                        of.origin.unwrap_or([0.0; 3]).map(|v| v as f32),
                        rs,
                        cs,
                        of.width as isize,
                        of.height as isize,
                        of.is_3d_plane,
                    )
                } else {
                    let other_slice_idx = self.viewports[other_idx].slice;
                    let Some(other_cur) = other_se.slices.get(other_slice_idx) else {
                        continue;
                    };
                    let (rs, cs) = other_cur.spacing.unwrap_or((1.0, 1.0));
                    (
                        other_cur.orientation.map(|v| v as f32),
                        other_cur.position.unwrap_or([0.0; 3]).map(|v| v as f32),
                        rs,
                        cs,
                        other_se.columns as isize,
                        other_se.rows as isize,
                        other_cur.is_3d_plane,
                    )
                };
            if !other_is_3d {
                continue;
            }
            let same_for = match (
                &self_se.frame_of_reference_uid,
                &other_se.frame_of_reference_uid,
            ) {
                (Some(a), Some(b)) => a == b,
                (None, None) => {
                    self_sel.map(|s| s.0) == self.viewports[other_idx].selected.map(|s| s.0)
                }
                _ => false,
            };

            let pair = ReferenceLines::compute(
                same_for,
                || PlaneGeometry::plane_normal_difference_degrees(&self_orient, &other_orient),
                || {
                    let line_a = PlaneGeometry::slice_intersection(
                        self_origin,
                        &self_orient,
                        self_cs,
                        self_rs,
                        self_frame.is_3d_plane,
                        other_origin,
                        &other_orient,
                        other_cs,
                        other_rs,
                        other_cols,
                        other_rows,
                        other_is_3d,
                    )
                    .map(|(a, b)| [a, b])?;
                    // Also compute first/last bounding slice intersection when `other` is the active stack.
                    let line_b = if other_idx == self.active_viewport
                        && !self.viewports[other_idx].mpr_enabled
                        && other_se.slices.len() > 2
                    {
                        let first = other_se.slices.first()?;
                        let last = other_se.slices.last()?;
                        let first_origin = first.position.unwrap_or([0.0; 3]).map(|v| v as f32);
                        let last_origin = last.position.unwrap_or([0.0; 3]).map(|v| v as f32);
                        let first_orient = first.orientation.map(|v| v as f32);
                        let last_orient = last.orientation.map(|v| v as f32);
                        let (first_rs, first_cs) = first.spacing.unwrap_or((other_rs, other_cs));
                        let (last_rs, last_cs) = last.spacing.unwrap_or((other_rs, other_cs));
                        let l_first = PlaneGeometry::slice_intersection(
                            self_origin,
                            &self_orient,
                            self_cs,
                            self_rs,
                            self_frame.is_3d_plane,
                            first_origin,
                            &first_orient,
                            first_cs,
                            first_rs,
                            other_se.columns as isize,
                            other_se.rows as isize,
                            first.is_3d_plane,
                        );
                        let l_last = PlaneGeometry::slice_intersection(
                            self_origin,
                            &self_orient,
                            self_cs,
                            self_rs,
                            self_frame.is_3d_plane,
                            last_origin,
                            &last_orient,
                            last_cs,
                            last_rs,
                            other_se.columns as isize,
                            other_se.rows as isize,
                            last.is_3d_plane,
                        )
                        .map(|(a, b)| [a, b]);
                        // Draw the first bounding slice directly if available.
                        if let Some((lf0, lf1)) = l_first {
                            let p0 = self.pixel_to_screen(vp_idx, img, self_frame, pos2(lf0[0], lf0[1]));
                            let p1 = self.pixel_to_screen(vp_idx, img, self_frame, pos2(lf1[0], lf1[1]));
                            Self::draw_dashed_line(
                                painter,
                                p0,
                                p1,
                                Stroke::new(1.0, Color32::from_rgba_unmultiplied(90, 200, 255, 130)),
                            );
                        }
                        l_last
                    } else {
                        None
                    };
                    Some((line_a, line_b))
                },
            );

            if pair.show_b {
                let p0 = self.pixel_to_screen(
                    vp_idx,
                    img,
                    self_frame,
                    pos2(pair.b[0][0], pair.b[0][1]),
                );
                let p1 = self.pixel_to_screen(
                    vp_idx,
                    img,
                    self_frame,
                    pos2(pair.b[1][0], pair.b[1][1]),
                );
                Self::draw_dashed_line(
                    painter,
                    p0,
                    p1,
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(90, 200, 255, 130)),
                );
            }
            if pair.show_a {
                let p0 = self.pixel_to_screen(
                    vp_idx,
                    img,
                    self_frame,
                    pos2(pair.a[0][0], pair.a[0][1]),
                );
                let p1 = self.pixel_to_screen(
                    vp_idx,
                    img,
                    self_frame,
                    pos2(pair.a[1][0], pair.a[1][1]),
                );
                let color = if other_idx == self.active_viewport {
                    Color32::from_rgb(80, 235, 140)
                } else {
                    Color32::from_rgba_unmultiplied(255, 200, 80, 170)
                };
                painter.line_segment([p0, p1], Stroke::new(1.5, color));
            }
        }
    }

    pub(super) fn draw_dashed_line(painter: &egui::Painter, a: Pos2, b: Pos2, stroke: Stroke) {
        let dir = b - a;
        let len = dir.length();
        if len < 1.0 {
            return;
        }
        let u = dir / len;
        let dash = 6.0;
        let gap = 4.0;
        let mut t = 0.0;
        while t < len {
            let t_end = (t + dash).min(len);
            painter.line_segment([a + u * t, a + u * t_end], stroke);
            t += dash + gap;
        }
    }

    pub(super) fn draw_orientation_letters(
        &self,
        painter: &egui::Painter,
        vp_idx: usize,
        view: Rect,
        frame: &Frame,
    ) {
        if !frame.is_3d_plane {
            return;
        }
        let vp = &self.viewports[vp_idx];
        let corrected = ImagePlaneCoordinates::corrected_orientation_standard(
            &frame.orientation,
            vp.rotation,
            vp.x_flipped,
            vp.y_flipped,
        );
        let edges = OrientationLetters::edge_letters(&corrected);
        let font = FontId::proportional(14.0);
        let color = Color32::from_rgb(255, 215, 90);
        let draw = |pos: Pos2, align: Align2, s: &str| {
            if !s.is_empty() {
                painter.text(pos + vec2(1.0, 1.0), align, s, font.clone(), Color32::BLACK);
                painter.text(pos, align, s, font.clone(), color);
            }
        };
        let pad = 8.0;
        let bottom_pad = if Self::viewport_scrubber_rects(view, self.viewport_slice_count(vp_idx)).is_some() {
            42.0
        } else {
            pad
        };
        draw(
            pos2(view.center().x, view.top() + pad),
            Align2::CENTER_TOP,
            &edges.top,
        );
        draw(
            pos2(view.center().x, view.bottom() - bottom_pad),
            Align2::CENTER_BOTTOM,
            &edges.bottom,
        );
        draw(
            pos2(view.left() + pad + 12.0, view.center().y),
            Align2::LEFT_CENTER,
            &edges.left,
        );
        draw(
            pos2(view.right() - pad, view.center().y),
            Align2::RIGHT_CENTER,
            &edges.right,
        );
    }

    pub(super) fn draw_scale_bar(
        &self,
        painter: &egui::Painter,
        vp_idx: usize,
        view: Rect,
        img: Rect,
        frame: &Frame,
    ) {
        let Some((rs, cs)) = self.effective_spacing_for_viewport(vp_idx, frame) else {
            return;
        };
        if rs <= 0.0 || cs <= 0.0 || view.height() < 160.0 {
            return;
        }
        let vp = &self.viewports[vp_idx];
        let rot = vp.rotation.rem_euclid(180.0);
        let vertical_mm = if (45.0..135.0).contains(&rot) {
            frame.width as f64 * cs
        } else {
            frame.height as f64 * rs
        };
        if vertical_mm <= 0.0 {
            return;
        }
        let px_per_mm = img.height() as f64 / vertical_mm;
        if px_per_mm <= 0.05 {
            return;
        }

        let ruler_col = Color32::from_rgb(48, 209, 88);
        let stroke = Stroke::new(1.2, ruler_col);

        // Left-edge vertical green ruler (OsiriX style)
        let target_v_px = (view.height() * 0.38) as f64;
        let candidates_mm = [10.0, 20.0, 50.0, 100.0, 200.0];
        let v_bar_mm = candidates_mm
            .into_iter()
            .min_by(|a, b| {
                ((a * px_per_mm) - target_v_px)
                    .abs()
                    .total_cmp(&((b * px_per_mm) - target_v_px).abs())
            })
            .unwrap_or(50.0);
        let v_bar_px = (v_bar_mm * px_per_mm) as f32;
        if v_bar_px >= 24.0 && v_bar_px <= view.height() * 0.72 {
            let x = view.left() + 5.0;
            let y_top = view.center().y - v_bar_px * 0.5;
            let y_bot = view.center().y + v_bar_px * 0.5;
            painter.line_segment([pos2(x, y_top), pos2(x, y_bot)], stroke);

            let ticks = if v_bar_mm >= 50.0 { 10 } else { 4 };
            for i in 0..=ticks {
                let ty = y_top + (i as f32 / ticks as f32) * v_bar_px;
                let is_major = i == 0 || i == ticks || (ticks >= 10 && i % 2 == 0);
                let tick_w = if is_major { 6.5 } else { 3.5 };
                painter.line_segment([pos2(x, ty), pos2(x + tick_w, ty)], stroke);
            }

            let label = if v_bar_mm >= 10.0 {
                format!("{:.0} cm", v_bar_mm / 10.0)
            } else {
                format!("{v_bar_mm:.0} mm")
            };
            painter.text(
                pos2(x + 2.0, y_bot + 3.0),
                Align2::LEFT_TOP,
                label,
                FontId::proportional(10.0),
                ruler_col,
            );
        }

        // Bottom-edge horizontal green ruler (OsiriX style)
        let horiz_mm = if (45.0..135.0).contains(&rot) {
            frame.height as f64 * rs
        } else {
            frame.width as f64 * cs
        };
        if horiz_mm > 0.0 && view.width() >= 220.0 {
            let h_px_per_mm = img.width() as f64 / horiz_mm;
            let target_h_px = (view.width() * 0.34) as f64;
            let h_bar_mm = candidates_mm
                .into_iter()
                .min_by(|a, b| {
                    ((a * h_px_per_mm) - target_h_px)
                        .abs()
                        .total_cmp(&((b * h_px_per_mm) - target_h_px).abs())
                })
                .unwrap_or(50.0);
            let h_bar_px = (h_bar_mm * h_px_per_mm) as f32;
            if h_bar_px >= 24.0 && h_bar_px <= view.width() * 0.60 {
                let y = view.bottom() - 4.0;
                let x_left = view.center().x - h_bar_px * 0.5;
                let x_right = view.center().x + h_bar_px * 0.5;
                painter.line_segment([pos2(x_left, y), pos2(x_right, y)], stroke);

                let ticks = if h_bar_mm >= 50.0 { 10 } else { 4 };
                for i in 0..=ticks {
                    let tx = x_left + (i as f32 / ticks as f32) * h_bar_px;
                    let is_major = i == 0 || i == ticks || (ticks >= 10 && i % 2 == 0);
                    let tick_h = if is_major { 6.0 } else { 3.2 };
                    painter.line_segment([pos2(tx, y - tick_h), pos2(tx, y)], stroke);
                }
            }
        }
    }

    pub(super) fn draw_measures(
        &mut self,
        painter: &egui::Painter,
        vp_idx: usize,
        view: Rect,
        img: Rect,
        f: &Frame,
    ) {
        if let Some(series_uid) = self.viewport_series(vp_idx).map(|se| se.uid.clone()) {
            self.upgrade_legacy_volume_measures_for_frame(&series_uid, f);
        }
        let color = Color32::from_rgb(255, 220, 60);
        let roi_color = Color32::from_rgb(90, 235, 130);
        let stroke = Stroke::new(1.6, color);
        let roi_stroke = Stroke::new(1.6, roi_color);
        let s = |p: Pos2| self.pixel_to_screen(vp_idx, img, f, p);

        let safe_bounds = view.shrink(6.0);
        let offsets = &self.roi_callout_offsets;
        let mut new_hit_rects: Vec<((PathBuf, u32, usize), Rect)> = Vec::new();
        // The texts drawn here, kept for the case report's key-image snapshot.
        let mut shown_texts: Vec<String> = Vec::new();
        // Values resting on the detector or an unstated calibration get a mark
        // (Ruthos `SpacingBasis::marker`); the corner says what it means.
        let scale_marker = self.effective_scale_basis(vp_idx, f).marker();
        let show_roi_labels = self.show_roi_labels;
        let roi_labels_only_selected = self.roi_labels_only_when_selected;
        let selected_roi = self.selected_roi.clone();
        let mut draw_callout =
            |anchor_scr: Pos2,
             lines: &[String],
             border_col: Color32,
             ckey: Option<(PathBuf, u32, usize)>| {
                if lines.is_empty() {
                    return;
                }
                if ckey.is_some()
                    && (!show_roi_labels
                        || (roi_labels_only_selected && ckey != selected_roi))
                {
                    return;
                }
                let marked: Vec<String> = lines
                    .iter()
                    .map(|l| {
                        let physical = !l.starts_with('(') && (l.contains(" mm") || l.contains(" cm"));
                        if physical && !scale_marker.is_empty() {
                            format!("{l}{scale_marker}")
                        } else {
                            l.clone()
                        }
                    })
                    .collect();
                let lines = &marked[..];
                shown_texts.push(lines.join("  ·  "));
                let text = lines.join("\n");
                let font = FontId::monospace(11.0);
                let galley = painter.layout_no_wrap(text.clone(), font.clone(), Color32::WHITE);
                let box_size = galley.size() + vec2(10.0, 6.0);
                let offset = ckey
                    .as_ref()
                    .and_then(|k| offsets.get(k))
                    .copied()
                    .unwrap_or(Vec2::ZERO);
                let raw_min = anchor_scr + vec2(10.0, -box_size.y - 4.0) + offset;
                let max_x = (safe_bounds.right() - box_size.x).max(safe_bounds.left());
                let max_y = (safe_bounds.bottom() - box_size.y).max(safe_bounds.top());
                let box_min = pos2(
                    raw_min.x.clamp(safe_bounds.left(), max_x),
                    raw_min.y.clamp(safe_bounds.top(), max_y),
                );
                let box_rect = Rect::from_min_size(box_min, box_size);
                if offset.length() > 8.0 {
                    let leader_col = Color32::from_rgba_unmultiplied(
                        border_col.r(),
                        border_col.g(),
                        border_col.b(),
                        105,
                    );
                    painter.line_segment([anchor_scr, box_rect.center()], Stroke::new(1.0, leader_col));
                }
                let bg = if border_col == color {
                    Color32::from_rgba_unmultiplied(36, 18, 18, 145)
                } else {
                    Color32::from_rgba_unmultiplied(14, 17, 22, 145)
                };
                let soft_border = Color32::from_rgba_unmultiplied(
                    border_col.r(),
                    border_col.g(),
                    border_col.b(),
                    105,
                );
                painter.rect_filled(box_rect, 3.0, bg);
                painter.rect_stroke(
                    box_rect,
                    3.0,
                    Stroke::new(0.75, soft_border),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    box_rect.min + vec2(5.0, 3.0),
                    Align2::LEFT_TOP,
                    text,
                    font,
                    Color32::from_rgb(238, 242, 246),
                );
                if let Some(k) = ckey {
                    new_hit_rects.push((k, box_rect));
                }
            };

        let unverified_geom = self.viewports.get(vp_idx).is_some_and(|v| v.mpr_enabled)
            && self
                .viewport_volume(vp_idx)
                .is_some_and(|v| !v.geometry_verified);
        let approx_tag = if unverified_geom {
            crate::i18n::l(" (~approx.)", " (~aprox.)")
        } else {
            ""
        };
        let roi_stats_disabled = self.blend_siblings
            && self.viewports.get(vp_idx).is_some_and(|v| v.mpr_enabled)
            && !self.viewport_sibling_volumes(vp_idx).is_empty();

        let unit = self
            .viewport_series(vp_idx)
            .map(|se| {
                if se.modality.trim().eq_ignore_ascii_case("CT") {
                    "HU"
                } else {
                    f.value_unit
                }
            })
            .unwrap_or(f.value_unit);

        let frame_plane = crate::roi::patient_space::RoiImagePlane::from_frame_geometry(f);
        let slab_thick = self.viewports.get(vp_idx).and_then(|v| {
            v.mpr_plane
                .as_ref()
                .filter(|p| p.slab_mode != crate::volume::SlabMode::Thin && p.slab_thickness_mm > 0.0)
                .map(|p| p.slab_thickness_mm)
        });
        let frame_slab = crate::roi::patient_space::RoiPathSlab::for_frame(f, slab_thick);

        let measure_key = self.viewport_measure_key(vp_idx);
        let mut items = Vec::new();
        if let Some(ref k) = measure_key
            && let Some(list) = self.measures.get(k)
        {
            for (idx, m) in list.iter().enumerate() {
                if !m.is_volume_measure() {
                    items.push((Some((k.0.clone(), k.1, idx)), m.clone()));
                }
            }
        }
        for (mk, idx, m) in self.volume_measures_for_viewport(vp_idx, f) {
            items.push((Some((mk.0, mk.1, idx)), m));
        }

        if vp_idx == self.active_viewport {
            match self.tool {
                Tool::Arrow => {
                    if self.drawing.len() == 2 {
                        items.push((
                            None,
                            Measure::Arrow {
                                tip: self.drawing[0],
                                tail: self.drawing[1],
                                text: "Note".to_string(),
                            },
                        ));
                    } else if self.drawing.len() == 1 {
                        if let Some(b) = self.hover_px {
                            items.push((
                                None,
                                Measure::Arrow {
                                    tip: self.drawing[0],
                                    tail: b,
                                    text: "Note".to_string(),
                                },
                            ));
                        } else {
                            painter.circle_filled(s(self.drawing[0]), 3.0, color);
                        }
                    }
                }
                Tool::Length => {
                    let cross_anchor = self.drawing_lps.first().cloned().filter(|(_, ak)| {
                        measure_key.as_ref().is_some_and(|ck| ck != ak)
                    });
                    if let (Some((a_lps, _)), Some(plane)) = (cross_anchor, frame_plane.as_ref()) {
                        if let Some(b) = self.hover_px
                            && let Some(b_lps) = plane.patient_point([b.x as f64, b.y as f64])
                        {
                            items.push((
                                None,
                                Measure::VolumeLength {
                                    a_lps,
                                    b_lps,
                                    series_uid: String::new(),
                                    frame_of_reference_uid: String::new(),
                                    position_revision:
                                        crate::roi::patient_space::RoiPatientPositionRevision::CURRENT,
                                },
                            ));
                        } else {
                            let (pa, _) = plane.project(a_lps);
                            painter.circle_stroke(
                                s(pos2(pa[0] as f32, pa[1] as f32)),
                                4.0,
                                Stroke::new(1.2, color),
                            );
                        }
                    } else if self.drawing.len() == 2 {
                        items.push((None, Measure::Length(self.drawing[0], self.drawing[1])));
                    } else if self.drawing.len() == 1 {
                        if let Some(b) = self.hover_px {
                            items.push((None, Measure::Length(self.drawing[0], b)));
                        } else {
                            painter.circle_filled(s(self.drawing[0]), 3.0, color);
                        }
                    }
                }
                Tool::Oval | Tool::Rect => {
                    let is_oval = self.tool == Tool::Oval;
                    if self.drawing.len() == 2 {
                        let (a, b) = (self.drawing[0], self.drawing[1]);
                        items.push((
                            None,
                            if is_oval {
                                Measure::Oval(a, b)
                            } else {
                                Measure::Rect(a, b)
                            },
                        ));
                    } else if self.drawing.len() == 1 {
                        if let Some(b) = self.hover_px {
                            let a = self.drawing[0];
                            items.push((
                                None,
                                if is_oval {
                                    Measure::Oval(a, b)
                                } else {
                                    Measure::Rect(a, b)
                                },
                            ));
                        } else {
                            painter.circle_filled(s(self.drawing[0]), 3.0, roi_color);
                        }
                    }
                }
                Tool::Pencil if self.drawing.len() >= 2 => {
                    items.push((None, Measure::Pencil(self.drawing.clone())));
                }
                _ => {}
            }
        }

        let eff_spacing = self.effective_spacing_for_viewport(vp_idx, f);
        let mut length_values: Vec<(f64, bool)> = Vec::new();
        for (ckey, m) in items.iter() {
            let ckey = ckey.clone();
            let is_selected = ckey.is_some() && ckey == self.selected_roi;
            let sel_col = Color32::from_rgb(255, 224, 96);
            let draw_handle = |pt: Pos2| {
                if is_selected {
                    painter.circle_filled(pt, 2.6, sel_col);
                    painter.circle_stroke(pt, 2.6, Stroke::new(0.8, Color32::BLACK));
                }
            };
            let draw_move_dot = |pt: Pos2| {
                if ckey.is_some() {
                    let r = if is_selected { 2.2 } else { 1.8 };
                    let fill = if is_selected {
                        sel_col
                    } else {
                        Color32::from_rgba_unmultiplied(255, 224, 96, 175)
                    };
                    painter.circle_filled(pt, r, fill);
                    painter.circle_stroke(pt, r, Stroke::new(0.8, Color32::BLACK));
                }
            };
            let active_stroke = if is_selected {
                Stroke::new(1.6, sel_col)
            } else {
                stroke
            };
            let active_roi_stroke = if is_selected {
                Stroke::new(1.6, sel_col)
            } else {
                roi_stroke
            };
            match m {
                &Measure::Length(a, b) => {
                    painter.line_segment([s(a), s(b)], active_stroke);
                    painter.circle_filled(s(a), 2.0, color);
                    painter.circle_filled(s(b), 2.0, color);
                    draw_handle(s(a));
                    draw_handle(s(b));
                    if s(a).distance(s(b)) >= 20.0 {
                        draw_move_dot(s(a.lerp(b, 0.5)));
                    }
                    draw_move_dot(s(a.lerp(b, 0.5)));
                    let lines = {
                        let eval = roi::evaluate_length_with_spacing(
                            f,
                            RoiPoint::new(a.x as f64, a.y as f64),
                            RoiPoint::new(b.x as f64, b.y as f64),
                            eff_spacing,
                        );
                        let mut out = eval.format_callout(RoiKind::Length, unit, "");
                        if !approx_tag.is_empty()
                            && let Some(first) = out.first_mut()
                        {
                            first.push_str(approx_tag);
                        }
                        if let Some(len) = eval.length_cm_or_px {
                            let cal = eval.length_mm.is_some();
                            let len_f64 = len as f64;
                            if let Some(&(first_len, first_cal)) = length_values.first() {
                                let ratio = crate::roi::RoiLengthRatio::value(
                                    len_f64,
                                    cal,
                                    first_len,
                                    first_cal,
                                );
                                let idx = length_values.len() + 1;
                                out.push(format!(
                                    "Ratio (L{}/L1): {}",
                                    idx,
                                    crate::roi::RoiLengthRatio::text(ratio)
                                ));
                            }
                            length_values.push((len_f64, cal));
                        }
                        out
                    };
                    draw_callout(s(b), &lines, color, ckey);
                }
                &Measure::Angle(a, v, b) => {
                    painter.line_segment([s(a), s(v)], active_stroke);
                    painter.line_segment([s(v), s(b)], active_stroke);
                    painter.circle_filled(s(a), 2.5, color);
                    painter.circle_filled(s(v), 3.0, color);
                    painter.circle_filled(s(b), 2.5, color);
                    draw_handle(s(a));
                    draw_handle(s(v));
                    draw_handle(s(b));
                    draw_move_dot(s(pos2((a.x + v.x + b.x) / 3.0, (a.y + v.y + b.y) / 3.0)));
                    let mut lines = {
                        let eval = roi::evaluate_angle_with_spacing(
                            f,
                            RoiPoint::new(a.x as f64, a.y as f64),
                            RoiPoint::new(v.x as f64, v.y as f64),
                            RoiPoint::new(b.x as f64, b.y as f64),
                            eff_spacing,
                        );
                        eval.format_callout(RoiKind::Angle, unit, "")
                    };
                    if !approx_tag.is_empty()
                        && let Some(first) = lines.first_mut()
                    {
                        first.push_str(approx_tag);
                    }
                    draw_callout(s(v), &lines, color, ckey);
                }
                &Measure::Cobb(a1, b1, a2, b2) => {
                    let sa1 = s(a1);
                    let sb1 = s(b1);
                    let sa2 = s(a2);
                    let sb2 = s(b2);
                    painter.line_segment([sa1, sb1], active_stroke);
                    painter.line_segment([sa2, sb2], active_stroke);
                    let mid1 = sa1.lerp(sb1, 0.5);
                    let mid2 = sa2.lerp(sb2, 0.5);
                    painter.line_segment(
                        [mid1, mid2],
                        Stroke::new(1.0, active_stroke.color.linear_multiply(0.55)),
                    );
                    for pt in [sa1, sb1, sa2, sb2] {
                        painter.circle_filled(pt, 2.5, color);
                        draw_handle(pt);
                    }
                    draw_move_dot(s(pos2(
                        (a1.x + b1.x + a2.x + b2.x) * 0.25,
                        (a1.y + b1.y + a2.y + b2.y) * 0.25,
                    )));
                    let lines = {
                        let eval = roi::evaluate_cobb_angle_with_spacing(
                            f,
                            RoiPoint::new(a1.x as f64, a1.y as f64),
                            RoiPoint::new(b1.x as f64, b1.y as f64),
                            RoiPoint::new(a2.x as f64, a2.y as f64),
                            RoiPoint::new(b2.x as f64, b2.y as f64),
                            eff_spacing,
                        );
                        let deg = eval.angle_deg.unwrap_or(0.0);
                        vec![format!("Cobb: {deg:.1}°{approx_tag}")]
                    };
                    draw_callout(sb2, &lines, color, ckey);
                }
                Measure::Arrow { tip, tail, text } => {
                    let stip = s(*tip);
                    let stail = s(*tail);
                    let arrow_col = if is_selected { sel_col } else { color };
                    painter.line_segment([stail, stip], Stroke::new(1.8, arrow_col));
                    let dir = stip - stail;
                    let len = dir.length();
                    if len > 1.0 {
                        let u = dir / len;
                        let perp = vec2(-u.y, u.x);
                        let head_len = 11.0_f32.min(len * 0.45);
                        let head_w = 5.0;
                        let p1 = stip - u * head_len + perp * head_w;
                        let p2 = stip - u * head_len - perp * head_w;
                        painter.add(egui::Shape::convex_polygon(
                            vec![stip, p1, p2],
                            arrow_col,
                            Stroke::NONE,
                        ));
                    }
                    draw_handle(stip);
                    draw_handle(stail);
                    draw_move_dot(s(tip.lerp(*tail, 0.5)));
                    let label = if text.trim().is_empty() {
                        "Note".to_string()
                    } else {
                        text.clone()
                    };
                    draw_callout(stail, &[label], arrow_col, ckey);
                }
                &Measure::Oval(a, b) => {
                    let roi_rect = RoiBoundingBox::rect(
                        RoiPoint::new(a.x as f64, a.y as f64),
                        RoiPoint::new(b.x as f64, b.y as f64),
                        true,
                    );
                    let outline = RoiPlanarGeometry::outline_of_oval(roi_rect, 64);
                    let scr_pts: Vec<Pos2> = outline
                        .iter()
                        .map(|p| s(pos2(p.x as f32, p.y as f32)))
                        .collect();
                    if scr_pts.len() >= 3 {
                        painter.add(egui::Shape::closed_line(scr_pts, active_roi_stroke));
                    }
                    painter.circle_filled(s(a), 2.5, roi_color);
                    painter.circle_filled(s(b), 2.5, roi_color);
                    draw_handle(s(a));
                    draw_handle(s(b));
                    draw_move_dot(s(a.lerp(b, 0.5)));
                    let lines = if roi_stats_disabled {
                        vec!["ROI stats disabled (blended)".to_string()]
                    } else {
                        let eval = roi::evaluate_region_with_spacing(
                            f,
                            RoiKind::Oval,
                            &outline,
                            Some(RoiSize::new(roi_rect.size.width, roi_rect.size.height)),
                            eff_spacing,
                        );
                        let mut out = eval.format_callout(RoiKind::Oval, unit, "");
                        if !approx_tag.is_empty()
                            && let Some(first) = out.first_mut()
                        {
                            first.push_str(approx_tag);
                        }
                        out
                    };
                    let anchor = pos2(
                        (roi_rect.origin.x + roi_rect.size.width) as f32,
                        roi_rect.origin.y as f32,
                    );
                    draw_callout(s(anchor), &lines, roi_color, ckey);
                }
                &Measure::Rect(a, b) => {
                    let roi_rect = RoiBoundingBox::rect(
                        RoiPoint::new(a.x as f64, a.y as f64),
                        RoiPoint::new(b.x as f64, b.y as f64),
                        false,
                    );
                    let outline = RoiPlanarGeometry::outline_of_rectangle(roi_rect);
                    let scr_pts: Vec<Pos2> = outline
                        .iter()
                        .map(|p| s(pos2(p.x as f32, p.y as f32)))
                        .collect();
                    painter.add(egui::Shape::closed_line(scr_pts, active_roi_stroke));
                    for corner in &outline {
                        painter.circle_filled(
                            s(pos2(corner.x as f32, corner.y as f32)),
                            2.5,
                            roi_color,
                        );
                    }
                    draw_handle(s(a));
                    draw_handle(s(b));
                    draw_move_dot(s(a.lerp(b, 0.5)));
                    let lines = if roi_stats_disabled {
                        vec!["ROI stats disabled (blended)".to_string()]
                    } else {
                        let eval = roi::evaluate_region_with_spacing(
                            f,
                            RoiKind::Rectangle,
                            &outline,
                            None,
                            eff_spacing,
                        );
                        let mut out = eval.format_callout(RoiKind::Rectangle, unit, "");
                        if !approx_tag.is_empty()
                            && let Some(first) = out.first_mut()
                        {
                            first.push_str(approx_tag);
                        }
                        out
                    };
                    let anchor = pos2(roi_rect.max_x() as f32, roi_rect.min_y() as f32);
                    draw_callout(s(anchor), &lines, roi_color, ckey);
                }
                Measure::Polygon(pts) => {
                    if pts.len() >= 3 {
                        let outline: Vec<RoiPoint> = pts
                            .iter()
                            .map(|p| RoiPoint::new(p.x as f64, p.y as f64))
                            .collect();
                        let scr_pts: Vec<Pos2> = pts.iter().copied().map(&s).collect();
                        painter.add(egui::Shape::closed_line(scr_pts, active_roi_stroke));
                        for &pt in pts {
                            painter.circle_filled(s(pt), 2.5, roi_color);
                            draw_handle(s(pt));
                        }
                        let sum = pts.iter().fold(Vec2::ZERO, |acc, p| acc + p.to_vec2());
                        draw_move_dot(s((sum / pts.len() as f32).to_pos2()));
                        let lines = if roi_stats_disabled {
                            vec!["ROI stats disabled (blended)".to_string()]
                        } else {
                            let eval = roi::evaluate_region_with_spacing(
                                f,
                                RoiKind::ClosedPolygon,
                                &outline,
                                None,
                                eff_spacing,
                            );
                            let mut out = eval.format_callout(RoiKind::ClosedPolygon, unit, "");
                            if !approx_tag.is_empty()
                                && let Some(first) = out.first_mut()
                            {
                                first.push_str(approx_tag);
                            }
                            out
                        };
                        draw_callout(s(pts[0]), &lines, roi_color, ckey);
                    }
                }
                Measure::OpenPolygon(pts) => {
                    if pts.len() >= 2 {
                        let scr_pts: Vec<Pos2> = pts.iter().copied().map(&s).collect();
                        painter.add(egui::Shape::line(scr_pts, active_stroke));
                        for &pt in pts {
                            painter.circle_filled(s(pt), 2.0, color);
                            draw_handle(s(pt));
                        }
                        draw_move_dot(s(pts[pts.len() / 2]));
                        let lines = vec![open_polygon_length_text(pts, eff_spacing)];
                        draw_callout(s(*pts.last().unwrap_or(&pts[0])), &lines, color, ckey);
                    }
                }
                Measure::Pencil(pts) => {
                    if pts.len() >= 2 {
                        let raw_outline: Vec<RoiPoint> = pts
                            .iter()
                            .map(|p| RoiPoint::new(p.x as f64, p.y as f64))
                            .collect();
                        let (smoothed, _) = RoiSpline::smooth(&raw_outline, 1.5);
                        let active_outline = if smoothed.len() >= 3 {
                            &smoothed
                        } else {
                            &raw_outline
                        };
                        let scr_pts: Vec<Pos2> = active_outline
                            .iter()
                            .map(|p| s(pos2(p.x as f32, p.y as f32)))
                            .collect();
                        painter.add(egui::Shape::closed_line(scr_pts, active_roi_stroke));
                        let sum = pts.iter().fold(Vec2::ZERO, |acc, p| acc + p.to_vec2());
                        draw_move_dot(s((sum / pts.len() as f32).to_pos2()));
                        if active_outline.len() >= 3 {
                            let lines = if roi_stats_disabled {
                                vec!["ROI stats disabled (blended)".to_string()]
                            } else {
                                let eval = roi::evaluate_region_with_spacing(
                                    f,
                                    RoiKind::Pencil,
                                    active_outline,
                                    None,
                                    eff_spacing,
                                );
                                let mut out = eval.format_callout(RoiKind::Pencil, unit, "");
                            if !approx_tag.is_empty()
                                && let Some(first) = out.first_mut()
                            {
                                first.push_str(approx_tag);
                            }
                            out
                            };
                            draw_callout(s(pts[0]), &lines, roi_color, ckey);
                        }
                    }
                }
                &Measure::Point(pt) => {
                    let sp = s(pt);
                    let r = 6.0;
                    painter.line_segment([sp - vec2(r, 0.0), sp + vec2(r, 0.0)], active_stroke);
                    painter.line_segment([sp - vec2(0.0, r), sp + vec2(0.0, r)], active_stroke);
                    painter.circle_stroke(sp, 3.0, active_stroke);
                    draw_handle(sp);
                    let lines = if roi_stats_disabled {
                        vec!["ROI stats disabled (blended)".to_string()]
                    } else {
                        let eval = roi::evaluate_point(f, RoiPoint::new(pt.x as f64, pt.y as f64));
                        eval.format_callout(RoiKind::Point, unit, "")
                    };
                    draw_callout(sp, &lines, color, ckey);
                }
                Measure::VolumeLength { a_lps, b_lps, .. } => {
                    if let Some(plane) = frame_plane.as_ref() {
                        let vol_len =
                            crate::roi::patient_space::RoiPatientSpaceLength::new(*a_lps, *b_lps);
                        let crossing = vol_len.crossing_on(plane, frame_slab);
                        if crossing.visible {
                            let sa = s(pos2(crossing.a[0] as f32, crossing.a[1] as f32));
                            let sb = s(pos2(crossing.b[0] as f32, crossing.b[1] as f32));
                            let guide_col = Color32::from_rgba_unmultiplied(
                                active_stroke.color.r(),
                                active_stroke.color.g(),
                                active_stroke.color.b(),
                                155,
                            );
                            Self::draw_dashed_line(painter, sa, sb, Stroke::new(1.3, guide_col));
                            if crossing.handle_a && crossing.handle_b {
                                painter.line_segment([sa, sb], active_stroke);
                            }
                            if crossing.handle_a {
                                painter.circle_filled(sa, 2.5, color);
                                draw_handle(sa);
                            } else {
                                painter.circle_stroke(sa, 3.0, Stroke::new(1.0, guide_col));
                            }
                            if crossing.handle_b {
                                painter.circle_filled(sb, 2.5, color);
                                draw_handle(sb);
                            } else {
                                painter.circle_stroke(sb, 3.0, Stroke::new(1.0, guide_col));
                            }
                            if crossing.crosses_plane && !crossing.handle_a && !crossing.handle_b {
                                let sc = s(pos2(
                                    crossing.intersection[0] as f32,
                                    crossing.intersection[1] as f32,
                                ));
                                let r = 4.0;
                                painter.add(egui::Shape::convex_polygon(
                                    vec![
                                        sc + vec2(0.0, -r),
                                        sc + vec2(r, 0.0),
                                        sc + vec2(0.0, r),
                                        sc + vec2(-r, 0.0),
                                    ],
                                    active_stroke.color,
                                    Stroke::new(0.8, Color32::BLACK),
                                ));
                            }
                            draw_move_dot(sa.lerp(sb, 0.5));
                            let mm = vol_len.distance_mm();
                            let cm = mm * 0.1;
                            let mut label = if mm >= 10.0 {
                                format!("{cm:.2} cm ({mm:.1} mm) [3D]")
                            } else {
                                format!("{mm:.2} mm [3D]")
                            };
                            if !approx_tag.is_empty() {
                                label.push_str(approx_tag);
                            }
                            draw_callout(sb, &[label], color, ckey);
                        }
                    }
                }
                Measure::VolumePath {
                    points_lps,
                    smoothed,
                    ..
                } => {
                    if let Some(plane) = frame_plane.as_ref() {
                        let path = crate::roi::patient_space::RoiPatientSpacePath::new(
                            points_lps.clone(),
                            *smoothed,
                        );
                        let curve = path.curve();
                        let app = crate::roi::patient_space::RoiPatientSpacePath::appearance(
                            &curve,
                            plane,
                            frame_slab,
                        );
                        if app.is_visible() {
                            let outline_scr: Vec<Pos2> = app
                                .outline
                                .iter()
                                .map(|p| s(pos2(p[0] as f32, p[1] as f32)))
                                .collect();
                            let guide_col = Color32::from_rgba_unmultiplied(
                                active_roi_stroke.color.r(),
                                active_roi_stroke.color.g(),
                                active_roi_stroke.color.b(),
                                120,
                            );
                            if outline_scr.len() >= 2 {
                                painter.add(egui::Shape::line(
                                    outline_scr.clone(),
                                    Stroke::new(1.1, guide_col),
                                ));
                            }
                            for run in &app.runs {
                                let run_scr: Vec<Pos2> = run
                                    .iter()
                                    .map(|p| s(pos2(p[0] as f32, p[1] as f32)))
                                    .collect();
                                if run_scr.len() >= 2 {
                                    painter.add(egui::Shape::line(run_scr, active_roi_stroke));
                                }
                            }
                            for &c in &app.crossings {
                                let sc = s(pos2(c[0] as f32, c[1] as f32));
                                let r = 3.5;
                                painter.add(egui::Shape::convex_polygon(
                                    vec![
                                        sc + vec2(0.0, -r),
                                        sc + vec2(r, 0.0),
                                        sc + vec2(0.0, r),
                                        sc + vec2(-r, 0.0),
                                    ],
                                    active_roi_stroke.color,
                                    Stroke::new(0.8, Color32::BLACK),
                                ));
                            }
                            for h in &app.handles {
                                let sh = s(pos2(h.point[0] as f32, h.point[1] as f32));
                                painter.circle_filled(sh, 2.5, roi_color);
                                draw_handle(sh);
                            }
                            if let Some(&mid) = outline_scr.get(outline_scr.len() / 2) {
                                draw_move_dot(mid);
                            }
                            let mm = curve.length_mm();
                            let cm = mm * 0.1;
                            let mut label = if mm >= 10.0 {
                                format!("{cm:.2} cm ({mm:.1} mm) [3D]")
                            } else {
                                format!("{mm:.2} mm [3D]")
                            };
                            if !approx_tag.is_empty() {
                                label.push_str(approx_tag);
                            }
                            let anchor = outline_scr.last().copied().unwrap_or(view.center());
                            draw_callout(anchor, &[label], roi_color, ckey);
                        }
                    }
                }
                Measure::Brush { name, mask, color: rgb } => {
                    if !mask.is_empty() {
                        let base_col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                        let fill_col = Color32::from_rgba_unmultiplied(
                            rgb[0],
                            rgb[1],
                            rgb[2],
                            if is_selected { 135 } else { 95 },
                        );
                        for (y, x0, x1) in mask.horizontal_runs() {
                            let p0 = s(pos2(x0 as f32, y as f32));
                            let p1 = s(pos2(x1 as f32, (y + 1) as f32));
                            let rect = Rect::from_two_pos(p0, p1);
                            painter.rect_filled(rect, 0.0, fill_col);
                        }
                        if is_selected {
                            let tl = s(pos2(mask.up_left_x as f32, mask.up_left_y as f32));
                            let br = s(pos2(
                                (mask.up_left_x + mask.width) as f32,
                                (mask.up_left_y + mask.height) as f32,
                            ));
                            painter.rect_stroke(
                                Rect::from_two_pos(tl, br),
                                1.0,
                                Stroke::new(1.2, base_col),
                                egui::StrokeKind::Outside,
                            );
                        }
                        if let Some(c) = mask.centroid() {
                            draw_move_dot(s(pos2(c[0], c[1])));
                        }
                        let (px_cnt, area_mm2, stats) = mask.evaluate_on_frame(f);
                        let mut lines = Vec::new();
                        let title = if name.trim().is_empty() { "Brush" } else { name.trim() };
                        if let Some(mm2) = area_mm2 {
                            let cm2 = mm2 / 100.0;
                            lines.push(format!("{title}: {cm2:.2} cm²{approx_tag}"));
                        } else {
                            lines.push(format!("{title}: {px_cnt} px"));
                        }
                        if !roi_stats_disabled
                            && let Some(st) = stats
                        {
                            lines.push(format!(
                                "Mean {:.1} · SD {:.1} {}",
                                st.mean, st.deviation, unit
                            ));
                            lines.push(format!(
                                "Min {:.0} · Max {:.0} {}",
                                st.minimum, st.maximum, unit
                            ));
                        }
                        if let Some(sum) =
                            self.mask_structure_summary_for_viewport(vp_idx, name, f)
                        {
                            lines.push(format!(
                                "3D Vol: {:.2} cm³ ({} sl)",
                                sum.volume_cm3, sum.slice_count
                            ));
                            lines.push(format!(
                                "3D Ø: {:.1} × {:.1} × {:.1} mm",
                                sum.diameters_mm[0], sum.diameters_mm[1], sum.diameters_mm[2]
                            ));
                        }
                        let anchor_px = mask
                            .centroid()
                            .map(|c| pos2(c[0], c[1]))
                            .unwrap_or_else(|| pos2(mask.up_left_x as f32, mask.up_left_y as f32));
                        draw_callout(s(anchor_px), &lines, base_col, ckey);
                    }
                }
            }
        }

        // Live circular cursor preview for Brush (solid; red when erasing) and Repulsor (amber).
        if vp_idx == self.active_viewport
            && matches!(self.tool, Tool::Brush | Tool::Repulsor)
            && let Some(hp) = self.hover_px
        {
            let center_scr = s(hp);
            let r_px = if self.tool == Tool::Brush {
                self.brush_radius
            } else {
                self.repulsor_radius
            };
            let edge_scr = s(pos2(hp.x + r_px, hp.y));
            let r_scr = center_scr.distance(edge_scr).max(2.0);
            let alt_held = painter.ctx().input(|i| i.modifiers.alt);
            let ring_col = if self.tool == Tool::Brush {
                if self.brush_erase || alt_held {
                    Color32::from_rgb(245, 95, 95)
                } else {
                    crate::ui::theme::accent_bright()
                }
            } else {
                Color32::from_rgb(245, 190, 65)
            };
            painter.circle_stroke(center_scr, r_scr, Stroke::new(1.5, ring_col));
            painter.circle_filled(center_scr, 1.5, ring_col);
        }

        if vp_idx == self.active_viewport && self.tool == Tool::CurvedPath && !self.drawing.is_empty() {
            let col = crate::ui::theme::accent_bright();
            let mut scr_pts: Vec<Pos2> = self.drawing.iter().copied().map(&s).collect();
            for &pt in &self.drawing {
                painter.circle_filled(s(pt), 3.0, col);
            }
            if let Some(hp) = self.hover_px {
                scr_pts.push(s(hp));
            }
            if scr_pts.len() >= 2 {
                painter.add(egui::Shape::line(scr_pts, Stroke::new(1.6, col)));
            }
        }

        if vp_idx == self.active_viewport
            && matches!(self.tool, Tool::Polygon | Tool::OpenPolygon)
            && !self.drawing.is_empty()
        {
            let use_lps = self.tool == Tool::OpenPolygon
                && !self.drawing_lps.is_empty()
                && frame_plane.is_some();
            let mut scr_pts: Vec<Pos2> = if use_lps
                && let Some(plane) = frame_plane.as_ref()
            {
                self.drawing_lps
                    .iter()
                    .map(|(lps, _)| {
                        let (px, _) = plane.project(*lps);
                        s(pos2(px[0] as f32, px[1] as f32))
                    })
                    .collect()
            } else {
                self.drawing.iter().copied().map(&s).collect()
            };
            for &pt in &scr_pts {
                painter.circle_filled(pt, 3.0, roi_color);
            }
            if let Some(hp) = self.hover_px {
                scr_pts.push(s(hp));
            }
            if scr_pts.len() >= 2 {
                painter.add(egui::Shape::line(scr_pts, roi_stroke));
            }
        }

        if vp_idx == self.active_viewport && self.tool == Tool::Angle {
            if let Some((a, v)) = self.angle_pending {
                painter.line_segment([s(a), s(v)], stroke);
                painter.circle_filled(s(a), 2.5, color);
                painter.circle_filled(s(v), 3.5, color);
                if let Some(b) = self.hover_px {
                    painter.line_segment([s(v), s(b)], stroke);
                    painter.circle_filled(s(b), 2.5, color);
                    if v.distance(b) > 1.0 {
                        let eval = roi::evaluate_angle(
                            f,
                            RoiPoint::new(a.x as f64, a.y as f64),
                            RoiPoint::new(v.x as f64, v.y as f64),
                            RoiPoint::new(b.x as f64, b.y as f64),
                        );
                        let lines = eval.format_callout(RoiKind::Angle, unit, "");
                        draw_callout(s(v), &lines, color, None);
                    }
                }
            } else if self.drawing.len() == 2 {
                let (a, v) = (self.drawing[0], self.drawing[1]);
                painter.line_segment([s(a), s(v)], stroke);
                painter.circle_filled(s(a), 2.5, color);
                painter.circle_filled(s(v), 3.0, color);
            } else if self.drawing.len() == 1 {
                let a = self.drawing[0];
                painter.circle_filled(s(a), 3.0, color);
                if let Some(v) = self.hover_px {
                    painter.line_segment([s(a), s(v)], stroke);
                    painter.circle_filled(s(v), 3.0, color);
                }
            }
        }
        if vp_idx == self.active_viewport && self.tool == Tool::CobbAngle {
            if let Some((a1, b1)) = self.cobb_pending {
                painter.line_segment([s(a1), s(b1)], stroke);
                painter.circle_filled(s(a1), 2.5, color);
                painter.circle_filled(s(b1), 2.5, color);
                if self.drawing.len() == 2 {
                    let (a2, b2) = (self.drawing[0], self.drawing[1]);
                    painter.line_segment([s(a2), s(b2)], stroke);
                    painter.circle_filled(s(a2), 2.5, color);
                    painter.circle_filled(s(b2), 2.5, color);
                    let eval = roi::evaluate_cobb_angle_with_spacing(
                        f,
                        RoiPoint::new(a1.x as f64, a1.y as f64),
                        RoiPoint::new(b1.x as f64, b1.y as f64),
                        RoiPoint::new(a2.x as f64, a2.y as f64),
                        RoiPoint::new(b2.x as f64, b2.y as f64),
                        eff_spacing,
                    );
                    let deg = eval.angle_deg.unwrap_or(0.0);
                    draw_callout(s(b2), &[format!("Cobb: {deg:.1}°")], color, None);
                } else if self.drawing.len() == 1 {
                    let a2 = self.drawing[0];
                    painter.circle_filled(s(a2), 3.0, color);
                    if let Some(b2) = self.hover_px {
                        painter.line_segment([s(a2), s(b2)], stroke);
                        painter.circle_filled(s(b2), 2.5, color);
                        if a2.distance(b2) > 1.0 {
                            let eval = roi::evaluate_cobb_angle_with_spacing(
                                f,
                                RoiPoint::new(a1.x as f64, a1.y as f64),
                                RoiPoint::new(b1.x as f64, b1.y as f64),
                                RoiPoint::new(a2.x as f64, a2.y as f64),
                                RoiPoint::new(b2.x as f64, b2.y as f64),
                                eff_spacing,
                            );
                            let deg = eval.angle_deg.unwrap_or(0.0);
                            draw_callout(s(b2), &[format!("Cobb: {deg:.1}°")], color, None);
                        }
                    }
                }
            } else if self.drawing.len() == 2 {
                let (a1, b1) = (self.drawing[0], self.drawing[1]);
                painter.line_segment([s(a1), s(b1)], stroke);
                painter.circle_filled(s(a1), 2.5, color);
                painter.circle_filled(s(b1), 2.5, color);
            } else if self.drawing.len() == 1 {
                let a1 = self.drawing[0];
                painter.circle_filled(s(a1), 3.0, color);
                if let Some(b1) = self.hover_px {
                    painter.line_segment([s(a1), s(b1)], stroke);
                    painter.circle_filled(s(b1), 2.5, color);
                }
            }
        }
        self.callout_hit_rects.extend(new_hit_rects);
        if let Some(slot) = self.viewport_callouts.get_mut(vp_idx) {
            *slot = shown_texts;
        }
    }

    pub(super) fn draw_overlay(
        &self,
        painter: &egui::Painter,
        vp_idx: usize,
        view: Rect,
        frame: Option<&Frame>,
    ) {
        let font = FontId::proportional(11.5);
        let pad = 10.0;
        let text = |pos: Pos2, align: Align2, s: String| {
            if s.is_empty() {
                return;
            }
            painter.text(
                pos + vec2(1.0, 1.0),
                align,
                &s,
                font.clone(),
                Color32::from_black_alpha(220),
            );
            painter.text(pos, align, s, font.clone(), Color32::from_gray(232));
        };

        let vp = &self.viewports[vp_idx];
        let minimal = self.annotation_level == AnnotationLevel::Minimal;
        let hide_phi = self.copy_anonymize_frame
            || matches!(
                self.annotation_level,
                AnnotationLevel::Anonymized | AnnotationLevel::Minimal
            );

        // Top-Left: Image dimensions, WL/WW (+ CLUT/Filter), and live cursor readout (OsiriX style)
        let mut tl = Vec::new();
        if let Some(f) = frame {
            if !minimal {
                tl.push(format!("{}: {} × {}", crate::i18n::l("Image size", "Tamaño de imagen"), f.width, f.height));
            }
            let w = self.effective_window(vp_idx, f);
            let digits = if w.width.abs() < 10.0 { 2 } else { 0 };
            let win_name = self.window_name(vp_idx, f);
            let preset_name = win_name.label();
            tl.push(format!(
                "WL: {:.*}  WW: {:.*}  ({})",
                digits, w.level, digits, w.width, preset_name
            ));
            if !minimal {
                if let Some(clut_name) = vp.active_clut_name() {
                    tl.push(format!("CLUT: {clut_name}"));
                }
                if let Some(conv_name) = vp
                    .convolution_idx
                    .and_then(|i| FACTORY_CONVOLUTIONS.get(i))
                    .map(|k| k.name)
                {
                    tl.push(format!("{}: {conv_name}", crate::i18n::l("Filter", "Filtro")));
                }
                if vp_idx == self.active_viewport
                    && let Some(hp) = self.hover_px
                {
                    let px = hp.x.round().clamp(0.0, (f.width.saturating_sub(1)) as f32) as u32;
                    let py = hp.y.round().clamp(0.0, (f.height.saturating_sub(1)) as f32) as u32;
                    if let Some(val) = f.value_at(px, py) {
                        tl.push(format!("X: {px} px  Y: {py} px  Val: {val}"));
                    }
                }
            }
        }
        if self.is_viewport_key_image(vp_idx) {
            tl.push(format!("★ {}", crate::i18n::l("KEY IMAGE", "IMAGEN CLAVE")));
        }
        text(view.left_top() + vec2(pad, pad), Align2::LEFT_TOP, tl.join("\n"));

        // Top-Right: Patient & Study / Series identity (PHI hidden in Anonymized / Ctrl+C; skipped in Minimal)
        if !minimal {
            if !hide_phi
                && let Some(study) = self.viewport_study(vp_idx)
            {
                let mut tr = vec![study.patient_name.clone()];
                let mut id_line = Vec::new();
                if !study.patient_id.is_empty() {
                    id_line.push(format!("ID: {}", study.patient_id));
                }
                if !study.birth_date.is_empty() {
                    id_line.push(format!(
                        "DOB: {}",
                        format_dob_with_age(&study.birth_date, &study.date)
                    ));
                }
                if !id_line.is_empty() {
                    tr.push(id_line.join("  "));
                }
                if !study.description.is_empty() {
                    tr.push(study.description.clone());
                }
                if let Some(series) = self.viewport_series(vp_idx) {
                    tr.push(format!(
                        "{} · Se {} · {}",
                        series.modality, series.number, series.description
                    ));
                }
                text(view.right_top() + vec2(-pad, pad), Align2::RIGHT_TOP, tr.join("\n"));
            } else if self.annotation_level == AnnotationLevel::Anonymized && !self.copy_anonymize_frame {
                let mut tr = vec![format!("[{}]", crate::i18n::l("ANONYMIZED", "ANONIMIZADO"))];
                if let Some(series) = self.viewport_series(vp_idx) {
                    tr.push(format!(
                        "{} · Se {} · {}",
                        series.modality, series.number, series.description
                    ));
                }
                text(view.right_top() + vec2(-pad, pad), Align2::RIGHT_TOP, tr.join("\n"));
            }
        }

        // Bottom-Left: Slice index, MPR/Slab, Thickness/Location, Zoom & presentation flags
        let slice_count = self.viewport_slice_count(vp_idx);
        let mut bl = vec![format!("Im: {} / {}", vp.slice + 1, slice_count)];
        if !minimal {
            if vp.mpr_enabled {
                let slab_info = vp
                    .mpr_plane
                    .as_ref()
                    .filter(|p| p.slab_mode != SlabMode::Thin)
                    .map(|p| {
                        format!(
                            " · {} {:.1} mm",
                            crate::ui::toolbar::slab_label(p.slab_mode, self.lang),
                            p.slab_thickness_mm
                        )
                    })
                    .unwrap_or_default();
                // "Locked" only for a pair aligned by hand with the active viewport; the
                // alignment state itself is shown at the top of the follower viewport.
                let locked = self.tiling.cell_count() > 1
                    && vp.selected.is_some_and(|sel| {
                        self.viewports
                            .get(self.active_viewport)
                            .and_then(|a| a.selected)
                            .is_some_and(|lead| lead != sel && self.locked_pairs.contains(&(lead, sel)))
                    });
                if locked {
                    let lbl = crate::i18n::l("locked", "fijado");
                    bl.push(format!("3D MPR{slab_info} · {lbl}"));
                } else {
                    bl.push(format!("3D MPR{slab_info}"));
                }
            }
            if let Some(f) = frame {
                let loc = f.slice_location.or_else(|| {
                    self.viewport_series(vp_idx)
                        .and_then(|s| s.slices.get(vp.slice))
                        .and_then(|sr| sr.slice_location)
                });
                let mut geom_parts = Vec::new();
                if let Some(t) = f.slice_thickness {
                    geom_parts.push(format!("Thk: {t:.1} mm"));
                }
                if let Some(loc) = loc {
                    geom_parts.push(format!("Loc: {loc:.2} mm"));
                }
                if !geom_parts.is_empty() {
                    bl.push(geom_parts.join("  "));
                }
                if let Some(scale) = self.effective_scale_basis(vp_idx, f).corner_text() {
                    bl.push(scale);
                }
            }
        }
        let mut view_flags = vec![format!("{}: {:.0}%", crate::i18n::l("Zoom", "Zoom"), vp.zoom * 100.0)];
        // Whole degrees, 0–359 (359.7° reads as 0°, not 360°).
        let rot_deg = (vp.rotation.round() as i32).rem_euclid(360);
        if rot_deg != 0 {
            view_flags.push(format!("{}: {rot_deg}°", crate::i18n::l("Rot", "Rot")));
        }
        if !minimal {
            if vp.effective_invert() {
                view_flags.push(crate::i18n::l("Inverted", "Invertido").into());
            }
            if frame.is_some_and(|f| f.voi_lut_applied) {
                view_flags.push("VOI LUT".into());
            }
        }
        bl.push(view_flags.join("  "));
        text(
            view.left_bottom() + vec2(pad, -pad),
            Align2::LEFT_BOTTOM,
            bl.join("\n"),
        );

        // Bottom-Right: Acquisition date & application stamp (hidden in Minimal)
        if !minimal {
            let mut br = Vec::new();
            if !hide_phi
                && let Some(study) = self.viewport_study(vp_idx)
                && !study.date.is_empty()
            {
                br.push(study.date.clone());
            }
            br.push("SekhmetX".into());
            text(
                view.right_bottom() + vec2(-pad, -pad),
                Align2::RIGHT_BOTTOM,
                br.join("\n"),
            );
        }
    }
}

fn parse_dicom_ymd(s: &str) -> Option<(i32, u32, u32)> {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 8 {
        return None;
    }
    let y: i32 = digits[0..4].parse().ok()?;
    let m: u32 = digits[4..6].parse().ok()?;
    let d: u32 = digits[6..8].parse().ok()?;
    if (1900..=2100).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d) {
        Some((y, m, d))
    } else {
        None
    }
}

fn ymd_to_days(y: i32, m: u32, d: u32) -> i64 {
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64
}

fn current_utc_ymd() -> (i32, u32, u32) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let z = secs / 86_400 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let year = (y + i64::from(m <= 2)) as i32;
    (year, m, d)
}

/// Patient age at `ref_date` (or today if missing) in days, for accurate numeric sorting.
pub(crate) fn patient_age_days(dob: &str, ref_date: &str) -> Option<i64> {
    let (dy, dm, dd) = parse_dicom_ymd(dob)?;
    let (ry, rm, rd) = parse_dicom_ymd(ref_date).unwrap_or_else(current_utc_ymd);
    let days = ymd_to_days(ry, rm, rd) - ymd_to_days(dy, dm, dd);
    if (0..=48_000).contains(&days) { Some(days) } else { None }
}

/// Compact clinical age label (`56y`, `8m`, `14d`) at `ref_date`, or `""` when unknown.
pub(crate) fn format_patient_age(dob: &str, ref_date: &str) -> String {
    let Some((dy, dm, dd)) = parse_dicom_ymd(dob) else {
        return String::new();
    };
    let (ry, rm, rd) = parse_dicom_ymd(ref_date).unwrap_or_else(current_utc_ymd);
    let days = ymd_to_days(ry, rm, rd) - ymd_to_days(dy, dm, dd);
    if !(0..=48_000).contains(&days) {
        return String::new();
    }
    let mut years = ry - dy;
    if (rm, rd) < (dm, dd) {
        years -= 1;
    }
    if years >= 2 {
        format!("{years}y")
    } else if days >= 60 {
        let months = (days / 30).max(1);
        format!("{months}m")
    } else {
        format!("{days}d")
    }
}

pub(crate) fn format_dob_with_age(dob: &str, ref_date: &str) -> String {
    let age = format_patient_age(dob, ref_date);
    if age.is_empty() {
        dob.to_string()
    } else {
        format!("{dob} ({age})")
    }
}

/// The length of an open polygon along its vertices: "x.xx cm (y.y mm)" with
/// a pixel spacing `(row, column)`, else pixels; like a length measurement.
pub(super) fn open_polygon_length_text(pts: &[Pos2], spacing: Option<(f64, f64)>) -> String {
    let (row, col) = spacing.unwrap_or((0.0, 0.0));
    let calibrated = spacing.is_some();
    let len: f64 = pts
        .windows(2)
        .map(|w| {
            let dx = (w[1].x - w[0].x) as f64;
            let dy = (w[1].y - w[0].y) as f64;
            if calibrated { (dx * col).hypot(dy * row) } else { dx.hypot(dy) }
        })
        .sum();
    if !calibrated {
        format!("{len:.1} px")
    } else if len >= 10.0 {
        format!("{:.2} cm ({len:.1} mm)", len / 10.0)
    } else {
        format!("{len:.2} mm")
    }
}

#[cfg(test)]
mod open_polygon_tests {
    use super::*;

    #[test]
    fn length_runs_along_the_path() {
        // An L: 30 px across then 40 px down, at 0.5 mm per pixel = 35 mm.
        let pts = [pos2(0.0, 0.0), pos2(30.0, 0.0), pos2(30.0, 40.0)];
        assert_eq!(open_polygon_length_text(&pts, Some((0.5, 0.5))), "3.50 cm (35.0 mm)");
        assert_eq!(open_polygon_length_text(&pts, None), "70.0 px");
        // Different row and column spacing.
        let v = [pos2(0.0, 0.0), pos2(0.0, 10.0)];
        assert_eq!(open_polygon_length_text(&v, Some((0.3, 1.0))), "3.00 mm");
    }

    #[test]
    fn patient_age_formatting_and_sorting() {
        assert_eq!(format_patient_age("1970-01-01", "2026-10-15"), "56y");
        assert_eq!(format_patient_age("2026-02-10", "2026-10-15"), "8m");
        assert_eq!(format_patient_age("2026-10-01", "2026-10-15"), "14d");
        assert_eq!(format_patient_age("", "2026-10-15"), "");
        assert!(patient_age_days("1970-01-01", "2026-10-15") > patient_age_days("1995-05-05", "2026-10-15"));
    }
}
