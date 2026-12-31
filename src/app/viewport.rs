use super::*;

impl ViewerApp {
    pub(super) fn viewport_grid(&mut self, ui: &mut egui::Ui) {
        let full_rect = ui.available_rect_before_wrap();
        let rows = self.tiling.rows.max(1);
        let cols = self.tiling.columns.max(1);

        self.cursor_info = None;
        std::mem::swap(&mut self.callout_hit_rects, &mut self.prev_callout_hit_rects);
        self.callout_hit_rects.clear();
        if let Some(max_idx) = self.maximized_viewport
            && max_idx < rows * cols
        {
            self.render_single_viewport(ui, max_idx, full_rect.shrink(1.0));
            return;
        }
        let cell_w = full_rect.width() / cols as f32;
        let cell_h = full_rect.height() / rows as f32;

        for r in 0..rows {
            for c in 0..cols {
                let vp_idx = r * cols + c;
                let min = pos2(
                    full_rect.min.x + c as f32 * cell_w,
                    full_rect.min.y + r as f32 * cell_h,
                );
                let max = pos2(min.x + cell_w, min.y + cell_h);
                let cell_rect = Rect::from_min_max(min, max).shrink(1.0);
                self.render_single_viewport(ui, vp_idx, cell_rect);
            }
        }
    }

    pub(super) fn image_rect(&self, vp_idx: usize, view: Rect, f: &Frame) -> Rect {
        let vp = &self.viewports[vp_idx];
        let (rs, cs) = f.spacing.unwrap_or((1.0, 1.0));
        let m = rs.min(cs).max(1e-6);
        let mut w = f.width as f32 * (cs / m) as f32;
        let mut h = f.height as f32 * (rs / m) as f32;
        // Swap aspect ratio when rotated near 90° or 270°.
        let rot = vp.rotation.rem_euclid(180.0);
        if (45.0..135.0).contains(&rot) {
            std::mem::swap(&mut w, &mut h);
        }
        let fit = (view.width() / w).min(view.height() / h);
        Rect::from_center_size(view.center() + vp.pan, vec2(w, h) * fit * vp.zoom)
    }

    /// Maps a screen position inside `img` to unrotated image pixel coordinates `(0..width, 0..height)`.
    pub(super) fn screen_to_pixel(&self, vp_idx: usize, img: Rect, f: &Frame, p: Pos2) -> Pos2 {
        let vp = &self.viewports[vp_idx];
        let rel_x = (p.x - img.min.x) / img.width().max(1.0);
        let rel_y = (p.y - img.min.y) / img.height().max(1.0);
        let uv_map = QuadUvMapping::from_orientation(vp.rotation, vp.x_flipped, vp.y_flipped);
        let tc_x = uv_map.origin[0] + rel_x * uv_map.u[0] + rel_y * uv_map.v[0];
        let tc_y = uv_map.origin[1] + rel_x * uv_map.u[1] + rel_y * uv_map.v[1];
        pos2(tc_x * f.width as f32, tc_y * f.height as f32)
    }

    /// Maps unrotated image pixel coordinates `(0..width, 0..height)` to screen coordinates inside `img`.
    pub(super) fn pixel_to_screen(&self, vp_idx: usize, img: Rect, f: &Frame, p: Pos2) -> Pos2 {
        let vp = &self.viewports[vp_idx];
        let dx = (p.x / f.width.max(1) as f32) - 0.5;
        let dy = (p.y / f.height.max(1) as f32) - 0.5;
        let rad = (vp.rotation as f64) * std::f64::consts::PI / 180.0;
        let c = rad.cos() as f32;
        let s = rad.sin() as f32;
        let mut rx = dx * c - dy * s;
        let mut ry = dx * s + dy * c;
        if vp.x_flipped {
            rx = -rx;
        }
        if vp.y_flipped {
            ry = -ry;
        }
        pos2(
            img.min.x + (rx + 0.5) * img.width(),
            img.min.y + (ry + 0.5) * img.height(),
        )
    }

    pub(super) fn viewport_scrubber_rects(view: Rect, slice_count: usize) -> Option<(Rect, Rect, Rect, Rect)> {
        if slice_count <= 1 || view.width() < 220.0 || view.height() < 140.0 {
            return None;
        }
        let bar_w = (view.width() * 0.44).clamp(160.0, 320.0);
        // Sits above the bottom ruler (drawn at the very edge) so the two never overlap.
        let bar_h = 20.0;
        let bar_rect = Rect::from_center_size(
            pos2(view.center().x, view.bottom() - 24.0),
            vec2(bar_w, bar_h),
        );
        let prev_rect = Rect::from_min_size(bar_rect.min + vec2(3.0, 2.0), vec2(20.0, bar_h - 4.0));
        let next_rect = Rect::from_min_size(
            pos2(bar_rect.max.x - 23.0, bar_rect.min.y + 2.0),
            vec2(20.0, bar_h - 4.0),
        );
        let track_rect = Rect::from_min_max(
            pos2(prev_rect.max.x + 6.0, bar_rect.min.y + 4.0),
            pos2(next_rect.min.x - 6.0, bar_rect.max.y - 4.0),
        );
        Some((bar_rect, prev_rect, track_rect, next_rect))
    }

    fn render_single_viewport(&mut self, ui: &mut egui::Ui, vp_idx: usize, view: Rect) {
        if let Some(slot) = self.viewport_rects.get_mut(vp_idx) {
            *slot = view;
        }
        let response = ui.allocate_rect(view, Sense::click_and_drag());
        if (response.clicked() || response.drag_started() || response.secondary_clicked())
            && self.active_viewport != vp_idx {
                self.active_viewport = vp_idx;
                self.drawing.clear();
                self.angle_pending = None;
            }

        let painter = ui.painter_at(view);
        painter.rect_filled(view, 0.0, Color32::BLACK);

        if self.viewport_series(vp_idx).is_none() {
            let tr = crate::i18n::tr(self.lang);
            let text = if self.scan.is_some() {
                tr.indexing_short
            } else if vp_idx == 0 {
                tr.drop_hint
            } else {
                tr.assign_vp_hint
            };
            painter.text(
                view.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(15.0),
                Color32::GRAY,
            );
            self.draw_viewport_border(&painter, vp_idx, view);
            self.handle_series_drop(ui, &painter, vp_idx, view);
            return;
        }

        self.handle_wheel(ui, vp_idx, &response);

        let slice_count = self.viewport_slice_count(vp_idx);
        let scrubber = Self::viewport_scrubber_rects(view, slice_count);
        let press_origin = ui.input(|i| i.pointer.press_origin());
        let interact_pos = response.interact_pointer_pos();
        let on_scrubber = scrubber.is_some_and(|(bar, _, _, _)| {
            press_origin.is_some_and(|p| bar.contains(p))
                || (response.clicked() && interact_pos.is_some_and(|p| bar.contains(p)))
        });

        if on_scrubber
            && let Some((_, prev_r, track_r, next_r)) = scrubber {
                if response.clicked() {
                    if let Some(pos) = interact_pos {
                        if prev_r.contains(pos) {
                            self.step_viewport_slice(vp_idx, -1);
                        } else if next_r.contains(pos) {
                            self.step_viewport_slice(vp_idx, 1);
                        } else if track_r.expand(4.0).contains(pos) {
                            let t = ((pos.x - track_r.min.x) / track_r.width().max(1.0)).clamp(0.0, 1.0);
                            let idx = (t * (slice_count.saturating_sub(1)) as f32).round() as isize;
                            self.set_viewport_slice(vp_idx, idx, true);
                        }
                    }
                } else if (response.dragged_by(egui::PointerButton::Primary)
                    || response.drag_started())
                    && press_origin.is_some_and(|p| track_r.expand(6.0).contains(p))
                    && let Some(pos) = interact_pos {
                        let t = ((pos.x - track_r.min.x) / track_r.width().max(1.0)).clamp(0.0, 1.0);
                        let idx = (t * (slice_count.saturating_sub(1)) as f32).round() as isize;
                        self.set_viewport_slice(vp_idx, idx, true);
                    }
            }

        if self.viewports[vp_idx].vr_enabled
            && let Some(vol) = self.viewport_volume(vp_idx).cloned()
        {
            self.render_vr_viewport(ui, &painter, vp_idx, view, &response, vol);
            return;
        }

        if self.viewports[vp_idx].mosaic_grid > 1
            && slice_count > 1
            && !self.viewports[vp_idx].mpr_enabled
        {
            self.render_mosaic_viewport(ui, &painter, vp_idx, view, &response, slice_count);
            return;
        }

        let mut gpu_mpr = self.mpr_gpu_target(vp_idx);
        let mpr_pair = if gpu_mpr.is_none() {
            self.ensure_mpr_frame(vp_idx)
        } else {
            None
        };
        let cur_slice = self.viewports[vp_idx].slice;
        let cur_key = mpr_pair
            .as_ref()
            .map(|(_, k)| *k)
            .or_else(|| self.viewport_slice_key(vp_idx, cur_slice));
        let frame_opt = gpu_mpr
            .as_ref()
            .map(|(_, _, f)| f.clone())
            .or_else(|| mpr_pair.map(|(f, _)| f))
            .or_else(|| self.viewport_frame(vp_idx).cloned());
        let Some(mut frame) = frame_opt else {
            if self.render_sr_or_gsps_viewport(ui, vp_idx, view) {
                if self.show_annotations {
                    self.draw_overlay(&painter, vp_idx, view, None);
                }
                self.draw_scrubber_bar(ui, &painter, vp_idx, view);
                self.draw_viewport_border(&painter, vp_idx, view);
                return;
            }
            let text = match cur_key.and_then(|k| self.failed.get(&k)) {
                Some(err) => format!("Could not display this image:\n{err}"),
                None => "Loading…".to_string(),
            };
            // Keep showing the previous image while the next slice decodes.
            if let Some((prev, key)) = self.viewports[vp_idx].last_gpu.clone() {
                let r = self.image_rect(vp_idx, view, &prev);
                let w = self.effective_window(vp_idx, &prev);
                painter.add(
                    self.gpu_callback(ui, vp_idx, prev, key, r, w)
                        .into_shape(view),
                );
            } else if let Some(tex) = &self.viewports[vp_idx].texture {
                painter.image(
                    tex.id(),
                    view,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::from_gray(160),
                );
            }
            painter.text(
                view.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(15.0),
                Color32::LIGHT_GRAY,
            );
            if self.show_annotations {
                self.draw_overlay(&painter, vp_idx, view, None);
            }
            self.draw_scrubber_bar(ui, &painter, vp_idx, view);
            self.draw_viewport_border(&painter, vp_idx, view);
            return;
        };

        let mut cur_key = cur_key;
        if !on_scrubber {
            if self.callout_drag.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            } else if ui
                .input(|i| i.pointer.hover_pos())
                .is_some_and(|hp| self.prev_callout_hit_rects.iter().any(|(_, r)| r.expand(3.0).contains(hp)))
            {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            let mut callout_consumed = false;
            if response.drag_started_by(egui::PointerButton::Primary)
                && let Some(pos) = press_origin
                && let Some((ckey, _)) = self
                    .prev_callout_hit_rects
                    .iter()
                    .rev()
                    .find(|(_, r)| r.expand(3.0).contains(pos))
                    .cloned()
            {
                self.callout_drag = Some((ckey, pos));
                callout_consumed = true;
            }
            if let Some((ckey, last_p)) = self.callout_drag.clone() {
                if response.dragged_by(egui::PointerButton::Primary) {
                    if let Some(cur_p) = interact_pos {
                        let delta = cur_p - last_p;
                        *self.roi_callout_offsets.entry(ckey.clone()).or_insert(Vec2::ZERO) += delta;
                        self.callout_drag = Some((ckey, cur_p));
                    }
                    callout_consumed = true;
                } else if ui.input(|i| i.pointer.any_released()) {
                    self.callout_drag = None;
                }
            }
            let consumed = callout_consumed
                || self.handle_ortho_crosshair_drag(vp_idx, &response, view, &frame);
            if !consumed {
                self.handle_drag(vp_idx, &response, view, &frame);
            }
            if !consumed
                && response.double_clicked_by(egui::PointerButton::Primary)
                && self.arrow_edit_target.is_none()
                && !self.ortho_mpr_active
                && (self.tiling.cell_count() > 1 || self.maximized_viewport.is_some())
            {
                self.active_viewport = vp_idx;
                self.maximized_viewport = if self.maximized_viewport == Some(vp_idx) {
                    None
                } else {
                    Some(vp_idx)
                };
            }
            if gpu_mpr.is_some() {
                gpu_mpr = self.mpr_gpu_target(vp_idx);
                if let Some((_, _, ref updated_f)) = gpu_mpr {
                    frame = updated_f.clone();
                }
            } else if let Some((updated_f, updated_k)) = self.ensure_mpr_frame(vp_idx) {
                frame = updated_f;
                cur_key = Some(updated_k);
            }
        }

        // Preserve the unconvolved source frame for pixel value readout & ROI statistics
        // (matching IsiX DCMPix+DisplaySource: convolution is presentation-only).
        let source_frame = frame.clone();

        // Apply 2D Spatial Convolution Filter if active on this viewport (cached per slice & filter).
        if let (Some(conv_idx), Some(base_key)) = (self.viewports[vp_idx].convolution_idx, cur_key)
            && let Some(kernel_def) = FACTORY_CONVOLUTIONS.get(conv_idx) {
                let hit = self
                    .viewports[vp_idx]
                    .conv_cached
                    .as_ref()
                    .filter(|(k, c_idx, _, _)| *k == base_key && *c_idx == conv_idx)
                    .map(|(_, _, cf, ck)| (cf.clone(), *ck));
                if let Some((cf, ck)) = hit {
                    frame = cf;
                    cur_key = Some(ck);
                } else {
                    let conv = kernel_def.to_convolution();
                    let cf = Arc::new(frame.with_convolution(&conv));
                    let mut ck = base_key;
                    ck.slice ^= (conv_idx + 1) << 24;
                    self.viewports[vp_idx].conv_cached =
                        Some((base_key, conv_idx, cf.clone(), ck));
                    frame = cf;
                    cur_key = Some(ck);
                }
            }

        let window = self.effective_window(vp_idx, &frame);
        let img = self.image_rect(vp_idx, view, &frame);
        if let Some(slot) = self.viewport_mm_per_px.get_mut(vp_idx) {
            *slot = frame.spacing.and_then(|(_rs, cs)| {
                // Millimetres per screen pixel at zoom 1, along an image row
                // (on screen vertically when the image is turned 90°).
                let zoom = self.viewports[vp_idx].zoom.max(1e-6);
                let rot = self.viewports[vp_idx].rotation.rem_euclid(180.0);
                let screen_len = if (45.0..135.0).contains(&rot) { img.height() } else { img.width() };
                let screen_per_col = screen_len / frame.width.max(1) as f32;
                (screen_per_col > 0.0).then_some(cs as f32 / screen_per_col * zoom)
            });
        }
        let mut loupe_key = None;
        if let Some((ref gpu_vol, ref gpu_geom, _)) = gpu_mpr {
            painter.add(
                self.gpu_mpr_callback(ui, vp_idx, gpu_vol.clone(), gpu_geom.clone(), img, window, frame.inverts)
                    .into_shape(view),
            );
        } else {
            let on_gpu = self.gpu.is_some_and(|g| {
                matches!(frame.pixels, crate::frame::Pixels::Gray(_))
                    && frame.width <= g.max_texture
                    && frame.height <= g.max_texture
            });
            if let (true, Some(key)) = (on_gpu, cur_key) {
                painter.add(
                    self.gpu_callback(ui, vp_idx, frame.clone(), key, img, window)
                        .into_shape(view),
                );
                loupe_key = Some(key);
                self.viewports[vp_idx].last_gpu = Some((frame.clone(), key));
            } else if let Some(key) = cur_key {
                self.draw_on_cpu(ui, vp_idx, &painter, &frame, key, img, window);
            }
        }

        let fused_frame_opt = self.draw_fusion_overlay(ui, &painter, vp_idx, view, img, &frame);

        // TotalSegmentator / AI Anatomy Study Mode overlay & hover anatomy badge
        // Works on 2D, in-place 3D MPR (Axial/Coronal/Sagittal/Oblique), AND 3-pane Orthogonal MPR!
        if self.anatomy_visible
            && !self.viewports[vp_idx].vr_enabled
            && let Some(vp_sel) = self.viewports[vp_idx].selected
            && self.anatomy_overlay.as_ref().is_some_and(|ov| {
                ov.series_key == vp_sel
                    || (ov.lps_to_ijk.is_some()
                        && frame.is_3d_plane
                        && ov.series_key.0 == vp_sel.0)
            })
        {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            cur_slice.hash(&mut h);
            frame.width.hash(&mut h);
            frame.height.hash(&mut h);
            if let Some(o) = frame.origin {
                for v in o {
                    v.to_bits().hash(&mut h);
                }
            }
            for v in frame.orientation {
                v.to_bits().hash(&mut h);
            }
            if let Some((rs, cs)) = frame.spacing {
                rs.to_bits().hash(&mut h);
                cs.to_bits().hash(&mut h);
            }
            let plane_hash = h.finish();

            let need_tex = self
                .anatomy_slice_tex
                .get(&vp_idx)
                .is_none_or(|(ph, r, _)| *ph != plane_hash || *r != self.anatomy_rev);
            if need_tex {
                let (w, h, rgba) = {
                    let ov = self.anatomy_overlay.as_ref().unwrap();
                    ov.render_frame_rgba(&frame, cur_slice, self.anatomy_opacity)
                };
                let cimg = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                let tex = ui.ctx().load_texture(
                    format!("sekhmetx-anatomy-overlay-{vp_idx}"),
                    cimg,
                    egui::TextureOptions::NEAREST,
                );
                self.anatomy_slice_tex
                    .insert(vp_idx, (plane_hash, self.anatomy_rev, tex));
            }
            if let Some((_, _, tex)) = self.anatomy_slice_tex.get(&vp_idx) {
                painter.with_clip_rect(view).image(
                    tex.id(),
                    img,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            if let Some(p) = response.hover_pos() {
                let px = self.screen_to_pixel(vp_idx, img, &frame, p);
                if px.x >= 0.0
                    && px.y >= 0.0
                    && let Some(ref ov) = self.anatomy_overlay
                    && let Some(st) = ov.structure_at_frame(&frame, px.x, px.y, cur_slice)
                {
                    let label = format!("{}  ({:.1} cm³)", st.name, st.volume_cm3);
                    let font = FontId::proportional(13.0);
                    let galley = painter.layout_no_wrap(label, font, Color32::WHITE);
                    let pad = vec2(10.0, 4.0);
                    let pill = Rect::from_center_size(
                        pos2(view.center().x, view.min.y + 22.0),
                        galley.size() + pad * 2.0,
                    );
                    let sw = Color32::from_rgb(st.color[0], st.color[1], st.color[2]);
                    painter.rect_filled(
                        pill,
                        6.0,
                        Color32::from_rgba_unmultiplied(14, 18, 26, 220),
                    );
                    painter.rect_stroke(pill, 6.0, Stroke::new(1.5, sw), egui::StrokeKind::Inside);
                    painter.galley(pill.min + pad, galley, Color32::WHITE);
                }
            }
        }

        // Live cursor readout with calibrated HU / SUV / pixel value and 3D patient coordinates.
        if let Some(p) = response.hover_pos() {
            let px = self.screen_to_pixel(vp_idx, img, &frame, p);
            if vp_idx == self.active_viewport {
                self.hover_px = Some(px);
            }
            if px.x >= 0.0 && px.y >= 0.0 {
                let (x, y) = (px.x as u32, px.y as u32);
                let val_str_opt = if let Some((ref gpu_vol, ref gpu_geom, _)) = gpu_mpr {
                    gpu_vol.sample_plane_at(gpu_geom, px.x as f64, px.y as f64).map(|v| {
                        if let Some(f) = gpu_vol.suv_factor {
                            format!("{:.2} SUV", (v as f64) * f)
                        } else {
                            let unit = gpu_vol.value_unit;
                            if unit.is_empty() {
                                format!("{v:.1}")
                            } else {
                                format!("{v:.1} {unit}")
                            }
                        }
                    })
                } else {
                    source_frame.value_at(x, y)
                };
                if let Some(val_str) = val_str_opt {
                    let lps_opt = source_frame.patient_coords_at(px.x as f64, px.y as f64);
                    let fused_str = fused_frame_opt
                        .as_ref()
                        .and_then(|ff| {
                            let (fx, fy) = if let (Some(lps), Some(f_orig), Some((f_row, f_col))) =
                                (lps_opt, ff.origin, ff.spacing)
                                && ff.is_3d_plane
                            {
                                let rel = [lps[0] - f_orig[0], lps[1] - f_orig[1], lps[2] - f_orig[2]];
                                let o = &ff.orientation;
                                let u = (rel[0] * o[0] + rel[1] * o[1] + rel[2] * o[2]) / f_col;
                                let v = (rel[0] * o[3] + rel[1] * o[4] + rel[2] * o[5]) / f_row;
                                (u.round() as i32, v.round() as i32)
                            } else {
                                let u = (px.x as f64 / frame.width.max(1) as f64) * ff.width as f64;
                                let v = (px.y as f64 / frame.height.max(1) as f64) * ff.height as f64;
                                (u.floor() as i32, v.floor() as i32)
                            };
                            if fx >= 0 && fy >= 0 {
                                ff.value_at(fx as u32, fy as u32)
                                    .map(|v| format!("   Fusion: {v}"))
                            } else {
                                None
                            }
                        })
                        .unwrap_or_default();
                    let coords_3d = lps_opt
                        .map(|[cx, cy, cz]| format!("   XYZ: ({cx:.1}, {cy:.1}, {cz:.1}) mm"))
                        .unwrap_or_default();
                    self.cursor_info =
                        Some(format!("X: {x}  Y: {y}   Val: {val_str}{fused_str}{coords_3d}"));
                }
            }
        } else if vp_idx == self.active_viewport {
            self.hover_px = None;
        }

        if self.ortho_mpr_active && vp_idx < 3 {
            self.draw_ortho_crosshairs(&painter, vp_idx, view, img, &frame);
        } else if self.show_reference_lines && self.tiling.cell_count() > 1 {
            self.draw_reference_lines(&painter, vp_idx, img, &frame);
        }
        // Draw 3D Slicer-inspired persistent 3D Landmarks projected onto this 2D/MPR slice
        if let Some((si, _)) = self.viewports[vp_idx].selected
            && let Some(suid) = self.study_at(si).map(|s| s.uid.as_str())
            && frame.is_3d_plane
            && let (Some(origin), Some((rs, cs))) = (frame.origin, frame.spacing)
        {
            let o = frame.orientation;
            let normal = crate::volume::cross3([o[0], o[1], o[2]], [o[3], o[4], o[5]]);
            let clipped = painter.with_clip_rect(view);
            for m in &self.markups_3d {
                if m.study_uid != suid {
                    continue;
                }
                let rel = sub3(m.lps, origin);
                let dz = dot3(rel, normal).abs();
                if dz > 6.0 {
                    continue;
                }
                let px = pos2(
                    (dot3(rel, [o[0], o[1], o[2]]) / cs) as f32,
                    (dot3(rel, [o[3], o[4], o[5]]) / rs) as f32,
                );
                let sp = self.pixel_to_screen(vp_idx, img, &frame, px);
                let col = Color32::from_rgb(m.color[0], m.color[1], m.color[2]);
                if dz <= 2.0 {
                    clipped.circle_filled(sp, 4.0, col);
                    clipped.circle_stroke(sp, 7.0, Stroke::new(1.5, Color32::WHITE));
                    clipped.text(
                        sp + vec2(9.0, -9.0),
                        Align2::LEFT_BOTTOM,
                        &m.label,
                        FontId::proportional(12.0),
                        col,
                    );
                } else {
                    clipped.circle_stroke(sp, 6.0, Stroke::new(1.2, col.gamma_multiply(0.55)));
                }
            }
        }
        if let Some((a_vp, anchor_pos, _)) = self.orbit_anchor
            && a_vp == vp_idx {
                let clipped = painter.with_clip_rect(view);
                let col = Color32::from_rgb(255, 200, 75);
                clipped.circle_stroke(anchor_pos, 10.0, Stroke::new(1.5, col));
                clipped.circle_filled(anchor_pos, 2.5, col);
                clipped.line_segment(
                    [pos2(anchor_pos.x - 14.0, anchor_pos.y), pos2(anchor_pos.x + 14.0, anchor_pos.y)],
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 200, 75, 160)),
                );
                clipped.line_segment(
                    [pos2(anchor_pos.x, anchor_pos.y - 14.0), pos2(anchor_pos.x, anchor_pos.y + 14.0)],
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 200, 75, 160)),
                );
                if let Some(cur) = response.interact_pointer_pos() {
                    clipped.line_segment(
                        [anchor_pos, cur],
                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 200, 75, 140)),
                    );
                }
            }

        let unverified_geom = self.viewports.get(vp_idx).is_some_and(|v| v.mpr_enabled)
            && self
                .viewport_volume(vp_idx)
                .is_some_and(|v| !v.geometry_verified);
        if unverified_geom {
            let warn = crate::i18n::l("⚠ Irregular 3D geometry — measurements are approximate", "⚠ Geometría 3D irregular — mediciones aproximadas");
            painter.text(
                pos2(view.center().x, view.max.y - 26.0),
                Align2::CENTER_BOTTOM,
                warn,
                FontId::proportional(11.5),
                Color32::from_rgb(255, 195, 80),
            );
        }
        if self.tiling.cell_count() > 1 && !self.ortho_mpr_active {
            let leader_idx = self.active_viewport.min(self.tiling.cell_count() - 1);
            if let (Some(leader_sel), Some(cur_sel)) = (
                self.viewports[leader_idx].selected,
                self.viewports[vp_idx].selected,
            )
                && leader_sel != cur_sel {
                    let align_text = if self.locked_pairs.contains(&(leader_sel, cur_sel)) {
                        Some((
                            crate::i18n::l("Alignment locked by hand", "Alineación fijada a mano").to_string(),
                            Color32::from_rgb(130, 220, 155),
                        ))
                    } else if self.registrations_in_flight.contains(&(leader_sel, cur_sel))
                    {
                        Some((
                            crate::i18n::l("Aligning…", "Alineando…").to_string(),
                            Color32::from_rgb(130, 210, 255),
                        ))
                    } else if let Some(reg) = self.registrations.get(&(leader_sel, cur_sel)) {
                        let same_for = matches!(
                            (
                                self.volumes.get(&leader_sel).and_then(|v| v.frame_of_reference_uid.as_deref()),
                                self.volumes.get(&cur_sel).and_then(|v| v.frame_of_reference_uid.as_deref()),
                            ),
                            (Some(a), Some(b)) if !a.is_empty() && a == b
                        );
                        if same_for {
                            Some((
                                crate::i18n::l("Same frame of reference", "Mismo marco de referencia").to_string(),
                                Color32::from_rgb(130, 220, 155),
                            ))
                        } else if reg.outline_based {
                            Some((
                                crate::i18n::l("Aligned by the body outline (approximate)", "Alineado por el contorno del cuerpo (aprox.)").to_string(),
                                Color32::from_rgb(130, 220, 155),
                            ))
                        } else if reg.is_reliable() {
                            Some((
                                crate::i18n::lf("Auto-aligned (approximate) · score {v0}", "Alineado automáticamente (aprox.) · {v0}", &[("v0", &format!("{:.2}", reg.correlation))]),
                                Color32::from_rgb(130, 220, 155),
                            ))
                        } else {
                            Some((
                                crate::i18n::l(
                                    "Not aligned automatically: Cmd/Ctrl+rotate or Alt+scroll this image to match, then Lock 3D Sync",
                                    "Sin alineación automática: Cmd/Ctrl+rotar o Alt+rueda en esta imagen y pulsar Fijar Sincr. 3D",
                                )
                                .to_string(),
                                Color32::from_rgb(255, 200, 80),
                            ))
                        }
                    } else {
                        None
                    };
                    if let Some((txt, col)) = align_text {
                        // Wrapped to the middle of the viewport so it never runs into
                        // the patient details in the top corners.
                        let mut job = egui::text::LayoutJob::simple(
                            txt,
                            FontId::proportional(11.0),
                            col,
                            (view.width() * 0.36).max(140.0),
                        );
                        job.halign = egui::Align::Center;
                        let galley = painter.layout_job(job);
                        let pos = pos2(view.center().x, view.min.y + 68.0);
                        let bg = Rect::from_center_size(
                            pos2(pos.x, pos.y + galley.size().y * 0.5),
                            galley.size() + vec2(10.0, 4.0),
                        );
                        painter.rect_filled(bg, 4.0, Color32::from_black_alpha(150));
                        painter.galley(pos, galley, col);
                    }
                }
        }
        let has_rois = self
            .viewport_measure_key(vp_idx)
            .is_some_and(|k| self.measures.contains_key(&k));
        let stats_frame = if matches!(&source_frame.pixels, crate::frame::Pixels::Gray(g) if g.is_empty())
            && self.viewports[vp_idx].mpr_enabled
            && (has_rois || !self.drawing.is_empty() || self.tool == Tool::Point)
        {
            self.ensure_mpr_frame(vp_idx)
                .map(|(mf, _)| mf)
                .unwrap_or_else(|| source_frame.clone())
        } else {
            source_frame
        };
        self.draw_measures(&painter, vp_idx, view, img, &stats_frame);
        self.draw_cpr_path(&painter, vp_idx, img, &stats_frame);
        if let Some(key) = loupe_key
            && self.loupe_wanted(ui, view)
        {
            self.draw_loupe(ui, &painter, vp_idx, view, img, &frame, key, window);
        }
        if self.show_annotations {
            self.draw_scale_bar(&painter, vp_idx, view, img, &frame);
            self.draw_orientation_letters(&painter, vp_idx, view, &frame);
            self.draw_overlay(&painter, vp_idx, view, Some(&frame));
        }
        self.draw_scrubber_bar(ui, &painter, vp_idx, view);
        self.draw_viewport_border(&painter, vp_idx, view);
        self.draw_link_badge(ui, &painter, vp_idx, view);
        self.handle_series_drop(ui, &painter, vp_idx, view);
        self.viewport_context_menu(&response, vp_idx);
    }

    fn ortho_crosshair_screen_pos(
        &self,
        vp_idx: usize,
        img: Rect,
        frame: &Frame,
    ) -> Option<Pos2> {
        let pt_lps = self.ortho_crosshair_lps?;
        let plane = self.viewports.get(vp_idx)?.mpr_plane.as_ref()?;
        let slice_center = plane.slice_center_lps();
        let rel = sub3(pt_lps, slice_center);
        let u_mm = dot3(rel, plane.u_axis);
        let v_mm = dot3(rel, plane.v_axis);
        let (sy, sx) = frame.spacing.unwrap_or((1.0, 1.0));
        let sx = sx.max(1e-6);
        let sy = sy.max(1e-6);
        let px = (frame.width as f64) * 0.5 + u_mm / sx;
        let py = (frame.height as f64) * 0.5 + v_mm / sy;
        Some(self.pixel_to_screen(vp_idx, img, frame, pos2(px as f32, py as f32)))
    }

    fn ortho_crosshair_axes_screen(
        &self,
        vp_idx: usize,
        img: Rect,
        frame: &Frame,
        c: Pos2,
    ) -> Option<[(Vec2, Color32); 2]> {
        let cur_plane = self.viewports.get(vp_idx)?.mpr_plane.as_ref()?;
        let (other_a, col_a, other_b, col_b) = match vp_idx {
            0 => (
                1,
                Color32::from_rgba_unmultiplied(74, 222, 128, 210),
                2,
                Color32::from_rgba_unmultiplied(248, 113, 113, 210),
            ),
            1 => (
                0,
                Color32::from_rgba_unmultiplied(74, 168, 255, 210),
                2,
                Color32::from_rgba_unmultiplied(248, 113, 113, 210),
            ),
            _ => (
                0,
                Color32::from_rgba_unmultiplied(74, 168, 255, 210),
                1,
                Color32::from_rgba_unmultiplied(74, 222, 128, 210),
            ),
        };
        let (sy, sx) = frame.spacing.unwrap_or((1.0, 1.0));
        let sx = sx.max(1e-6);
        let sy = sy.max(1e-6);
        let c_px = self.screen_to_pixel(vp_idx, img, frame, c);
        let proj_dir = |other_idx: usize, fallback: Vec2| -> Vec2 {
            let Some(op) = self.viewports.get(other_idx).and_then(|v| v.mpr_plane.as_ref()) else {
                return fallback;
            };
            let na = cur_plane.normal;
            let nb = op.normal;
            let d3 = [
                na[1] * nb[2] - na[2] * nb[1],
                na[2] * nb[0] - na[0] * nb[2],
                na[0] * nb[1] - na[1] * nb[0],
            ];
            let du = (dot3(d3, cur_plane.u_axis) / sx) as f32;
            let dv = (dot3(d3, cur_plane.v_axis) / sy) as f32;
            let p2 = self.pixel_to_screen(vp_idx, img, frame, pos2(c_px.x + du * 20.0, c_px.y + dv * 20.0));
            let sdir = p2 - c;
            if sdir.length_sq() > 1e-4 {
                sdir.normalized()
            } else {
                fallback
            }
        };
        Some([
            (proj_dir(other_a, vec2(1.0, 0.0)), col_a),
            (proj_dir(other_b, vec2(0.0, 1.0)), col_b),
        ])
    }

    fn handle_ortho_crosshair_drag(
        &mut self,
        vp_idx: usize,
        response: &egui::Response,
        view: Rect,
        frame: &Frame,
    ) -> bool {
        if !self.ortho_mpr_active || vp_idx >= 3 {
            return false;
        }
        if response.drag_stopped() && self.crosshair_tilt_drag.is_some_and(|(i, _)| i == vp_idx) {
            self.crosshair_tilt_drag = None;
            return true;
        }
        if response.drag_stopped() && self.crosshair_drag == Some(vp_idx) {
            self.crosshair_drag = None;
            return true;
        }
        let img = self.image_rect(vp_idx, view, frame);
        let cross = self.ortho_crosshair_screen_pos(vp_idx, img, frame);
        let pointer_pos = response.interact_pointer_pos();
        let shift_held = response.ctx.input(|i| i.modifiers.shift);

        // Double-click near crosshair center resets oblique tilt back to orthogonal AX/COR/SAG.
        if response.double_clicked()
            && let (Some(p), Some(c)) = (pointer_pos, cross)
            && p.distance(c) <= 18.0
            && let Some(pt_lps) = self.ortho_crosshair_lps
        {
            for idx in 0..3 {
                if let Some(cur_c) = self.viewports[idx].mpr_plane.as_ref().map(|p| p.center_lps) {
                    let mut plane = match idx {
                        0 => crate::volume::MprPlane3D::axial(cur_c),
                        1 => crate::volume::MprPlane3D::coronal(cur_c),
                        _ => crate::volume::MprPlane3D::sagittal(cur_c),
                    };
                    plane.offset_mm = dot3(sub3(pt_lps, plane.center_lps), plane.normal);
                    self.viewports[idx].mpr_plane = Some(plane);
                    self.viewports[idx].mpr_cached = None;
                    self.sync_slice_index_from_mpr_plane(idx);
                }
            }
            return true;
        }

        // Handle ongoing or starting oblique tilt drag on the 4 crosshair rotation handles.
        if let Some((drag_vp, prev_ang)) = self.crosshair_tilt_drag
            && drag_vp == vp_idx
            && let (Some(pos), Some(c)) = (pointer_pos, cross)
        {
            let new_ang = (pos.y - c.y).atan2(pos.x - c.x);
            let mut d_ang = (new_ang - prev_ang) as f64;
            if d_ang > std::f64::consts::PI {
                d_ang -= std::f64::consts::TAU;
            } else if d_ang < -std::f64::consts::PI {
                d_ang += std::f64::consts::TAU;
            }
            if d_ang.abs() > 1e-4
                && let Some(cur_plane) = self.viewports.get(vp_idx).and_then(|v| v.mpr_plane.clone())
                && let Some(pt_lps) = self.ortho_crosshair_lps
            {
                let flip_sign = if self.viewports[vp_idx].x_flipped ^ self.viewports[vp_idx].y_flipped {
                    -1.0
                } else {
                    1.0
                };
                let axis = cur_plane.normal;
                let angle = d_ang * flip_sign;
                for other_idx in 0..3 {
                    if other_idx == vp_idx {
                        continue;
                    }
                    if let Some(mut op) = self.viewports[other_idx].mpr_plane.clone() {
                        op.u_axis = rotate_vec3_around_axis(op.u_axis, axis, angle);
                        op.v_axis = rotate_vec3_around_axis(op.v_axis, axis, angle);
                        op.normal = rotate_vec3_around_axis(op.normal, axis, angle);
                        op.offset_mm = dot3(sub3(pt_lps, op.center_lps), op.normal);
                        self.viewports[other_idx].mpr_plane = Some(op);
                        self.viewports[other_idx].mpr_cached = None;
                        self.sync_slice_index_from_mpr_plane(other_idx);
                    }
                }
            }
            self.crosshair_tilt_drag = Some((vp_idx, new_ang));
            return true;
        }

        if response.drag_started_by(egui::PointerButton::Primary)
            && let (Some(pos), Some(c)) = (
                response
                    .ctx
                    .input(|i| i.pointer.press_origin())
                    .or(pointer_pos),
                cross,
            )
            && let Some(axes) = self.ortho_crosshair_axes_screen(vp_idx, img, frame, c)
        {
            for (dir, _) in axes {
                for sign in [-1.0_f32, 1.0_f32] {
                    let h = c + dir * (64.0 * sign);
                    if h.distance(pos) <= 10.0 {
                        let ang = (pos.y - c.y).atan2(pos.x - c.x);
                        self.crosshair_tilt_drag = Some((vp_idx, ang));
                        return true;
                    }
                }
            }
        }

        let start_drag = response.drag_started_by(egui::PointerButton::Primary)
            && (shift_held
                || pointer_pos.is_some_and(|p| cross.is_some_and(|c| c.distance(p) <= 18.0)));
        if start_drag {
            self.crosshair_drag = Some(vp_idx);
        }

        let clicked_near = response.clicked_by(egui::PointerButton::Primary)
            && (shift_held
                || pointer_pos.is_some_and(|p| cross.is_some_and(|c| c.distance(p) <= 18.0)));

        if (self.crosshair_drag == Some(vp_idx) || clicked_near)
            && let Some(pos) = pointer_pos
                && let Some(plane) = self.viewports.get(vp_idx).and_then(|v| v.mpr_plane.clone()) {
                    let px = self.screen_to_pixel(vp_idx, img, frame, pos);
                    let (sy, sx) = frame.spacing.unwrap_or((1.0, 1.0));
                    let sx = sx.max(1e-6);
                    let sy = sy.max(1e-6);
                    let u_mm = (px.x as f64 - (frame.width as f64) * 0.5) * sx;
                    let v_mm = (px.y as f64 - (frame.height as f64) * 0.5) * sy;
                    let new_lps = add3(
                        plane.slice_center_lps(),
                        add3(scale3(plane.u_axis, u_mm), scale3(plane.v_axis, v_mm)),
                    );
                    self.set_ortho_crosshair_lps(new_lps);
                    return true;
                }
        false
    }

    fn draw_ortho_crosshairs(
        &self,
        painter: &egui::Painter,
        vp_idx: usize,
        view: Rect,
        img: Rect,
        frame: &Frame,
    ) {
        let Some(c) = self.ortho_crosshair_screen_pos(vp_idx, img, frame) else {
            return;
        };
        let clipped = painter.with_clip_rect(view);
        let (badge, badge_color) = match vp_idx {
            0 => ("AXIAL", Color32::from_rgb(74, 168, 255)),
            1 => ("CORONAL", Color32::from_rgb(74, 222, 128)),
            _ => ("SAGITTAL", Color32::from_rgb(248, 113, 113)),
        };
        let gap = 10.0;
        let extent = view.width().max(view.height()) + 20.0;
        if let Some(axes) = self.ortho_crosshair_axes_screen(vp_idx, img, frame, c) {
            for (dir, line_col) in axes {
                for sign in [-1.0_f32, 1.0_f32] {
                    let d = dir * sign;
                    clipped.line_segment(
                        [c + d * gap, c + d * extent],
                        Stroke::new(1.25, line_col),
                    );
                    let handle_pt = c + d * 64.0;
                    if view.contains(handle_pt) {
                        clipped.circle_filled(handle_pt, 3.2, line_col);
                        clipped.circle_stroke(handle_pt, 3.2, Stroke::new(0.8, Color32::BLACK));
                    }
                }
            }
        }
        clipped.circle_stroke(c, 4.0, Stroke::new(1.25, badge_color));
        clipped.text(
            pos2(view.center().x, view.min.y + 26.0),
            Align2::CENTER_TOP,
            badge,
            FontId::proportional(12.0),
            badge_color,
        );
    }

    fn draw_scrubber_bar(
        &self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        vp_idx: usize,
        view: Rect,
    ) {
        // Not part of an anonymized capture (copied image or key-image snapshot).
        if self.copy_anonymize_frame {
            return;
        }
        let slice_count = self.viewport_slice_count(vp_idx);
        let Some((bar_rect, prev_rect, track_rect, next_rect)) =
            Self::viewport_scrubber_rects(view, slice_count)
        else {
            return;
        };
        let hover_pos = ui.input(|i| i.pointer.hover_pos());
        painter.rect_filled(
            bar_rect,
            11.0,
            Color32::from_rgba_unmultiplied(18, 22, 28, 210),
        );
        painter.rect_stroke(
            bar_rect,
            11.0,
            Stroke::new(1.0, Color32::from_gray(75)),
            egui::StrokeKind::Inside,
        );

        let prev_hover = hover_pos.is_some_and(|p| prev_rect.contains(p));
        let next_hover = hover_pos.is_some_and(|p| next_rect.contains(p));
        for (rect, icon, hovered) in [
            (prev_rect, crate::ui::icons::Icon::Previous, prev_hover),
            (next_rect, crate::ui::icons::Icon::Next, next_hover),
        ] {
            crate::ui::icons::paint(
                painter,
                Rect::from_center_size(rect.center(), vec2(9.0, 9.0)),
                icon,
                if hovered {
                    crate::ui::theme::accent_bright()
                } else {
                    Color32::from_gray(210)
                },
            );
        }

        let cy = track_rect.center().y;
        painter.line_segment(
            [pos2(track_rect.min.x, cy), pos2(track_rect.max.x, cy)],
            Stroke::new(3.0, Color32::from_gray(65)),
        );
        let t = (self.viewports[vp_idx].slice as f32
            / (slice_count.saturating_sub(1)).max(1) as f32)
            .clamp(0.0, 1.0);
        let thumb_x = track_rect.min.x + t * track_rect.width();
        painter.line_segment(
            [pos2(track_rect.min.x, cy), pos2(thumb_x, cy)],
            Stroke::new(3.0, crate::ui::theme::accent()),
        );
        painter.circle_filled(pos2(thumb_x, cy), 5.0, crate::ui::theme::accent_bright());
        painter.circle_stroke(
            pos2(thumb_x, cy),
            5.0,
            Stroke::new(1.0, Color32::from_gray(20)),
        );
    }

    fn draw_viewport_border(&self, painter: &egui::Painter, vp_idx: usize, view: Rect) {
        let mark = self.viewport_study_mark(vp_idx);
        if let Some(m) = mark {
            let [r, g, b] = m.colour.border_rgb_u8();
            let col = Color32::from_rgb(r, g, b);
            let is_active = vp_idx == self.active_viewport;
            let width = if is_active { 2.5 } else { 2.0 };
            painter.rect_stroke(view, 0.0, Stroke::new(width, col), egui::StrokeKind::Inside);

            if m.is_previous && self.show_previous_exam_label && self.show_annotations {
                let amber = Color32::from_rgb(255, 199, 51);
                let title = format!(
                    " {} #{} ",
                    crate::i18n::l("Previous", "Previo"),
                    m.number
                );
                let font = FontId::proportional(13.5);
                let galley = painter.layout_no_wrap(title, font, amber);
                let has_scrubber =
                    Self::viewport_scrubber_rects(view, self.viewport_slice_count(vp_idx)).is_some();
                let bottom_offset = if has_scrubber { 50.0 } else { 14.0 };
                let box_sz = galley.size() + vec2(10.0, 4.0);
                let rect = Rect::from_center_size(
                    pos2(view.center().x, view.bottom() - bottom_offset - box_sz.y * 0.5),
                    box_sz,
                );
                painter.rect_filled(rect, 4.0, Color32::from_rgba_unmultiplied(0, 0, 0, 190));
                painter.rect_stroke(rect, 4.0, Stroke::new(1.2, amber), egui::StrokeKind::Inside);
                painter.galley(rect.min + vec2(5.0, 2.0), galley, amber);
            }
            return;
        }
        if self.tiling.cell_count() > 1 {
            let is_active = vp_idx == self.active_viewport;
            let color = if is_active {
                crate::ui::theme::accent_bright()
            } else {
                Color32::from_gray(55)
            };
            let width = if is_active { 1.5 } else { 1.0 };
            painter.rect_stroke(view, 0.0, Stroke::new(width, color), egui::StrokeKind::Inside);
        }
    }

    fn draw_link_badge(&mut self, ui: &egui::Ui, painter: &egui::Painter, vp_idx: usize, view: Rect) {
        let cell_count = self.tiling.cell_count();
        if cell_count <= 1 || self.ortho_mpr_active || self.viewports[vp_idx].selected.is_none() {
            return;
        }
        let loaded_count = (0..cell_count)
            .filter(|&i| self.viewports[i].selected.is_some())
            .count();
        if loaded_count < 2 {
            return;
        }
        let any_link = self.any_link_enabled();
        let raw_group = self.viewports[vp_idx].link_group;
        let eff_group = if raw_group > 0 {
            raw_group
        } else if cell_count == 2 && any_link {
            1
        } else {
            0
        };
        let is_linked = eff_group > 0 && any_link;

        // Interactive Click-to-Pick Compare mode: clicking anywhere in this viewport toggles its link.
        if self.compare_pick_mode {
            let col = if is_linked {
                Self::link_group_color(eff_group)
            } else {
                crate::ui::theme::dim_text(ui)
            };
            let stroke_w = if is_linked { 3.0 } else { 1.5 };
            painter.rect_stroke(
                view.shrink(1.5),
                0.0,
                Stroke::new(stroke_w, col),
                egui::StrokeKind::Inside,
            );
            let banner = if is_linked {
                crate::i18n::l("✓ Linked for Compare — click to unlink", "✓ Vinculado para comparar — clic para desvincular")
            } else {
                crate::i18n::l("+ Click to link for Compare", "+ Clic para vincular y comparar")
            };
            let font = FontId::proportional(11.5);
            let galley = painter.layout_no_wrap(banner.to_string(), font.clone(), Color32::WHITE);
            let pill_size = galley.size() + vec2(18.0, 8.0);
            let pill_rect = Rect::from_center_size(
                pos2(view.center().x, view.top() + 30.0),
                pill_size,
            );
            let pill_bg = if is_linked {
                col.gamma_multiply(0.92)
            } else {
                Color32::from_rgba_unmultiplied(20, 24, 34, 220)
            };
            painter.rect_filled(pill_rect, 10.0, pill_bg);
            painter.rect_stroke(pill_rect, 10.0, Stroke::new(1.2, col), egui::StrokeKind::Inside);
            painter.text(
                pill_rect.center(),
                Align2::CENTER_CENTER,
                banner,
                font,
                if is_linked { Color32::WHITE } else { Color32::from_gray(225) },
            );
            let pick_resp = ui.interact(
                view,
                ui.scope_id().with(("vp_compare_pick", vp_idx)),
                Sense::click(),
            );
            if pick_resp.clicked() {
                self.toggle_viewport_compare_link(vp_idx);
            }
            return;
        }
        if self.spine_stamp.active && vp_idx == self.active_viewport && !self.viewports[vp_idx].vr_enabled {
            let banner = if let Some(next) = self.spine_stamp.peek_label() {
                format!(
                    "✦ {}: {} ({}/{}) — {}",
                    crate::i18n::l("Click to stamp", "Clic para sellar"),
                    next,
                    self.spine_stamp.next_index + 1,
                    self.spine_stamp.total(),
                    crate::i18n::l("Esc to exit", "Esc para salir")
                )
            } else {
                format!(
                    "✓ {} — {}",
                    crate::i18n::l("Spine/Rib sequence complete", "Secuencia columna/costillas completa"),
                    crate::i18n::l("Esc to exit", "Esc para salir")
                )
            };
            let accent = self
                .spine_stamp
                .peek_label()
                .map(|l| {
                    let c = crate::imaging::spine_stamp::StampSequence::color_for_label(l);
                    Color32::from_rgb(c[0], c[1], c[2])
                })
                .unwrap_or_else(crate::ui::theme::accent_bright);
            let font = FontId::proportional(11.5);
            let galley = painter.layout_no_wrap(banner.clone(), font.clone(), Color32::WHITE);
            let pill_rect = Rect::from_center_size(
                pos2(view.center().x, view.top() + 30.0),
                galley.size() + vec2(18.0, 8.0),
            );
            painter.rect_filled(pill_rect, 10.0, Color32::from_rgba_unmultiplied(18, 22, 32, 228));
            painter.rect_stroke(pill_rect, 10.0, Stroke::new(1.4, accent), egui::StrokeKind::Inside);
            painter.text(pill_rect.center(), Align2::CENTER_CENTER, banner, font, accent);
            if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
                self.spine_stamp.active = false;
            }
        }

        let mut flags = Vec::new();
        if self.link_zoom {
            flags.push("Z");
        }
        if self.link_wl {
            flags.push("WL");
        }
        if self.link_cut {
            flags.push("Cut");
        }

        if is_linked {
            let col = Self::link_group_color(eff_group);
            painter.line_segment(
                [view.left_top() + vec2(2.0, 2.0), view.right_top() + vec2(-2.0, 2.0)],
                Stroke::new(2.5, col),
            );
            let label = if cell_count > 2 {
                format!("🔗{} {}", eff_group, flags.join("·"))
            } else {
                format!(
                    "🔗 {} · {}",
                    crate::i18n::l("Linked", "Vinculado"),
                    flags.join("·")
                )
            };
            let font = FontId::proportional(10.5);
            let galley = painter.layout_no_wrap(label.clone(), font.clone(), col);
            let pill_size = galley.size() + vec2(12.0, 4.0);
            let pill_rect = Rect::from_center_size(
                pos2(view.center().x, view.top() + 28.0),
                pill_size,
            );
            painter.rect_filled(pill_rect, 8.0, Color32::from_rgba_unmultiplied(12, 16, 22, 205));
            painter.rect_stroke(pill_rect, 8.0, Stroke::new(1.0, col), egui::StrokeKind::Inside);
            painter.text(pill_rect.center(), Align2::CENTER_CENTER, label, font, col);

            let resp = ui.interact(
                pill_rect,
                ui.scope_id().with(("vp_link_badge", vp_idx)),
                Sense::click(),
            );
            if resp.clicked() {
                if cell_count > 2 && ui.input(|i| i.modifiers.shift) {
                    self.viewports[vp_idx].link_group = (raw_group + 1) % 5;
                } else {
                    self.toggle_viewport_compare_link(vp_idx);
                }
            }
            let tip = if cell_count > 2 {
                crate::i18n::l(
                    "Linked — click to unlink (Shift+click to cycle group 1–4)",
                    "Vinculado — clic para desvincular (Mayús+clic para cambiar de grupo 1–4)",
                )
            } else {
                crate::i18n::l("Linked — click to unlink", "Vinculado — clic para desvincular")
            };
            resp.on_hover_text(tip);
        } else {
            let col = Color32::from_gray(155);
            let label = crate::i18n::l("○ Unlinked", "○ Sin vincular").to_string();
            let font = FontId::proportional(10.5);
            let galley = painter.layout_no_wrap(label.clone(), font.clone(), col);
            let pill_size = galley.size() + vec2(12.0, 4.0);
            let pill_rect = Rect::from_center_size(
                pos2(view.center().x, view.top() + 28.0),
                pill_size,
            );
            let resp = ui.interact(
                pill_rect,
                ui.scope_id().with(("vp_link_badge", vp_idx)),
                Sense::click(),
            );
            let hover_col = if resp.hovered() { crate::ui::theme::accent_bright() } else { col };
            painter.rect_filled(
                pill_rect,
                8.0,
                Color32::from_rgba_unmultiplied(12, 16, 22, if resp.hovered() { 215 } else { 155 }),
            );
            painter.rect_stroke(
                pill_rect,
                8.0,
                Stroke::new(1.0, if resp.hovered() { crate::ui::theme::accent_bright() } else { Color32::from_gray(75) }),
                egui::StrokeKind::Inside,
            );
            painter.text(pill_rect.center(), Align2::CENTER_CENTER, label, font, hover_col);
            if resp.clicked() {
                self.toggle_viewport_compare_link(vp_idx);
            }
            resp.on_hover_text(crate::i18n::l(
                "Click to link & compare this viewport",
                "Clic para vincular y comparar este visor",
            ));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn gpu_mpr_callback(
        &self,
        ui: &egui::Ui,
        vp_idx: usize,
        volume: Arc<crate::volume::Volume3D>,
        geom: crate::volume::MprPlaneGeometry,
        img: Rect,
        window: Window,
        frame_inverts: bool,
    ) -> VolumeMprCallback {
        let ppp = ui.ctx().pixels_per_point();
        let vp = &self.viewports[vp_idx];
        let invert = vp.effective_invert() != frame_inverts;
        let clut = self.active_clut_table(vp_idx);
        let uv_map = QuadUvMapping::from_orientation(vp.rotation, vp.x_flipped, vp.y_flipped);
        VolumeMprCallback {
            viewport_id: vp_idx,
            volume,
            geom,
            image_rect_px: Rect::from_min_max(
                pos2(img.min.x * ppp, img.min.y * ppp),
                pos2(img.max.x * ppp, img.max.y * ppp),
            ),
            window,
            invert,
            clut,
            uv_map,
        }
    }

    fn render_vr_viewport(
        &mut self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        vp_idx: usize,
        view: Rect,
        response: &egui::Response,
        vol: Arc<crate::volume::Volume3D>,
    ) {
        // Double-click resets 3D VR orbit & zoom
        if response.double_clicked() {
            self.viewports[vp_idx].reset_view();
        }

        // Scroll wheel zooms 3D VR camera
        let hovered = response.hovered();
        if hovered {
            let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll_y.abs() > 0.1 {
                let factor = (scroll_y / 240.0).exp();
                let z = &mut self.viewports[vp_idx].zoom;
                *z = (*z * factor).clamp(0.25, 8.0);
                self.sync_zoom_from(vp_idx, factor);
            }
        }

        // Scissors: left-drag draws a loop; on release, cut inside or outside it.
        if let Some(side) = self.sculpt_mode {
            if response.drag_started_by(egui::PointerButton::Primary) {
                self.active_viewport = vp_idx;
                self.sculpt_lasso.clear();
            }
            if response.dragged_by(egui::PointerButton::Primary)
                && let Some(p) = response.interact_pointer_pos()
                && self.sculpt_lasso.last().is_none_or(|q| q.distance(p) > 2.0)
            {
                self.sculpt_lasso.push(p);
            }
            if response.drag_stopped_by(egui::PointerButton::Primary) {
                let lasso = std::mem::take(&mut self.sculpt_lasso);
                self.apply_sculpt(vp_idx, view, &lasso, side);
            }
            if response.dragged_by(egui::PointerButton::Primary)
                || response.drag_stopped_by(egui::PointerButton::Primary)
            {
                return;
            }
        }

        // Interactive 3D crop-box face handles (minimum 13 px grab radius, IsiX 6.1.5).
        let mut crop_consumed_drag = false;
        if self.vr_crop_handles && self.sculpt_mode.is_none() {
            let vp_ref = &self.viewports[vp_idx];
            let cam = crate::sculpt::vr_camera(
                &vol,
                vp_ref.vr_yaw,
                vp_ref.vr_pitch,
                vp_ref.rotation,
                vp_ref.x_flipped,
                vp_ref.y_flipped,
            );
            let aspect = view.width() / view.height().max(1.0);
            let proj = |uvw: [f32; 3]| -> Pos2 {
                let p_box = [
                    (uvw[0] * 2.0 - 1.0) * cam.half_ext[0],
                    (uvw[1] * 2.0 - 1.0) * cam.half_ext[1],
                    (uvw[2] * 2.0 - 1.0) * cam.half_ext[2],
                ];
                let [nx, ny] = cam.project(p_box, vp_ref.zoom, aspect);
                pos2(view.min.x + nx * view.width(), view.min.y + ny * view.height())
            };
            let cmin = vp_ref.vr_clip_min;
            let cmax = vp_ref.vr_clip_max;
            let mid = [
                (cmin[0] + cmax[0]) * 0.5,
                (cmin[1] + cmax[1]) * 0.5,
                (cmin[2] + cmax[2]) * 0.5,
            ];
            let face_handles: [(usize, bool, [f32; 3]); 6] = [
                (0, false, [cmin[0], mid[1], mid[2]]),
                (0, true, [cmax[0], mid[1], mid[2]]),
                (1, false, [mid[0], cmin[1], mid[2]]),
                (1, true, [mid[0], cmax[1], mid[2]]),
                (2, false, [mid[0], mid[1], cmin[2]]),
                (2, true, [mid[0], mid[1], cmax[2]]),
            ];

            if response.drag_started_by(egui::PointerButton::Primary)
                && let Some(origin) = response
                    .ctx
                    .input(|i| i.pointer.press_origin())
                    .or(response.interact_pointer_pos())
            {
                let mut best: Option<(usize, bool, f32)> = None;
                for &(axis, is_max, uvw) in &face_handles {
                    let d = proj(uvw).distance(origin);
                    if d <= 13.0 && best.is_none_or(|(_, _, bd)| d < bd) {
                        best = Some((axis, is_max, d));
                    }
                }
                if let Some((axis, is_max, _)) = best {
                    self.vr_crop_drag = Some((vp_idx, axis, is_max));
                }
            }
            if let Some((drag_vp, axis, is_max)) = self.vr_crop_drag
                && drag_vp == vp_idx
            {
                crop_consumed_drag = true;
                if response.dragged_by(egui::PointerButton::Primary) {
                    let delta = response.drag_delta();
                    let mut p0 = mid;
                    let mut p1 = mid;
                    p0[axis] = 0.0;
                    p1[axis] = 1.0;
                    let axis_scr = proj(p1) - proj(p0);
                    let len2 = axis_scr.length_sq();
                    if len2 > 16.0 {
                        let du = delta.dot(axis_scr) / len2;
                        let vp = &mut self.viewports[vp_idx];
                        if is_max {
                            vp.vr_clip_max[axis] =
                                (vp.vr_clip_max[axis] + du).clamp(vp.vr_clip_min[axis] + 0.04, 1.0);
                        } else {
                            vp.vr_clip_min[axis] =
                                (vp.vr_clip_min[axis] + du).clamp(0.0, vp.vr_clip_max[axis] - 0.04);
                        }
                    }
                }
                if response.drag_stopped_by(egui::PointerButton::Primary) {
                    self.vr_crop_drag = None;
                }
            }
        }

        // Left-drag orbits 3D camera; Right-drag adjusts WL/WW
        if !crop_consumed_drag && response.dragged_by(egui::PointerButton::Primary) {
            let delta = response.drag_delta();
            let vp = &mut self.viewports[vp_idx];
            vp.vr_yaw -= delta.x * 0.008;
            vp.vr_pitch = (vp.vr_pitch + delta.y * 0.008).clamp(-1.52, 1.52);
        } else if response.dragged_by(egui::PointerButton::Secondary) {
            let delta = response.drag_delta();
            let base = if let Some(w) = self.viewports[vp_idx].window {
                Some(w)
            } else {
                self.viewport_frame(vp_idx).map(|f| self.effective_window(vp_idx, f))
            };
            if let Some(w) = base {
                let scale = (w.width.abs() / 250.0).max(0.5);
                let d_width = delta.x * scale;
                let d_level = -delta.y * scale;
                self.viewports[vp_idx].window = Some(Window {
                    level: w.level + d_level,
                    width: (w.width + d_width).max(1.0),
                });
                self.sync_window_delta(vp_idx, d_level, d_width);
            }
        }

        let ppp = ui.ctx().pixels_per_point();
        let rect_px = Rect::from_min_max(
            pos2(view.min.x * ppp, view.min.y * ppp),
            pos2(view.max.x * ppp, view.max.y * ppp),
        );
        let fallback_win = Window {
            level: 300.0,
            width: 1200.0,
        };
        let mut window = self.viewports[vp_idx]
            .window
            .or_else(|| self.viewport_frame(vp_idx).map(|f| self.effective_window(vp_idx, f)))
            .unwrap_or(fallback_win);
        let invert = self.viewports[vp_idx].effective_invert();
        let clut = self.active_clut_table(vp_idx);
        let vr_tf_lut = crate::imaging::vr_presets::build_lut_from_stops(
            &self.viewports[vp_idx].vr_custom_stops,
            clut.as_ref(),
        );
        window.level += self.viewports[vp_idx].vr_shift;

        let cinematic_sample = {
            let vp = &mut self.viewports[vp_idx];
            if vp.vr_cinematic && !vp.vr_mip {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                vol.gpu_id.hash(&mut h);
                vp.vr_yaw.to_bits().hash(&mut h);
                vp.vr_pitch.to_bits().hash(&mut h);
                vp.zoom.to_bits().hash(&mut h);
                window.level.to_bits().hash(&mut h);
                window.width.to_bits().hash(&mut h);
                invert.hash(&mut h);
                vr_tf_lut.hash(&mut h);
                vp.vr_shading.hash(&mut h);
                vp.vr_ambient.to_bits().hash(&mut h);
                vp.vr_diffuse.to_bits().hash(&mut h);
                vp.vr_specular.to_bits().hash(&mut h);
                for v in vp.vr_clip_min.iter().chain(vp.vr_clip_max.iter()).chain(vp.vr_bg_color.iter()) {
                    v.to_bits().hash(&mut h);
                }
                vp.rotation.to_bits().hash(&mut h);
                vp.x_flipped.hash(&mut h);
                vp.y_flipped.hash(&mut h);
                vp.vr_sculpt.as_ref().map(|s| s.version).hash(&mut h);
                (rect_px.width().round() as u32).hash(&mut h);
                (rect_px.height().round() as u32).hash(&mut h);
                let key = h.finish();
                let max_samples = crate::imaging::cinematic::CinematicSequence::STILL as u32;
                if vp.vr_cinematic_scene_key != key || vp.vr_cinematic_sample == 0 {
                    vp.vr_cinematic_scene_key = key;
                    vp.vr_cinematic_sample = 1;
                } else if vp.vr_cinematic_sample < max_samples {
                    vp.vr_cinematic_sample += 1;
                }
                if vp.vr_cinematic_sample < max_samples {
                    ui.ctx().request_repaint();
                }
                vp.vr_cinematic_sample
            } else {
                vp.vr_cinematic_sample = 0;
                0
            }
        };

        let vp = &self.viewports[vp_idx];
        let cb = VolumeVrCallback {
            viewport_id: vp_idx,
            volume: vol.clone(),
            rect_px,
            window,
            invert,
            clut,
            yaw: vp.vr_yaw,
            pitch: vp.vr_pitch,
            zoom: vp.zoom,
            vr_mip: vp.vr_mip,
            vr_tf_lut,
            vr_shading: vp.vr_shading,
            vr_cinematic_sample: cinematic_sample,
            vr_ambient: vp.vr_ambient,
            vr_diffuse: vp.vr_diffuse,
            vr_specular: vp.vr_specular,
            vr_clip_min: vp.vr_clip_min,
            vr_clip_max: vp.vr_clip_max,
            vr_bg_color: vp.vr_bg_color,
            rotation_deg: vp.rotation,
            x_flipped: vp.x_flipped,
            y_flipped: vp.y_flipped,
            sculpt: vp.vr_sculpt.clone(),
        };
        painter.add(cb.into_shape(view));
        if cinematic_sample > 0
            && cinematic_sample < crate::imaging::cinematic::CinematicSequence::STILL as u32
        {
            let txt = format!(
                "{} {}/{}",
                crate::i18n::l("Cinematic", "Cinemático"),
                cinematic_sample,
                crate::imaging::cinematic::CinematicSequence::STILL
            );
            let pos = pos2(view.min.x + 10.0, view.max.y - 26.0);
            let galley = painter.layout_no_wrap(
                txt,
                FontId::proportional(11.0),
                crate::ui::theme::TEXT,
            );
            let bg = Rect::from_min_size(pos, galley.size() + vec2(12.0, 6.0));
            let inset = crate::ui::theme::INSET;
            painter.rect_filled(
                bg,
                4.0,
                Color32::from_rgba_unmultiplied(inset.r(), inset.g(), inset.b(), 205),
            );
            painter.galley(pos + vec2(6.0, 3.0), galley, crate::ui::theme::TEXT);
        }
        // The scissors loop being drawn.
        if self.sculpt_mode.is_some() && vp_idx == self.active_viewport && self.sculpt_lasso.len() >= 2 {
            let col = crate::ui::theme::accent_bright();
            let mut pts = self.sculpt_lasso.clone();
            pts.push(pts[0]);
            painter.add(egui::Shape::line(pts, Stroke::new(1.8, col)));
        }

        // Clone `vol`? No, `vol` was moved into `cb`; read orientation from `self.viewport_volume(vp_idx)` for cube!
        if let Some(v_ref) = self.viewport_volume(vp_idx) {
            Self::draw_vr_orientation_cube(
                painter,
                view,
                v_ref,
                &self.viewports[vp_idx],
            );
            if self.vr_crop_handles {
                let vp_ref = &self.viewports[vp_idx];
                let cam = crate::sculpt::vr_camera(
                    v_ref,
                    vp_ref.vr_yaw,
                    vp_ref.vr_pitch,
                    vp_ref.rotation,
                    vp_ref.x_flipped,
                    vp_ref.y_flipped,
                );
                let aspect = view.width() / view.height().max(1.0);
                let clipped = painter.with_clip_rect(view);
                let proj = |uvw: [f32; 3]| -> Pos2 {
                    let p_box = [
                        (uvw[0] * 2.0 - 1.0) * cam.half_ext[0],
                        (uvw[1] * 2.0 - 1.0) * cam.half_ext[1],
                        (uvw[2] * 2.0 - 1.0) * cam.half_ext[2],
                    ];
                    let [nx, ny] = cam.project(p_box, vp_ref.zoom, aspect);
                    pos2(view.min.x + nx * view.width(), view.min.y + ny * view.height())
                };
                let lo = vp_ref.vr_clip_min;
                let hi = vp_ref.vr_clip_max;
                let corners = [
                    proj([lo[0], lo[1], lo[2]]),
                    proj([hi[0], lo[1], lo[2]]),
                    proj([hi[0], hi[1], lo[2]]),
                    proj([lo[0], hi[1], lo[2]]),
                    proj([lo[0], lo[1], hi[2]]),
                    proj([hi[0], lo[1], hi[2]]),
                    proj([hi[0], hi[1], hi[2]]),
                    proj([lo[0], hi[1], hi[2]]),
                ];
                let wire = Stroke::new(1.2, Color32::from_rgba_unmultiplied(120, 215, 255, 175));
                for (a, b) in [
                    (0, 1), (1, 2), (2, 3), (3, 0),
                    (4, 5), (5, 6), (6, 7), (7, 4),
                    (0, 4), (1, 5), (2, 6), (3, 7),
                ] {
                    clipped.line_segment([corners[a], corners[b]], wire);
                }
                let mid = [
                    (lo[0] + hi[0]) * 0.5,
                    (lo[1] + hi[1]) * 0.5,
                    (lo[2] + hi[2]) * 0.5,
                ];
                let handles: [(usize, bool, [f32; 3], &str, Color32); 6] = [
                    (0, false, [lo[0], mid[1], mid[2]], "X-", Color32::from_rgb(120, 225, 160)),
                    (0, true, [hi[0], mid[1], mid[2]], "X+", Color32::from_rgb(120, 225, 160)),
                    (1, false, [mid[0], lo[1], mid[2]], "Y-", Color32::from_rgb(255, 195, 95)),
                    (1, true, [mid[0], hi[1], mid[2]], "Y+", Color32::from_rgb(255, 195, 95)),
                    (2, false, [mid[0], mid[1], lo[2]], "Z-", Color32::from_rgb(100, 195, 255)),
                    (2, true, [mid[0], mid[1], hi[2]], "Z+", Color32::from_rgb(100, 195, 255)),
                ];
                for (axis, is_max, uvw, lbl, col) in handles {
                    let sp = proj(uvw);
                    let active = self.vr_crop_drag == Some((vp_idx, axis, is_max));
                    let r = if active { 10.0 } else { 8.5 };
                    clipped.circle_filled(sp, r, Color32::from_rgba_unmultiplied(15, 20, 28, 220));
                    clipped.circle_stroke(sp, r, Stroke::new(if active { 2.2 } else { 1.5 }, col));
                    clipped.text(sp, Align2::CENTER_CENTER, lbl, FontId::proportional(9.5), col);
                }
            }
            // Project persistent 3D Landmarks directly onto the orbiting 3D VR scene
            if let Some((si, _)) = self.viewports[vp_idx].selected
                && let Some(suid) = self.study_at(si).map(|s| s.uid.as_str())
            {
                let vp_ref = &self.viewports[vp_idx];
                let cam = crate::sculpt::vr_camera(
                    v_ref,
                    vp_ref.vr_yaw,
                    vp_ref.vr_pitch,
                    vp_ref.rotation,
                    vp_ref.x_flipped,
                    vp_ref.y_flipped,
                );
                let aspect = view.width() / view.height().max(1.0);
                let clipped = painter.with_clip_rect(view);
                for m in &self.markups_3d {
                    if m.study_uid != suid {
                        continue;
                    }
                    let vox = v_ref.lps_to_voxel(m.lps);
                    let uvw = [
                        (vox[0] as f32 / v_ref.width.max(1) as f32).clamp(0.0, 1.0),
                        (vox[1] as f32 / v_ref.height.max(1) as f32).clamp(0.0, 1.0),
                        (vox[2] as f32 / v_ref.depth.max(1) as f32).clamp(0.0, 1.0),
                    ];
                    let p_box = [
                        (uvw[0] * 2.0 - 1.0) * cam.half_ext[0],
                        (uvw[1] * 2.0 - 1.0) * cam.half_ext[1],
                        (uvw[2] * 2.0 - 1.0) * cam.half_ext[2],
                    ];
                    let [nx, ny] = cam.project(p_box, vp_ref.zoom, aspect);
                    let sp = pos2(view.min.x + nx * view.width(), view.min.y + ny * view.height());
                    let col = Color32::from_rgb(m.color[0], m.color[1], m.color[2]);
                    clipped.circle_filled(sp, 4.5, col);
                    clipped.circle_stroke(sp, 6.5, Stroke::new(1.4, Color32::WHITE));
                    let galley = clipped.layout_no_wrap(
                        m.label.clone(),
                        FontId::proportional(11.5),
                        Color32::WHITE,
                    );
                    let pill = Rect::from_min_size(
                        sp + vec2(8.0, -galley.size().y * 0.5 - 2.0),
                        galley.size() + vec2(8.0, 4.0),
                    );
                    clipped.rect_filled(pill, 4.0, Color32::from_rgba_unmultiplied(12, 16, 22, 210));
                    clipped.rect_stroke(pill, 4.0, Stroke::new(1.0, col), egui::StrokeKind::Inside);
                    clipped.galley(pill.min + vec2(4.0, 2.0), galley, Color32::WHITE);
                }
            }
        }

        // 3D Pick: Shift+Click on the 3D VR / 3D MIP surface jumps all open 2D & MPR crosshairs
        // straight to the clicked 3D patient coordinate.
        if response.clicked_by(egui::PointerButton::Primary)
            && ui.ctx().input(|i| i.modifiers.shift)
            && let Some(pos) = response.interact_pointer_pos()
            && view.contains(pos)
        {
            let ndc = [
                (pos.x - view.min.x) / view.width().max(1.0),
                (pos.y - view.min.y) / view.height().max(1.0),
            ];
            let aspect = view.width() / view.height().max(1.0);
            let vp_ref = &self.viewports[vp_idx];
            let cam = crate::sculpt::vr_camera(
                &vol,
                vp_ref.vr_yaw,
                vp_ref.vr_pitch,
                vp_ref.rotation,
                vp_ref.x_flipped,
                vp_ref.y_flipped,
            );
            let pick = crate::sculpt::pick_3d_surface(
                &vol,
                &cam,
                ndc,
                aspect,
                vp_ref.zoom,
                &crate::sculpt::VrPickParams {
                    window,
                    invert,
                    vr_mip: vp_ref.vr_mip,
                    tf_lut: &vr_tf_lut,
                    clip_min: vp_ref.vr_clip_min,
                    clip_max: vp_ref.vr_clip_max,
                    sculpt: vp_ref.vr_sculpt.as_deref(),
                },
            );
            if let Some((lps, hu)) = pick {
                self.jump_to_3d_landmark(lps);
                self.message = Some(crate::i18n::lf(
                    "3D Pick → jumped MPR to ({v0}, {v1}, {v2}) mm ({hu} HU)",
                    "Selección 3D → MPR centrado en ({v0}, {v1}, {v2}) mm ({hu} HU)",
                    &[
                        ("v0", &format!("{:.1}", lps[0])),
                        ("v1", &format!("{:.1}", lps[1])),
                        ("v2", &format!("{:.1}", lps[2])),
                        ("hu", &format!("{:.0}", hu)),
                    ],
                ));
            }
        }

        if self.show_annotations {
            let font = FontId::proportional(11.5);
            let mode_str = if self.viewports[vp_idx].vr_mip {
                "3D MIP".to_string()
            } else {
                format!("3D VR · {}", self.viewports[vp_idx].vr_horos.unwrap_or(self.viewports[vp_idx].vr_preset.label()))
            };
            let tl = format!(
                "{mode_str}\nWL: {:.0}  WW: {:.0}\nZoom: {:.0}%  (Drag orbit · Right-drag WL/WW · Shift+Click 3D Pick)",
                window.level,
                window.width,
                self.viewports[vp_idx].zoom * 100.0
            );
            painter.text(
                view.left_top() + vec2(11.0, 11.0),
                Align2::LEFT_TOP,
                &tl,
                font.clone(),
                Color32::from_black_alpha(220),
            );
            painter.text(
                view.left_top() + vec2(10.0, 10.0),
                Align2::LEFT_TOP,
                tl,
                font,
                Color32::from_gray(232),
            );
        }

        self.draw_viewport_border(painter, vp_idx, view);
        self.draw_link_badge(ui, painter, vp_idx, view);
        self.handle_series_drop(ui, painter, vp_idx, view);
        self.viewport_context_menu(response, vp_idx);
    }

    fn draw_vr_orientation_cube(
        painter: &egui::Painter,
        view: Rect,
        vol: &crate::volume::Volume3D,
        vp: &ViewportCell,
    ) {
        if view.width() < 140.0 || view.height() < 140.0 {
            return;
        }
        let dot = |a: [f32; 3], b: [f32; 3]| -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] };
        // The same camera as the renderer, so the cube turns with the image.
        let cam = crate::sculpt::vr_camera(vol, vp.vr_yaw, vp.vr_pitch, vp.rotation, vp.x_flipped, vp.y_flipped);
        let (right, up, fwd) = (cam.right, cam.up, cam.fwd);
        let (v_left, v_sup, v_ant) = (cam.left, cam.sup, cam.ant);

        let center = view.right_bottom() - vec2(40.0, 40.0);
        let radius = 20.0;
        let project = |v: [f32; 3]| -> (Pos2, f32) {
            let sx = dot(v, right) * radius;
            let sy = -dot(v, up) * radius;
            let sz = -dot(v, fwd);
            (center + vec2(sx, sy), sz)
        };

        // Draw subtle backdrop disc
        painter.circle_filled(
            center,
            28.0,
            Color32::from_rgba_unmultiplied(12, 16, 22, 175),
        );
        painter.circle_stroke(center, 28.0, Stroke::new(1.0, Color32::from_gray(55)));

        // Draw the 3 anatomical axes + 6 face labels sorted back-to-front
        let faces: [([f32; 3], &str, Color32); 6] = [
            (v_left, "L", Color32::from_rgb(120, 225, 160)),
            ([-v_left[0], -v_left[1], -v_left[2]], "R", Color32::from_rgb(120, 225, 160)),
            (v_ant, "A", Color32::from_rgb(255, 195, 95)),
            ([-v_ant[0], -v_ant[1], -v_ant[2]], "P", Color32::from_rgb(255, 195, 95)),
            (v_sup, "S", Color32::from_rgb(100, 195, 255)),
            ([-v_sup[0], -v_sup[1], -v_sup[2]], "I", Color32::from_rgb(100, 195, 255)),
        ];
        let mut projected: Vec<(Pos2, f32, &str, Color32)> = faces
            .iter()
            .map(|&(dir, lbl, col)| {
                let (p, z) = project(dir);
                (p, z, lbl, col)
            })
            .collect();
        projected.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (p, z, lbl, col) in projected {
            let alpha = if z >= 0.0 { 255 } else { 95 };
            let line_col = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), alpha);
            painter.line_segment([center, p], Stroke::new(if z >= 0.0 { 1.8 } else { 1.0 }, line_col));
            if z >= -0.15 {
                painter.text(
                    p,
                    Align2::CENTER_CENTER,
                    lbl,
                    FontId::proportional(10.5),
                    line_col,
                );
            }
        }
    }

    fn handle_series_drop(
        &mut self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        vp_idx: usize,
        view: Rect,
    ) {
        let Some(payload) = egui::DragAndDrop::payload::<(usize, usize)>(ui.ctx()) else {
            return;
        };
        let pointer_in = ui
            .input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()))
            .is_some_and(|p| view.contains(p));
        if !pointer_in {
            return;
        }
        painter.rect_stroke(
            view.shrink(2.0),
            0.0,
            Stroke::new(3.0, Color32::from_rgb(80, 200, 255)),
            egui::StrokeKind::Inside,
        );
        let drop_lbl = crate::i18n::l("Drop to load series", "Soltar para cargar serie");
        let pill = Rect::from_center_size(view.center(), vec2(170.0, 28.0));
        painter.rect_filled(pill, 6.0, Color32::from_rgba_unmultiplied(20, 65, 110, 225));
        painter.rect_stroke(
            pill,
            6.0,
            Stroke::new(1.5, Color32::from_rgb(100, 205, 255)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            pill.center(),
            Align2::CENTER_CENTER,
            drop_lbl,
            FontId::proportional(12.5),
            Color32::WHITE,
        );

        if ui.input(|i| i.pointer.any_released()) {
            let (si, ri) = *payload;
            egui::DragAndDrop::clear_payload(ui.ctx());
            self.active_viewport = vp_idx;
            self.assign_series_to_viewport(vp_idx, Some((si, ri)));
            if ui.input(|i| i.modifiers.shift) {
                self.viewports[vp_idx].mpr_enabled = true;
            }
        }
    }

    fn viewport_context_menu(&mut self, response: &egui::Response, vp_idx: usize) {
        response.context_menu(|ui| {
            self.active_viewport = vp_idx;
            let tr = crate::i18n::tr(self.lang);

            // Quick-tool icon palette at the top of the menu (2 compact rows)
            if !self.viewports[vp_idx].vr_enabled {
                use crate::ui::icons::{small_tool_button, Icon};
                let nav_tools: [(Icon, Tool, &str); 6] = [
                    (Icon::WindowLevel, Tool::WindowLevel, tr.wl_hover),
                    (Icon::Scroll, Tool::Scroll, tr.scroll_hover),
                    (Icon::Pan, Tool::Pan, tr.pan_hover),
                    (Icon::Zoom, Tool::Zoom, tr.zoom_hover),
                    (Icon::Rotate, Tool::Rotate, tr.rot_hover),
                    (Icon::Orbit, Tool::Orbit3D, tr.orbit_3d_hover),
                ];
                let roi_tools: [(Icon, Tool, &str); 14] = [
                    (Icon::Length, Tool::Length, tr.roi_length),
                    (Icon::Angle, Tool::Angle, tr.roi_angle),
                    (Icon::Cobb, Tool::CobbAngle, tr.roi_cobb),
                    (Icon::Arrow, Tool::Arrow, tr.roi_arrow),
                    (Icon::Oval, Tool::Oval, tr.roi_oval),
                    (Icon::Rectangle, Tool::Rect, tr.roi_rect),
                    (Icon::Polygon, Tool::Polygon, tr.roi_polygon),
                    (Icon::OpenPolygon, Tool::OpenPolygon, crate::i18n::l("Open polygon (length along a path)", "Polígono abierto (longitud de un trazado)")),
                    (Icon::Pencil, Tool::Pencil, tr.roi_pencil),
                    (Icon::Pencil, Tool::Brush, crate::i18n::l("Brush (painted mask)", "Pincel (máscara pintada)")),
                    (Icon::Oval, Tool::Repulsor, crate::i18n::l("Repulsor (push ROI contour)", "Repulsor (empujar contorno ROI)")),
                    (Icon::Anatomy, Tool::BoneRemoval, crate::i18n::l("Bone Removal (CT click)", "Eliminar hueso (clic en TC)")),
                    (Icon::Point, Tool::Point, tr.roi_point),
                    (Icon::Curve, Tool::CurvedPath, tr.roi_curve),
                ];
                for row in [&nav_tools[..], &roi_tools[..]] {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for &(icon, t, tip) in row {
                            if small_tool_button(ui, icon, self.tool == t)
                                .on_hover_text(tip)
                                .clicked()
                            {
                                self.tool = t;
                                self.drawing.clear();
                                self.angle_pending = None;
                                self.cobb_pending = None;
                                ui.close();
                            }
                        }
                    });
                }
                ui.separator();
            }

            let copy_lbl = crate::i18n::l("Copy anonymized image (Ctrl+C)", "Copiar imagen anonimizada (Ctrl+C)");
            if ui.button(copy_lbl).clicked() {
                self.request_copy_active_viewport(ui.ctx());
                ui.close();
            }

            if !self.viewports[vp_idx].vr_enabled && self.viewports[vp_idx].selected.is_some() {
                let is_key = self.is_viewport_key_image(vp_idx);
                let key_lbl = if is_key { crate::i18n::l("☆ Unmark Key Image (K)", "☆ Quitar de imágenes clave (K)") } else { crate::i18n::l("★ Mark as Key Image (K)", "★ Marcar como imagen clave (K)") };
                if ui.button(key_lbl).clicked() {
                    self.toggle_viewport_key_image(vp_idx);
                    ui.close();
                }
                let lm_add_lbl = crate::i18n::l("Add 3D Landmark here", "Agregar marcador 3D aquí");
                if ui.button(lm_add_lbl).clicked() {
                    self.add_3d_landmark_at_viewport(vp_idx);
                    ui.close();
                }
                let lm_list_lbl = crate::i18n::l("3D Landmarks (2D · MPR · 3D VR)…", "Marcadores 3D (2D · MPR · VR 3D)…");
                if ui.button(lm_list_lbl).clicked() {
                    self.show_markups_modal = true;
                    ui.close();
                }
                let stamp_ctx = if self.spine_stamp.active {
                    crate::i18n::l("■ Stop Spine / Rib Auto-Stamp", "■ Detener sellado columna/costillas")
                } else {
                    crate::i18n::l("✦ Spine / Rib Auto-Stamp…", "✦ Sellado columna / costillas…")
                };
                if ui.button(stamp_ctx).clicked() {
                    self.spine_stamp.active = !self.spine_stamp.active;
                    if self.spine_stamp.active {
                        self.show_markups_modal = true;
                    }
                    ui.close();
                }
            }

            // Switch series in this viewport directly from the canvas
            if let Some((si, cur_ri)) = self.viewports[vp_idx].selected
                && let Some(study) = self.study_at(si)
                && study.series.len() > 1
            {
                let series_items: Vec<(usize, String)> = study
                    .series
                    .iter()
                    .enumerate()
                    .map(|(ri, s)| {
                        let desc = if s.description.is_empty() {
                            "(no description)"
                        } else {
                            s.description.as_str()
                        };
                        (
                            ri,
                            format!(
                                "{} Se {} [{}] · {}",
                                s.modality,
                                s.number,
                                s.dominant_plane.badge(),
                                desc
                            ),
                        )
                    })
                    .collect();
                let switch_lbl = crate::i18n::l("Switch series", "Cambiar serie");
                ui.menu_button(switch_lbl, |ui| {
                    for (ri, lbl) in &series_items {
                        if ui.selectable_label(*ri == cur_ri, lbl).clicked() {
                            self.assign_series_to_viewport(vp_idx, Some((si, *ri)));
                            ui.close();
                        }
                    }
                });
            }

            ui.menu_button(tr.export_menu, |ui| {
                if ui.button(tr.export_png).clicked() {
                    self.export_active_png();
                    ui.close();
                }
                if ui
                    .button(crate::i18n::l(
                        "Export Image as DICOM (16-bit)…",
                        "Exportar imagen como DICOM (16 bits)…",
                    ))
                    .clicked()
                {
                    self.export_active_dicom();
                    ui.close();
                }
                if ui.button(tr.export_anon_dicom).clicked() {
                    self.export_active_anonymized_dicom();
                    ui.close();
                }
                if ui.button(crate::i18n::l("Export as Teaching Case…", "Exportar como caso docente…")).clicked() {
                    self.open_teaching_export();
                    ui.close();
                }
                ui.menu_button(crate::i18n::l("Scanner Blanking Template", "Plantilla de borrado del equipo"), |ui| {
                    if ui
                        .button(crate::i18n::l("Save Rectangles Drawn Here", "Guardar los rectángulos dibujados aquí"))
                        .on_hover_text(crate::i18n::l(
                            "Rectangles drawn over burned-in patient text on this image are blanked in every anonymized copy from the same scanner and image size",
                            "Los rectángulos dibujados sobre el texto del paciente grabado en esta imagen se borran en cada copia anonimizada del mismo equipo y tamaño de imagen",
                        ))
                        .clicked()
                    {
                        self.save_blanking_template();
                        ui.close();
                    }
                    if ui.button(crate::i18n::l("Remove This Scanner's Template", "Eliminar la plantilla de este equipo")).clicked() {
                        self.remove_blanking_template();
                        ui.close();
                    }
                });
                if ui
                    .button(crate::i18n::l("Export Study for CD / USB (DICOMDIR)…", "Exportar estudio para CD / USB (DICOMDIR)…"))
                    .on_hover_text(crate::i18n::l(
                        "Copies the study into a folder with a DICOMDIR index, the layout other viewers and CD players expect",
                        "Copia el estudio en una carpeta con un índice DICOMDIR, la estructura que esperan otros visores y los CD",
                    ))
                    .clicked()
                {
                    self.export_study_dicomdir();
                    ui.close();
                }
                    ui.menu_button(crate::i18n::l("Share Study (with a page to open first)", "Compartir estudio (con una página para abrir primero)"), |ui| {
                        if ui.button(crate::i18n::l("As a Folder…", "Como carpeta…")).clicked() {
                            self.export_share_package(false);
                            ui.close();
                        }
                        if ui.button(crate::i18n::l("As a Zip File…", "Como archivo zip…")).clicked() {
                            self.export_share_package(true);
                            ui.close();
                        }
                    });
                if self.viewports[vp_idx].selected.is_some() {
                    ui.separator();
                    let report_lbl = crate::i18n::l("Write Report…", "Escribir informe…");
                    if ui.button(report_lbl).clicked() {
                        self.open_report_editor();
                        ui.close();
                    }
                    let film_lbl = crate::i18n::l("Film Sheet Composer (PDF)…", "Compositor de Placas (PDF)…");
                    if ui.button(film_lbl).clicked() {
                        self.open_film_composer();
                        ui.close();
                    }
                    if ui.button(crate::i18n::l("Save Measurements to Study (DICOM SR)", "Guardar mediciones en el estudio (DICOM SR)")).on_hover_text(crate::i18n::l("Writes the measurements and key images as DICOM documents into the study's folder, so they go with it to a PACS or another viewer", "Escribe las mediciones y las imágenes clave como documentos DICOM en la carpeta del estudio, para que viajen con él a un PACS u otro visor")).clicked() {
                        self.save_measurements_to_study();
                        ui.close();
                    }
                    if ui.button(crate::i18n::l("Load Measurements from the Study's Reports", "Cargar mediciones de los informes del estudio")).clicked() {
                        self.load_measurements_from_reports();
                        ui.close();
                    }
                }
                if let Some((si, _)) = self.viewports[vp_idx].selected {
                    let key_cnt = self.study_key_image_count(si);
                    if key_cnt > 0 {
                        ui.separator();
                        let exp_key_lbl = crate::i18n::lf("★ Export key images report ({key_cnt})…", "★ Exportar informe de imágenes clave ({key_cnt})…", &[("key_cnt", &key_cnt)]);
                        if ui.button(exp_key_lbl).clicked() {
                            self.export_key_images_png();
                            ui.close();
                        }
                    }
                }
            });
            ui.separator();

            let has_series = self.viewports[vp_idx].selected.is_some();
            let has_vol = self.viewport_volume(vp_idx).is_some();
            if has_series {
                let mut mpr_on = self.viewports[vp_idx].mpr_enabled;
                if ui.toggle_value(&mut mpr_on, tr.mpr_3d).changed() {
                    if mpr_on {
                        self.viewports[vp_idx].vr_enabled = false;
                        self.request_mpr_mode(vp_idx, false);
                    } else {
                        self.disable_viewport_mpr(vp_idx);
                    }
                    ui.close();
                }
                if has_vol && !self.ortho_mpr_active {
                    let mut vr_on = self.viewports[vp_idx].vr_enabled;
                    if ui.toggle_value(&mut vr_on, "3D VR").changed() {
                        self.viewports[vp_idx].vr_enabled = vr_on;
                        if vr_on {
                            self.disable_viewport_mpr(vp_idx);
                        }
                        ui.close();
                    }
                }
                let mut ortho_on = self.ortho_mpr_active;
                if ui.toggle_value(&mut ortho_on, tr.ortho_mpr).changed() {
                    if ortho_on {
                        self.viewports[vp_idx].mosaic_grid = 1;
                        self.request_mpr_mode(vp_idx, true);
                    } else {
                        self.toggle_orthogonal_mpr();
                    }
                    ui.close();
                }
                if self.viewport_slice_count(vp_idx) > 1 {
                    ui.menu_button(
                        crate::i18n::l("Mosaic (Lightbox)", "Mosaico (Negatoscopio)"),
                        |ui| {
                            let cur_g = self.viewports[vp_idx].mosaic_grid;
                            for (g, lbl) in [
                                (1u8, crate::i18n::l("Off (1×1)", "Desactivado (1×1)")),
                                (2u8, crate::i18n::l("2×2 (4 slices)", "2×2 (4 cortes)")),
                                (3u8, crate::i18n::l("3×3 (9 slices)", "3×3 (9 cortes)")),
                                (4u8, crate::i18n::l("4×4 (16 slices)", "4×4 (16 cortes)")),
                            ] {
                                let text = if cur_g == g {
                                    format!("✓ {lbl}")
                                } else {
                                    lbl.to_string()
                                };
                                if ui.button(text).clicked() {
                                    self.viewports[vp_idx].mosaic_grid = g;
                                    if g > 1 {
                                        self.disable_viewport_mpr(vp_idx);
                                        self.viewports[vp_idx].vr_enabled = false;
                                    }
                                    ui.close();
                                }
                            }
                        },
                    );
                }
                ui.separator();
            }

            let presets_list: Vec<(String, Window)> = self
                .presets
                .hot_key_order()
                .into_iter()
                .filter_map(|e| Some((e.name.clone(), e.window?)))
                .collect();
            if !presets_list.is_empty() {
                ui.menu_button("WL / WW", |ui| {
                    if ui.button(tr.preset_default).clicked() {
                        self.set_active_window(None);
                        ui.close();
                    }
                    ui.separator();
                    for (name, w) in &presets_list {
                        if ui.button(name).clicked() {
                            self.set_active_window(Some(*w));
                            ui.close();
                        }
                    }
                });
            }

            if !self.viewports[vp_idx].vr_enabled {
                let cur_conv = self.viewports[vp_idx].convolution_idx;
                ui.menu_button(tr.filter_prefix, |ui| {
                    if ui
                        .selectable_label(cur_conv.is_none(), tr.filter_no_filter)
                        .clicked()
                    {
                        let vp = &mut self.viewports[vp_idx];
                        vp.convolution_idx = None;
                        vp.conv_cached = None;
                        ui.close();
                    }
                    ui.separator();
                    for (idx, k) in FACTORY_CONVOLUTIONS.iter().enumerate() {
                        if ui.selectable_label(cur_conv == Some(idx), k.name).clicked() {
                            let vp = &mut self.viewports[vp_idx];
                            vp.convolution_idx = Some(idx);
                            vp.conv_cached = None;
                            ui.close();
                        }
                    }
                });
            }

            let transform_lbl = crate::i18n::l("Transform", "Transformar");
            ui.menu_button(transform_lbl, |ui| {
                if ui.button(tr.rotate_ccw).clicked() {
                    let next_rot = (self.viewports[vp_idx].rotation - 90.0).rem_euclid(360.0);
                    self.viewports[vp_idx].rotation = next_rot;
                    self.sync_rotation_from(vp_idx, -90.0);
                    ui.close();
                }
                if ui.button(tr.rotate_cw).clicked() {
                    let next_rot = (self.viewports[vp_idx].rotation + 90.0).rem_euclid(360.0);
                    self.viewports[vp_idx].rotation = next_rot;
                    self.sync_rotation_from(vp_idx, 90.0);
                    ui.close();
                }
                let mut xf = self.viewports[vp_idx].x_flipped;
                if ui.toggle_value(&mut xf, tr.flip_h).changed() {
                    self.viewports[vp_idx].x_flipped = xf;
                }
                let mut yf = self.viewports[vp_idx].y_flipped;
                if ui.toggle_value(&mut yf, tr.flip_v).changed() {
                    self.viewports[vp_idx].y_flipped = yf;
                }
                ui.toggle_value(&mut self.viewports[vp_idx].invert, tr.invert);
            });

            if !self.viewports[vp_idx].vr_enabled {
                let cur_slice = self.viewports[vp_idx].slice;
                let cur_mk = self.viewport_slice_key(vp_idx, cur_slice).and_then(|key| {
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
                });
                if let Some(mk) = cur_mk.as_ref()
                    && let Some(len_px) = self.measures.get(mk).and_then(|v| {
                        v.iter().rev().find_map(|m| match m {
                            crate::app::Measure::Length(a, b) => Some(a.distance(*b) as f64),
                            _ => None,
                        })
                    })
                    && len_px > 0.0
                {
                    let cal_lbl = crate::i18n::l("Calibrate from last length…", "Calibrar desde última longitud…");
                    if ui.button(cal_lbl).clicked() {
                        self.calibrate_last_len_px = len_px;
                        self.show_calibrate_modal = true;
                        ui.close();
                    }
                }
                if self.mmode_line(vp_idx).is_some()
                    && ui
                        .button(crate::i18n::l("Anatomical M-mode along this line", "Modo M anatómico a lo largo de esta línea"))
                        .on_hover_text(crate::i18n::l(
                            "Reads a time-and-depth strip from this loop along the last length or open polygon, and saves it into the study",
                            "Lee una tira de tiempo y profundidad de este bucle a lo largo de la última longitud o polígono abierto, y la guarda en el estudio",
                        ))
                        .clicked()
                {
                    self.make_anatomical_mmode(vp_idx);
                    ui.close();
                }
                if let Some(sel) = self.viewports[vp_idx].selected
                    && self.series_spacing_override.contains_key(&sel)
                {
                    let rst_lbl = crate::i18n::l("Reset calibration", "Restablecer calibración");
                    if ui.button(rst_lbl).clicked() {
                        self.series_spacing_override.remove(&sel);
                        ui.close();
                    }
                }
                if let Some(mk) = cur_mk.as_ref()
                    && let Some((ref sp, sfr, idx)) = self.selected_roi.clone()
                    && *sp == mk.0
                    && sfr == mk.1
                    && let Some(sel_m) = self.measures.get(mk).and_then(|v| v.get(idx))
                {
                    if let crate::app::Measure::Arrow { text, .. } = sel_m {
                        let edit_lbl = crate::i18n::l("Edit Arrow text…", "Editar texto de flecha…");
                        if ui.button(edit_lbl).clicked() {
                            self.arrow_edit_target = Some((sp.clone(), sfr, idx));
                            self.arrow_edit_text = text.clone();
                            ui.close();
                        }
                    }
                    let del_lbl = crate::i18n::l("Delete selected ROI", "Eliminar ROI seleccionado");
                    if ui.button(del_lbl).clicked() {
                        self.delete_selected_or_last_roi(vp_idx);
                        ui.close();
                    }
                }
                if cur_mk
                    .as_ref()
                    .and_then(|mk| self.measures.get(mk))
                    .is_some_and(|v| !v.is_empty())
                {
                    let mirror_lbl = crate::i18n::l("Mirror ROI (L↔R)", "Espejar ROI (I↔D)");
                    if ui.button(mirror_lbl).clicked() {
                        self.mirror_selected_roi_horizontal(vp_idx);
                        ui.close();
                    }
                    let cell_count = self.tiling.cell_count();
                    let my_group = self.viewports[vp_idx].link_group;
                    let has_other_vp = (0..cell_count).any(|i| {
                        i != vp_idx
                            && self.viewports[i].selected.is_some()
                            && (my_group == 0 || self.viewports[i].link_group == my_group)
                    });
                    if has_other_vp {
                        let clone_lbl = if my_group > 0 {
                            crate::i18n::l(
                                "Clone ROI to Linked Viewports",
                                "Clonar ROI a visores enlazados",
                            )
                        } else {
                            crate::i18n::l(
                                "Clone ROI to Other Viewports",
                                "Clonar ROI a otros visores",
                            )
                        };
                        if ui.button(clone_lbl).clicked() {
                            self.clone_roi_to_linked_viewports(vp_idx);
                            ui.close();
                        }
                    }
                    let hist_lbl = if self.show_roi_histogram { crate::i18n::l("Hide ROI Histogram / Profile", "Ocultar histograma / perfil ROI") } else { crate::i18n::l("Show ROI Histogram / Profile", "Mostrar histograma / perfil ROI") };
                    if ui.button(hist_lbl).clicked() {
                        self.show_roi_histogram = !self.show_roi_histogram;
                        ui.close();
                    }
                    let copy_roi_lbl = crate::i18n::l("Copy ROI(s)", "Copiar ROI(s)");
                    if ui.button(copy_roi_lbl).clicked() {
                        self.copy_active_rois(vp_idx);
                        ui.close();
                    }
                }
                if self.roi_clipboard.is_some() {
                    let paste_roi_lbl = crate::i18n::l("Paste ROI(s)", "Pegar ROI(s)");
                    if ui.button(paste_roi_lbl).clicked() {
                        self.paste_rois_to_viewport(vp_idx);
                        ui.close();
                    }
                }
                if ui.button(tr.clear_rois).clicked() {
                    self.clear_rois_for_viewport(vp_idx);
                    ui.close();
                }
            }
            let recenter_lbl = crate::i18n::l("Recenter image", "Centrar imagen");
            if ui.button(recenter_lbl).clicked() {
                self.viewports[vp_idx].pan = Vec2::ZERO;
                ui.close();
            }

            ui.separator();
            if self.tiling.cell_count() > 1 {
                let is_max = self.maximized_viewport == Some(vp_idx);
                let max_lbl = if is_max { crate::i18n::l("Restore grid", "Restaurar cuadrícula") } else { crate::i18n::l("Maximize viewport", "Maximizar visor") };
                if ui.button(max_lbl).clicked() {
                    self.maximized_viewport = if is_max { None } else { Some(vp_idx) };
                    ui.close();
                }
            }
            let mut images_only = !self.show_annotations;
            let img_only_lbl = crate::i18n::l("Images only (hide HUD)", "Solo imágenes (ocultar HUD)");
            if ui.toggle_value(&mut images_only, img_only_lbl).changed() {
                self.set_annotation_level(if images_only {
                    AnnotationLevel::Off
                } else {
                    AnnotationLevel::Full
                });
            }
            if ui
                .button(format!(
                    "{}: {}",
                    crate::i18n::l("Cycle overlays", "Rotar anotaciones"),
                    self.annotation_level.label()
                ))
                .clicked()
            {
                self.cycle_annotation_level();
                ui.close();
            }
            if self.tiling.cell_count() > 1 && !self.ortho_mpr_active && self.viewports[vp_idx].selected.is_some() {
                let loaded_count = (0..self.tiling.cell_count())
                    .filter(|&i| self.viewports[i].selected.is_some())
                    .count();
                if loaded_count >= 2 {
                    let is_linked = self.is_viewport_linked(vp_idx);
                    let cmp_lbl = if is_linked {
                        crate::i18n::l("○ Unlink this viewport", "○ Desvincular este visor")
                    } else {
                        crate::i18n::l("🔗 Link & Compare this viewport", "🔗 Vincular y comparar este visor")
                    };
                    if ui.button(cmp_lbl).clicked() {
                        self.toggle_viewport_compare_link(vp_idx);
                        ui.close();
                    }
                    if loaded_count >= 3 {
                        let pick_lbl = if self.compare_pick_mode {
                            crate::i18n::l("✓ Finish picking viewports", "✓ Terminar selección de visores")
                        } else {
                            crate::i18n::l("Pick viewports to compare…", "Elegir visores para comparar…")
                        };
                        if ui.button(pick_lbl).clicked() {
                            self.compare_pick_mode = !self.compare_pick_mode;
                            ui.close();
                        }
                        if ui
                            .button(crate::i18n::l("Compare all visible viewports", "Comparar todos los visores visibles"))
                            .clicked()
                        {
                            self.compare_all_visible_viewports();
                            ui.close();
                        }
                    }
                }
            }
            if ui.button(tr.reset_viewport).clicked() {
                let vp = &mut self.viewports[vp_idx];
                vp.reset_view();
                vp.reset_clut();
                vp.invert = false;
                vp.mpr_enabled = false;
                vp.mpr_plane = None;
                vp.mpr_cached = None;
                self.set_active_window(None);
                ui.close();
            }
        });
    }

    /// Whether the magnifier shows: a measuring tool is active and the mouse
    /// button is down in the viewport, a handle is being dragged, or Alt is
    /// held while hovering (Ruthos `viewer.rs`).
    fn loupe_wanted(&self, ui: &egui::Ui, view: Rect) -> bool {
        if !self.loupe_enabled {
            return false;
        }
        let measuring = matches!(
            self.tool,
            Tool::Length
                | Tool::Angle
                | Tool::CobbAngle
                | Tool::Arrow
                | Tool::Oval
                | Tool::Rect
                | Tool::Polygon
                | Tool::OpenPolygon
                | Tool::Pencil
                | Tool::Point
                | Tool::CurvedPath
        );
        let (pos, primary, alt) = ui.input(|i| {
            (i.pointer.latest_pos(), i.pointer.primary_down(), i.modifiers.alt)
        });
        let Some(pos) = pos else { return false };
        if !view.contains(pos) {
            return false;
        }
        self.dragging_roi_handle.is_some() || (measuring && (primary || alt))
    }

    /// The magnifier (Ruthos `crates/ruthos-ui/src/loupe.rs`, LGPL-3.0-only):
    /// the same GPU image painted again, four times larger and without
    /// smoothing, in a square beside the pointer, with a pixel grid once the
    /// pixels are big enough to tell apart.
    #[allow(clippy::too_many_arguments)]
    fn draw_loupe(
        &self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        vp_idx: usize,
        view: Rect,
        img: Rect,
        frame: &Arc<Frame>,
        key: SliceKey,
        window: Window,
    ) {
        const MAGNIFICATION: f32 = 4.0;
        const SIZE: f32 = 160.0;
        let Some(pointer) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let rect = loupe_placement(view, pointer, SIZE);
        let c = rect.center();
        let big = Rect::from_min_max(
            c + (img.min - pointer) * MAGNIFICATION,
            c + (img.max - pointer) * MAGNIFICATION,
        );
        let p = painter.with_clip_rect(rect.intersect(view));
        p.rect_filled(rect, 0.0, Color32::BLACK);
        let mut cb = self.gpu_callback(ui, vp_idx, frame.clone(), key, big, window);
        cb.viewport_id = LOUPE_GPU_SLOT + vp_idx;
        cb.bilinear = false;
        p.add(cb.into_shape(rect.intersect(view)));

        // Pixel grid when one image pixel covers at least six screen points.
        let px = big.width() / frame.width.max(1) as f32;
        if px >= 6.0 {
            let grid = egui::Stroke::new(1.0, Color32::from_white_alpha(40));
            let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()]
                .map(|q| self.screen_to_pixel(vp_idx, big, frame, q));
            let (x0, x1) = corners.iter().fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q.x), b.max(q.x)));
            let (y0, y1) = corners.iter().fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q.y), b.max(q.y)));
            let (x0, x1) = (x0.floor().max(0.0), x1.ceil().min(frame.width as f32));
            let (y0, y1) = (y0.floor().max(0.0), y1.ceil().min(frame.height as f32));
            let mut x = x0;
            while x <= x1 {
                let a = self.pixel_to_screen(vp_idx, big, frame, pos2(x, y0));
                let b = self.pixel_to_screen(vp_idx, big, frame, pos2(x, y1));
                p.line_segment([a, b], grid);
                x += 1.0;
            }
            let mut y = y0;
            while y <= y1 {
                let a = self.pixel_to_screen(vp_idx, big, frame, pos2(x0, y));
                let b = self.pixel_to_screen(vp_idx, big, frame, pos2(x1, y));
                p.line_segment([a, b], grid);
                y += 1.0;
            }
        }

        // Crosshair with a clear centre, the frame and the magnification.
        let hair = egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 200));
        for d in [egui::Vec2::X, egui::Vec2::Y] {
            p.line_segment([c - d * 14.0, c - d * 4.0], hair);
            p.line_segment([c + d * 4.0, c + d * 14.0], hair);
        }
        p.rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(1.5, crate::ui::theme::accent()),
            egui::StrokeKind::Inside,
        );
        p.text(
            rect.right_bottom() - egui::vec2(4.0, 2.0),
            egui::Align2::RIGHT_BOTTOM,
            format!("{}\u{d7}", MAGNIFICATION as u32),
            egui::FontId::proportional(11.0),
            Color32::from_white_alpha(200),
        );
        ui.ctx().request_repaint();
    }

    fn gpu_callback(
        &self,
        ui: &egui::Ui,
        vp_idx: usize,
        frame: Arc<Frame>,
        key: SliceKey,
        img: Rect,
        window: Window,
    ) -> ImageCallback {
        let ppp = ui.ctx().pixels_per_point();
        let vp = &self.viewports[vp_idx];
        let invert = vp.effective_invert() != frame.inverts;
        let clut = self.active_clut_table(vp_idx);
        let uv_map = QuadUvMapping::from_orientation(vp.rotation, vp.x_flipped, vp.y_flipped);
        ImageCallback {
            viewport_id: vp_idx,
            frame,
            key,
            image_rect_px: Rect::from_min_max(
                pos2(img.min.x * ppp, img.min.y * ppp),
                pos2(img.max.x * ppp, img.max.y * ppp),
            ),
            window,
            invert,
            clut,
            uv_map,
            bilinear: self.gpu_bilinear,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_on_cpu(
        &mut self,
        ui: &egui::Ui,
        vp_idx: usize,
        painter: &egui::Painter,
        frame: &Frame,
        slice_key: SliceKey,
        img: Rect,
        window: Window,
    ) {
        let invert = self.viewports[vp_idx].effective_invert();
        let clut_name = self.viewports[vp_idx]
            .active_clut_name()
            .map(str::to_owned);
        let convolution_idx = self.viewports[vp_idx].convolution_idx;
        let clut = self.active_clut_table(vp_idx);
        let key = RenderKey {
            key: slice_key,
            center: window.level.to_bits() as u64,
            width: window.width.to_bits() as u64,
            invert,
            clut_name,
            convolution_idx,
        };
        let vp = &mut self.viewports[vp_idx];
        if vp.rendered.as_ref() != Some(&key) || vp.texture.is_none() {
            let rgba = frame.render_with_clut(window, invert, clut.as_ref());
            let image = ColorImage::from_rgba_unmultiplied(
                [frame.width as usize, frame.height as usize],
                &rgba,
            );
            match &mut vp.texture {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => {
                    let name = format!("slice-vp-{vp_idx}");
                    vp.texture = Some(ui.ctx().load_texture(name, image, TextureOptions::LINEAR));
                }
            }
            vp.rendered = Some(key);
        }
        if let Some(tex) = &vp.texture {
            painter.image(
                tex.id(),
                img,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        vp.last_gpu = None;
    }

    /// Renders an in-viewport `N×N` (`2×2`, `3×3`, or `4×4`) slice mosaic / lightbox page
    /// inside a single viewport cell using dedicated per-tile GPU slots.
    fn render_mosaic_viewport(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        vp_idx: usize,
        view: Rect,
        response: &egui::Response,
        slice_count: usize,
    ) {
        const MOSAIC_GPU_SLOT_BASE: usize = 2000;
        let g = self.viewports[vp_idx].mosaic_grid.clamp(2, 4) as usize;
        let per_page = g * g;
        let active_slice = self.viewports[vp_idx].slice.min(slice_count.saturating_sub(1));
        let page_start = (active_slice / per_page) * per_page;

        let Some((si, ri)) = self.viewports[vp_idx].selected else {
            return;
        };
        let header_h = 18.0f32;
        let grid_rect = Rect::from_min_max(
            pos2(view.min.x, view.min.y + header_h),
            pos2(view.max.x, (view.max.y - 26.0).max(view.min.y + header_h + 20.0)),
        );
        let cell_w = grid_rect.width() / g as f32;
        let cell_h = grid_rect.height() / g as f32;

        // Top lightbox banner.
        let page_num = active_slice / per_page + 1;
        let total_pages = slice_count.div_ceil(per_page);
        let banner = format!(
            "{} · {} {}/{}",
            crate::i18n::lf(
                "Mosaic {g}×{g} · Double-click a slice to zoom",
                "Mosaico {g}×{g} · Doble clic en un corte para ampliar",
                &[("g", &g)],
            ),
            crate::i18n::l("Page:", "Página:"),
            page_num,
            total_pages
        );
        painter.text(
            pos2(view.min.x + 8.0, view.min.y + 3.0),
            Align2::LEFT_TOP,
            banner,
            FontId::proportional(11.0),
            crate::ui::theme::accent_bright(),
        );

        let mut click_slice: Option<usize> = None;
        let mut dbl_click_slice: Option<usize> = None;
        let mut jobs: Vec<Job> = Vec::new();
        let interact_pos = response.interact_pointer_pos();
        let clicked = response.clicked();
        let dbl_clicked = response.double_clicked();

        for slot in 0..per_page {
            let sl_idx = page_start + slot;
            let r = slot / g;
            let c = slot % g;
            let tile_rect = Rect::from_min_size(
                pos2(
                    grid_rect.min.x + c as f32 * cell_w,
                    grid_rect.min.y + r as f32 * cell_h,
                ),
                vec2(cell_w, cell_h),
            )
            .shrink(1.5);
            painter.rect_filled(tile_rect, 0.0, Color32::BLACK);

            if sl_idx < slice_count {
                let key = SliceKey {
                    scan_gen: self.scan_gen,
                    study: si,
                    series: ri,
                    slice: sl_idx,
                };
                if let Some(frame) = self.cache.get(&key).cloned() {
                    let (rs, cs) = frame.spacing.unwrap_or((1.0, 1.0));
                    let m = rs.min(cs).max(1e-6);
                    let w_img = frame.width as f32 * (cs / m) as f32;
                    let h_img = frame.height as f32 * (rs / m) as f32;
                    let fit = (tile_rect.width() / w_img.max(1.0))
                        .min(tile_rect.height() / h_img.max(1.0));
                    let fit_r = Rect::from_center_size(
                        tile_rect.center(),
                        vec2(w_img * fit, h_img * fit),
                    );
                    let win = self.effective_window(vp_idx, &frame);
                    let mut cb = self.gpu_callback(ui, vp_idx, frame, key, fit_r, win);
                    cb.viewport_id = MOSAIC_GPU_SLOT_BASE + vp_idx * 16 + slot;
                    painter.add(cb.into_shape(tile_rect));
                } else {
                    if !self.failed.contains_key(&key)
                        && !self.loader.is_pending(key)
                        && let Some(sl) = self
                            .viewport_series(vp_idx)
                            .and_then(|s| s.slices.get(sl_idx))
                    {
                        jobs.push(Job {
                            key,
                            path: sl.path.clone(),
                            frame: sl.frame,
                            urgent: sl_idx == active_slice,
                            distance: slot,
                        });
                    }
                    painter.text(
                        tile_rect.center(),
                        Align2::CENTER_CENTER,
                        "…",
                        FontId::proportional(13.0),
                        Color32::from_gray(110),
                    );
                }

                let is_key = self
                    .viewport_series(vp_idx)
                    .and_then(|s| s.slices.get(sl_idx))
                    .is_some_and(|sl| self.key_images.contains(&(sl.path.clone(), sl.frame)));
                let badge = if is_key {
                    format!("★ {}/{}", sl_idx + 1, slice_count)
                } else {
                    format!("{}/{}", sl_idx + 1, slice_count)
                };
                painter.text(
                    pos2(tile_rect.min.x + 4.0, tile_rect.min.y + 2.0),
                    Align2::LEFT_TOP,
                    badge,
                    FontId::proportional(10.0),
                    if sl_idx == active_slice {
                        crate::ui::theme::accent_bright()
                    } else {
                        Color32::from_rgba_unmultiplied(230, 235, 240, 210)
                    },
                );

                if let Some(p) = interact_pos
                    && tile_rect.contains(p)
                {
                    if dbl_clicked {
                        dbl_click_slice = Some(sl_idx);
                    } else if clicked {
                        click_slice = Some(sl_idx);
                    }
                }
            }

            let stroke = if sl_idx == active_slice {
                Stroke::new(1.5, crate::ui::theme::accent_bright())
            } else {
                Stroke::new(0.6, Color32::from_gray(55))
            };
            painter.rect_stroke(tile_rect, 0.0, stroke, egui::StrokeKind::Inside);
        }

        for job in jobs {
            self.loader.request(job);
        }

        if let Some(sl) = dbl_click_slice {
            self.set_viewport_slice(vp_idx, sl as isize, false);
            self.viewports[vp_idx].mosaic_grid = 1;
        } else if let Some(sl) = click_slice {
            self.set_viewport_slice(vp_idx, sl as isize, false);
        }

        self.viewport_context_menu(response, vp_idx);
        self.draw_scrubber_bar(ui, painter, vp_idx, view);
        self.draw_viewport_border(painter, vp_idx, view);
        self.handle_series_drop(ui, painter, vp_idx, view);
    }

    fn handle_wheel(&mut self, ui: &egui::Ui, vp_idx: usize, response: &egui::Response) {
        if !response.hovered() {
            return;
        }
        let mut wheel_solo = false;
        let mut wheel_shift = false;
        let events = ui.input(|i| i.events.clone());
        for event in events {
            if let egui::Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } = event
            {
                let lines = match unit {
                    egui::MouseWheelUnit::Line => delta.y,
                    egui::MouseWheelUnit::Point => delta.y / 40.0,
                    egui::MouseWheelUnit::Page => delta.y * 10.0,
                };
                let sign = if self.mouse_bindings.invert_wheel {
                    -1.0
                } else {
                    1.0
                };
                if modifiers.ctrl || modifiers.command {
                    let z = &mut self.viewports[vp_idx].zoom;
                    *z = (*z * (1.0 + 0.1 * lines * sign)).clamp(0.05, 50.0);
                } else {
                    match self.mouse_bindings.wheel {
                        crate::settings::ScrollWheelAction::ScrollSlices => {
                            if modifiers.alt {
                                wheel_solo = true;
                            }
                            if modifiers.shift {
                                wheel_shift = true;
                            }
                            self.viewports[vp_idx].wheel_accum += lines * sign;
                        }
                        crate::settings::ScrollWheelAction::Zoom => {
                            let factor = (1.0 + 0.1 * lines * sign).clamp(0.5, 2.0);
                            let z = &mut self.viewports[vp_idx].zoom;
                            *z = (*z * factor).clamp(0.05, 50.0);
                            self.sync_zoom_from(vp_idx, factor);
                        }
                        crate::settings::ScrollWheelAction::WindowLevel => {
                            if let Some(frame) = self.viewport_frame(vp_idx) {
                                let prev = self.effective_window(vp_idx, frame);
                                let step = (prev.width.abs() * 0.04).max(1.0) * (lines * sign);
                                let next = crate::imaging::Window {
                                    level: prev.level + step,
                                    width: prev.width,
                                };
                                self.viewports[vp_idx].window = Some(next);
                                self.sync_window_delta(vp_idx, step, 0.0);
                            }
                        }
                    }
                }
            }
        }
        let steps = self.viewports[vp_idx].wheel_accum.trunc();
        if steps != 0.0 {
            self.viewports[vp_idx].wheel_accum -= steps;
            self.active_viewport = vp_idx;
            let prev_solo = self.solo_adjust;
            if wheel_solo {
                self.solo_adjust = true;
            }
            let mosaic_g = self.viewports[vp_idx].mosaic_grid;
            let mult = if mosaic_g > 1 && !wheel_shift {
                (mosaic_g as isize) * (mosaic_g as isize)
            } else {
                1
            };
            self.step_viewport_slice(vp_idx, -steps as isize * mult);
            if wheel_solo {
                self.solo_adjust = prev_solo;
                if self.link_cut {
                    self.pending_relock = Some(vp_idx);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_mouse_drag_action(
        &mut self,
        vp_idx: usize,
        action: crate::settings::MouseButtonAction,
        delta: egui::Vec2,
        response: &egui::Response,
        view: Rect,
        img: Rect,
        frame: &Frame,
    ) {
        use crate::settings::MouseButtonAction;
        match action {
            MouseButtonAction::None | MouseButtonAction::ActiveTool => {}
            MouseButtonAction::Pan => {
                self.viewports[vp_idx].pan += delta;
                if !response.ctx.input(|i| i.modifiers.alt) {
                    self.sync_pan_from(vp_idx, delta);
                }
            }
            MouseButtonAction::Zoom => {
                let zoom_scale = if self.precise_mouse_for_zoom {
                    self.precise_mouse_factor
                } else {
                    1.0
                };
                let factor = (-delta.y * zoom_scale / 200.0).exp();
                let z = &mut self.viewports[vp_idx].zoom;
                *z = (*z * factor).clamp(0.05, 50.0);
                self.sync_zoom_from(vp_idx, factor);
            }
            MouseButtonAction::WindowLevel => {
                if response.drag_started()
                    || self.wl_drag.map(|(id, _, _)| id) != Some(vp_idx)
                {
                    let origin = response.ctx.input(|i| i.pointer.press_origin());
                    if let Some(start) = origin.or(response.interact_pointer_pos()) {
                        let from = self.effective_window(vp_idx, frame);
                        self.wl_drag =
                            Some((vp_idx, start, drag::Drag::new(drag::Variant::Image, from)));
                    }
                }
                if let (Some((id, start, d)), Some(now)) =
                    (self.wl_drag, response.interact_pointer_pos())
                    && id == vp_idx
                {
                    let prev_w = self.effective_window(vp_idx, frame);
                    let dx = (now.x - start.x) as f64;
                    let dy = (start.y - now.y) as f64;
                    let next_w = d.window(dx, dy, None, 0, frame.slope);
                    self.viewports[vp_idx].window = Some(next_w);
                    let d_level = next_w.level - prev_w.level;
                    let d_width = next_w.width - prev_w.width;
                    if d_level.abs() > 1e-6 || d_width.abs() > 1e-6 {
                        self.sync_window_delta(vp_idx, d_level, d_width);
                    }
                }
                if response.drag_stopped() {
                    self.wl_drag = None;
                }
            }
            MouseButtonAction::ScrollSlices => {
                if response.drag_started()
                    || self.scroll_drag.map(|(id, _, _)| id) != Some(vp_idx)
                {
                    let origin = response.ctx.input(|i| i.pointer.press_origin());
                    if let Some(start) = origin.or(response.interact_pointer_pos()) {
                        self.scroll_drag = Some((vp_idx, start.y, self.viewports[vp_idx].slice));
                    }
                }
                if let (Some((id, start_y, start_slice)), Some(now)) =
                    (self.scroll_drag, response.interact_pointer_pos())
                    && id == vp_idx
                {
                    let n = self.viewport_slice_count(vp_idx);
                    if n > 1 {
                        let px_per_slice = (view.height() * 0.75 / n as f32).clamp(2.5, 14.0);
                        let delta_slices = ((now.y - start_y) / px_per_slice).round() as isize;
                        self.set_viewport_slice(
                            vp_idx,
                            start_slice as isize + delta_slices,
                            true,
                        );
                    }
                }
                if response.drag_stopped() {
                    self.scroll_drag = None;
                }
            }
            MouseButtonAction::Rotate => {
                let center = img.center();
                if response.drag_started()
                    || self.rot_drag.map(|(id, _, _)| id) != Some(vp_idx)
                {
                    let origin = response.ctx.input(|i| i.pointer.press_origin());
                    if let Some(start) = origin.or(response.interact_pointer_pos()) {
                        let a0 = (start.y - center.y).atan2(start.x - center.x).to_degrees();
                        self.rot_drag = Some((vp_idx, a0, self.viewports[vp_idx].rotation));
                    }
                }
                if let (Some((id, last_a, init_rot)), Some(now)) =
                    (self.rot_drag, response.interact_pointer_pos())
                    && id == vp_idx
                {
                    let a1 = (now.y - center.y).atan2(now.x - center.x).to_degrees();
                    let alone = response
                        .ctx
                        .input(|i| i.modifiers.command || i.modifiers.ctrl || i.modifiers.alt);
                    if alone
                        && self.viewports[vp_idx].mpr_enabled
                        && let Some(mut plane) = self.effective_mpr_plane(vp_idx)
                    {
                        let step_deg = (a1 - last_a + 540.0).rem_euclid(360.0) - 180.0;
                        if step_deg.abs() > 1e-4 {
                            plane.orbit_3d(0.0, 0.0, -(step_deg as f64));
                            self.set_viewport_mpr_plane(vp_idx, plane, true);
                            if self.link_cut {
                                self.pending_relock = Some(vp_idx);
                            }
                        }
                        self.rot_drag = Some((vp_idx, a1, init_rot));
                    } else {
                        let next_rot = (init_rot + (a1 - last_a)).rem_euclid(360.0);
                        let prev_rot = self.viewports[vp_idx].rotation;
                        self.viewports[vp_idx].rotation = next_rot;
                        if !alone {
                            let step = (next_rot - prev_rot + 540.0).rem_euclid(360.0) - 180.0;
                            self.sync_rotation_from(vp_idx, step);
                        }
                    }
                }
                if response.drag_stopped() {
                    self.rot_drag = None;
                }
            }
        }
    }

    fn handle_drag(
        &mut self,
        vp_idx: usize,
        response: &egui::Response,
        view: Rect,
        frame: &Frame,
    ) {
        if self.compare_pick_mode {
            return;
        }
        if response.double_clicked() {
            if self.tool == Tool::CurvedPath && self.drawing.len() >= 3 {
                self.finish_curved_path(vp_idx, frame);
            } else if self.tool == Tool::Polygon && self.drawing.len() >= 3 {
                let pts = std::mem::take(&mut self.drawing);
                self.drawing_lps.clear();
                if let Some(k) = self.viewport_measure_key(vp_idx) {
                    self.commit_single_roi(k, Measure::Polygon(pts));
                }
            } else if self.tool == Tool::OpenPolygon
                && (self.drawing.len() >= 2 || self.drawing_lps.len() >= 2)
            {
                // The double-click's own first click added a point on the last one.
                let mut pts = std::mem::take(&mut self.drawing);
                let mut lps_pts = std::mem::take(&mut self.drawing_lps);
                if pts.len() > 2 && pts[pts.len() - 1].distance(pts[pts.len() - 2]) < 1.0 {
                    pts.pop();
                    if lps_pts.len() > pts.len() {
                        lps_pts.pop();
                    }
                }
                let spans_slices = lps_pts.len() >= 2
                    && lps_pts.iter().any(|(_, k)| *k != lps_pts[0].1);
                if spans_slices {
                    let anchor = lps_pts[0].1.clone();
                    let vertices: Vec<[f64; 3]> = lps_pts.into_iter().map(|(p, _)| p).collect();
                    let series_uid = self
                        .viewport_series(vp_idx)
                        .map(|s| s.uid.clone())
                        .unwrap_or_default();
                    let for_uid = frame.frame_of_reference_uid.clone().unwrap_or_default();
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
                    && let Some(k) = self.viewport_measure_key(vp_idx)
                {
                    self.commit_single_roi(k, Measure::OpenPolygon(pts));
                }
            } else if self.ortho_mpr_active
                || (self.tiling.cell_count() <= 1 && self.maximized_viewport.is_none())
            {
                // With several viewports, double-click maximises instead (see
                // `render_single_viewport`), keeping the zoom and pan as they were.
                self.viewports[vp_idx].reset_view();
                if self.ortho_mpr_active || self.link_zoom {
                    let count = self.tiling.cell_count();
                    for i in 0..count {
                        if self.are_viewports_linked(vp_idx, i) && self.viewports[i].selected.is_some() {
                            self.viewports[i].reset_view();
                        }
                    }
                }
            }
            return;
        }
        let delta = response.drag_delta();
        let img = self.image_rect(vp_idx, view, frame);
        let pointer_px = response
            .interact_pointer_pos()
            .map(|p| self.screen_to_pixel(vp_idx, img, frame, p));

        if response.dragged_by(egui::PointerButton::Middle) {
            let act = self.mouse_bindings.middle_drag;
            if act != crate::settings::MouseButtonAction::ActiveTool {
                self.apply_mouse_drag_action(vp_idx, act, delta, response, view, img, frame);
                return;
            }
        }
        if response.dragged_by(egui::PointerButton::Extra1) {
            let act = self.mouse_bindings.side_back_drag;
            if act != crate::settings::MouseButtonAction::ActiveTool {
                self.apply_mouse_drag_action(vp_idx, act, delta, response, view, img, frame);
                return;
            }
        }
        if response.dragged_by(egui::PointerButton::Extra2) {
            let act = self.mouse_bindings.side_forward_drag;
            if act != crate::settings::MouseButtonAction::ActiveTool {
                self.apply_mouse_drag_action(vp_idx, act, delta, response, view, img, frame);
                return;
            }
        }
        // On macOS, Ctrl+Left-Drag is translated by AppKit to Secondary button;
        // let Ctrl+Rotate / Ctrl+Orbit3D route to the rotation tool instead of Right-drag action.
        let ctrl_rotate_secondary = matches!(self.tool, Tool::Rotate | Tool::Orbit3D)
            && response.ctx.input(|i| i.modifiers.ctrl)
            && response.dragged_by(egui::PointerButton::Secondary);
        if response.dragged_by(egui::PointerButton::Secondary) && !ctrl_rotate_secondary {
            let act = self.mouse_bindings.right_drag;
            if act != crate::settings::MouseButtonAction::ActiveTool {
                self.apply_mouse_drag_action(vp_idx, act, delta, response, view, img, frame);
                return;
            }
        }

        let is_drag = response.dragged_by(egui::PointerButton::Primary)
            || ctrl_rotate_secondary
            || response.drag_stopped();
        let is_click = response.clicked();
        if !is_drag && !is_click {
            return;
        }
        if response.drag_stopped() {
            // Clear any transient drag states started by non-primary buttons.
            if !response.dragged_by(egui::PointerButton::Primary) {
                self.wl_drag = None;
                self.scroll_drag = None;
                self.rot_drag = None;
            }
        }

        let frame_plane = crate::roi::patient_space::RoiImagePlane::from_frame_geometry(frame);
        let slab_thick = self.viewports[vp_idx]
            .mpr_plane
            .as_ref()
            .filter(|p| p.slab_mode != crate::volume::SlabMode::Thin && p.slab_thickness_mm > 0.0)
            .map(|p| p.slab_thickness_mm);
        let frame_slab = crate::roi::patient_space::RoiPathSlab::for_frame(frame, slab_thick);

        // 1) Continue dragging an existing ROI handle if active.
        if let Some((ref sp, sfr, m_idx, h_idx)) = self.dragging_roi_handle.clone() {
            let key = (sp.clone(), sfr);
            let effective_px = if self.precise_mouse_for_measuring {
                if let Some(cur_scr) = response.interact_pointer_pos() {
                    let prev_scr = self.roi_drag_last_scr.unwrap_or(cur_scr);
                    let scaled_scr = prev_scr + (cur_scr - prev_scr) * self.precise_mouse_factor;
                    self.roi_drag_last_scr = Some(scaled_scr);
                    Some(self.screen_to_pixel(vp_idx, img, frame, scaled_scr))
                } else {
                    pointer_px.or(self.hover_px)
                }
            } else {
                pointer_px.or(self.hover_px)
            };
            if let Some(px) = effective_px
                && let Some(list) = self.measures.get_mut(&key)
                && let Some(m) = list.get_mut(m_idx)
            {
                if m.is_volume_measure() {
                    if let Some(plane) = frame_plane.as_ref()
                        && let Some(lps) = plane.patient_point([px.x as f64, px.y as f64])
                    {
                        set_volume_measure_handle(m, h_idx, lps);
                    }
                } else {
                    set_measure_handle(m, h_idx, px);
                }
            }
            if response.drag_stopped() {
                // A handle dragged onto its opposite would leave an empty ROI: put it back.
                let original = self.roi_handle_original.take();
                let mut before_list: Option<Vec<Measure>> = None;
                if let Some(list) = self.measures.get_mut(&key)
                    && let Some(m) = list.get_mut(m_idx)
                {
                    if m.is_degenerate()
                        && let Some(orig) = original
                    {
                        *m = orig;
                    } else if let Some(orig) = original
                        && orig != *m
                    {
                        let mut prev = list.clone();
                        prev[m_idx] = orig;
                        before_list = Some(prev);
                    }
                }
                if let Some(prev) = before_list {
                    self.record_completed_roi_edit(key, prev);
                } else {
                    self.persist_measures_for(&key);
                }
                self.dragging_roi_handle = None;
                self.roi_drag_last_scr = None;
            }
            return;
        }

        // 1b) Continue dragging an entire ROI body if active.
        if let Some((ref sp, sfr, m_idx, last_px)) = self.dragging_roi_body.clone() {
            let key = (sp.clone(), sfr);
            if let Some(cur_px) = pointer_px.or(self.hover_px) {
                let scale = if self.precise_mouse_for_measuring {
                    self.precise_mouse_factor
                } else {
                    1.0
                };
                let delta_px = (cur_px - last_px) * scale;
                if delta_px.length_sq() > 0.0
                    && let Some(list) = self.measures.get_mut(&key)
                    && let Some(m) = list.get_mut(m_idx)
                {
                    if m.is_volume_measure() {
                        if let Some(plane) = frame_plane.as_ref() {
                            translate_volume_measure(m, delta_px, plane);
                        }
                    } else {
                        translate_measure(m, delta_px);
                    }
                }
                self.dragging_roi_body = Some((sp.clone(), sfr, m_idx, cur_px));
            }
            if response.drag_stopped() {
                let original = self.roi_handle_original.take();
                let mut before_list: Option<Vec<Measure>> = None;
                if let Some(orig) = original
                    && let Some(list) = self.measures.get(&key)
                    && let Some(cur_m) = list.get(m_idx)
                    && orig != *cur_m
                {
                    let mut prev = list.clone();
                    prev[m_idx] = orig;
                    before_list = Some(prev);
                }
                if let Some(prev) = before_list {
                    self.record_completed_roi_edit(key, prev);
                } else {
                    self.persist_measures_for(&key);
                }
                self.dragging_roi_body = None;
                self.roi_drag_last_scr = None;
            }
            return;
        }

        // Collect all ROIs currently visible on this viewport (planar ROIs on this slice +
        // cross-slice patient-space ROIs belonging to this series/frame of reference).
        let cur_k = self.viewport_measure_key(vp_idx);
        let visible_rois = |app: &Self| -> Vec<((PathBuf, u32), usize, Measure)> {
            let mut out = Vec::new();
            if let Some(ref k) = cur_k
                && let Some(list) = app.measures.get(k)
            {
                for (idx, m) in list.iter().enumerate() {
                    if !m.is_volume_measure() {
                        out.push((k.clone(), idx, m.clone()));
                    }
                }
            }
            out.extend(app.volume_measures_for_viewport(vp_idx, frame));
            out
        };

        // 2) Start dragging an ROI handle (or center move dot / interior) if primary drag starts on it.
        if response.drag_started()
            && self.drawing.is_empty()
            && self.drawing_lps.is_empty()
            && self.angle_pending.is_none()
            && self.cobb_pending.is_none()
            && !matches!(self.tool, Tool::Brush | Tool::Repulsor | Tool::BoneRemoval)
            && let Some(press_scr) = response
                .ctx
                .input(|i| i.pointer.press_origin())
                .or(response.interact_pointer_pos())
        {
            let candidates = visible_rois(self);
            if !candidates.is_empty() {
                let press_px = self.screen_to_pixel(vp_idx, img, frame, press_scr);
                let mut best_handle = None;
                let mut best_center = None;
                for (mk, m_idx, m) in &candidates {
                    for (h_idx, h_px) in measure_handles_on_plane(m, frame_plane.as_ref(), frame_slab) {
                        let h_scr = self.pixel_to_screen(vp_idx, img, frame, h_px);
                        let d = h_scr.distance(press_scr);
                        if d <= 7.0
                            && best_handle
                                .as_ref()
                                .is_none_or(|(_, _, _, bd, _)| d < *bd)
                        {
                            best_handle = Some((mk.clone(), *m_idx, h_idx, d, m.clone()));
                        }
                    }
                    if let Some(c_px) = measure_center_on_plane(m, frame_plane.as_ref(), frame_slab) {
                        let c_scr = self.pixel_to_screen(vp_idx, img, frame, c_px);
                        let d = c_scr.distance(press_scr);
                        if d <= 7.0
                            && best_center.as_ref().is_none_or(|(_, _, bd, _)| d < *bd)
                        {
                            best_center = Some((mk.clone(), *m_idx, d, m.clone()));
                        }
                    }
                }
                match (best_handle, best_center) {
                    (Some((_, _, _, hd, _)), Some((ck, cm, cd, orig))) if cd <= hd => {
                        self.selected_roi = Some((ck.0.clone(), ck.1, cm));
                        self.roi_handle_original = Some(orig);
                        self.dragging_roi_body = Some((ck.0, ck.1, cm, press_px));
                        return;
                    }
                    (Some((hk, hm, hh, _, orig)), _) => {
                        self.selected_roi = Some((hk.0.clone(), hk.1, hm));
                        self.roi_handle_original = Some(orig);
                        self.dragging_roi_handle = Some((hk.0, hk.1, hm, hh));
                        self.roi_drag_last_scr = Some(press_scr);
                        return;
                    }
                    (None, Some((ck, cm, _, orig))) => {
                        self.selected_roi = Some((ck.0.clone(), ck.1, cm));
                        self.roi_handle_original = Some(orig);
                        self.dragging_roi_body = Some((ck.0, ck.1, cm, press_px));
                        return;
                    }
                    (None, None) => {}
                }

                let is_nav = matches!(
                    self.tool,
                    Tool::WindowLevel
                        | Tool::Scroll
                        | Tool::Pan
                        | Tool::Zoom
                        | Tool::Rotate
                        | Tool::Orbit3D
                );
                let hit_body = candidates.iter().rev().find_map(|(mk, m_idx, m)| {
                    let is_sel = self.selected_roi.as_ref().is_some_and(|(p, fr, idx)| {
                        *p == mk.0 && *fr == mk.1 && *idx == *m_idx
                    });
                    if (is_nav || is_sel)
                        && hit_test_roi_interior_on_plane(
                            m,
                            press_px,
                            press_scr,
                            frame_plane.as_ref(),
                            frame_slab,
                            |pt| self.pixel_to_screen(vp_idx, img, frame, pt),
                        )
                    {
                        Some((mk.clone(), *m_idx, m.clone()))
                    } else {
                        None
                    }
                });
                if let Some((mk, m_idx, orig)) = hit_body {
                    self.selected_roi = Some((mk.0.clone(), mk.1, m_idx));
                    self.roi_handle_original = Some(orig);
                    self.dragging_roi_body = Some((mk.0, mk.1, m_idx, press_px));
                    return;
                }
            }
        }

        // 3) Click to select an ROI (or double-click an Arrow to edit text).
        if is_click
            && self.drawing.is_empty()
            && self.drawing_lps.is_empty()
            && self.angle_pending.is_none()
            && self.cobb_pending.is_none()
            && !matches!(self.tool, Tool::Brush | Tool::Repulsor | Tool::BoneRemoval)
            && let Some(scr) = response.interact_pointer_pos()
        {
            let hit_callout = self
                .prev_callout_hit_rects
                .iter()
                .rev()
                .find(|(_, r)| r.contains(scr))
                .map(|((p, fr, idx), _)| (p.clone(), *fr, *idx));
            if let Some((p, fr, idx)) = hit_callout
                && self.measures.get(&(p.clone(), fr)).is_some_and(|v| idx < v.len())
            {
                self.selected_roi = Some((p.clone(), fr, idx));
                if response.double_clicked()
                    && let Some(Measure::Arrow { text, .. }) =
                        self.measures.get(&(p.clone(), fr)).and_then(|v| v.get(idx))
                {
                    self.arrow_edit_target = Some((p, fr, idx));
                    self.arrow_edit_text = text.clone();
                }
                return;
            }
            let is_nav = matches!(
                self.tool,
                Tool::WindowLevel
                    | Tool::Scroll
                    | Tool::Pan
                    | Tool::Zoom
                    | Tool::Rotate
                    | Tool::Orbit3D
            );
            if is_nav {
                let candidates = visible_rois(self);
                let click_px = self.screen_to_pixel(vp_idx, img, frame, scr);
                let mut hit_idx: Option<((PathBuf, u32), usize, f32)> = None;
                for (mk, m_idx, m) in &candidates {
                    let d = measure_screen_distance_on_plane(
                        m,
                        scr,
                        frame_plane.as_ref(),
                        frame_slab,
                        |pt| self.pixel_to_screen(vp_idx, img, frame, pt),
                    );
                    if d <= 9.0 && hit_idx.as_ref().is_none_or(|b| d < b.2) {
                        hit_idx = Some((mk.clone(), *m_idx, d));
                    } else if hit_idx.is_none()
                        && hit_test_roi_interior_on_plane(
                            m,
                            click_px,
                            scr,
                            frame_plane.as_ref(),
                            frame_slab,
                            |pt| self.pixel_to_screen(vp_idx, img, frame, pt),
                        )
                    {
                        hit_idx = Some((mk.clone(), *m_idx, 9.0));
                    }
                }
                if let Some((mk, idx, _)) = hit_idx {
                    self.selected_roi = Some((mk.0.clone(), mk.1, idx));
                    if response.double_clicked()
                        && let Some(Measure::Arrow { text, .. }) =
                            self.measures.get(&mk).and_then(|v| v.get(idx))
                    {
                        self.arrow_edit_target = Some((mk.0, mk.1, idx));
                        self.arrow_edit_text = text.clone();
                    }
                    return;
                } else {
                    self.selected_roi = None;
                }
            }
        }

        // Spine & Rib Auto-Numbering Stamp mode: left-click drops the next sequential 3D landmark
        // (visible across 2D, MPR, and 3D VR) while wheel scrolling remains active.
        if self.spine_stamp.active
            && is_click
            && let Some(px) = pointer_px.or(self.hover_px)
        {
            self.stamp_spine_landmark_at(vp_idx, frame, px);
            return;
        }

        if is_drag
            && !ctrl_rotate_secondary
            && self.mouse_bindings.left_drag != crate::settings::MouseButtonAction::ActiveTool
            && matches!(
                self.tool,
                Tool::WindowLevel | Tool::Scroll | Tool::Pan | Tool::Zoom | Tool::Rotate
            )
        {
            self.apply_mouse_drag_action(
                vp_idx,
                self.mouse_bindings.left_drag,
                delta,
                response,
                view,
                img,
                frame,
            );
            return;
        }

        match self.tool {
            Tool::WindowLevel => {
                if !is_drag {
                    return;
                }
                if response.drag_started()
                    || self.wl_drag.map(|(id, _, _)| id) != Some(vp_idx)
                {
                    let origin = response.ctx.input(|i| i.pointer.press_origin());
                    if let Some(start) = origin.or(response.interact_pointer_pos()) {
                        let from = self.effective_window(vp_idx, frame);
                        self.wl_drag =
                            Some((vp_idx, start, drag::Drag::new(drag::Variant::Image, from)));
                    }
                }
                if let (Some((id, start, d)), Some(now)) =
                    (self.wl_drag, response.interact_pointer_pos())
                    && id == vp_idx {
                        let prev_w = self.effective_window(vp_idx, frame);
                        let dx = (now.x - start.x) as f64;
                        let dy = (start.y - now.y) as f64;
                        let next_w = d.window(dx, dy, None, 0, frame.slope);
                        self.viewports[vp_idx].window = Some(next_w);
                        let d_level = next_w.level - prev_w.level;
                        let d_width = next_w.width - prev_w.width;
                        if d_level.abs() > 1e-6 || d_width.abs() > 1e-6 {
                            self.sync_window_delta(vp_idx, d_level, d_width);
                        }
                    }
                if response.drag_stopped() {
                    self.wl_drag = None;
                }
            }
            Tool::Scroll => {
                if !is_drag {
                    return;
                }
                if response.drag_started()
                    || self.scroll_drag.map(|(id, _, _)| id) != Some(vp_idx)
                {
                    let origin = response.ctx.input(|i| i.pointer.press_origin());
                    if let Some(start) = origin.or(response.interact_pointer_pos()) {
                        self.scroll_drag = Some((vp_idx, start.y, self.viewports[vp_idx].slice));
                    }
                }
                if let (Some((id, start_y, start_slice)), Some(now)) =
                    (self.scroll_drag, response.interact_pointer_pos())
                    && id == vp_idx {
                        let n = self.viewport_slice_count(vp_idx);
                        if n > 1 {
                            let px_per_slice = (view.height() * 0.75 / n as f32).clamp(2.5, 14.0);
                            let delta_slices = ((now.y - start_y) / px_per_slice).round() as isize;
                            self.set_viewport_slice(
                                vp_idx,
                                start_slice as isize + delta_slices,
                                true,
                            );
                        }
                    }
                if response.drag_stopped() {
                    self.scroll_drag = None;
                }
            }
            Tool::Pan => {
                if is_drag {
                    self.viewports[vp_idx].pan += delta;
                    if !response.ctx.input(|i| i.modifiers.alt) {
                        self.sync_pan_from(vp_idx, delta);
                    }
                }
            }
            Tool::Zoom => {
                if is_drag {
                    let dy = if self.precise_mouse_for_zoom {
                        delta.y * self.precise_mouse_factor
                    } else {
                        delta.y
                    };
                    let factor = (-dy / 200.0).exp();
                    let z = &mut self.viewports[vp_idx].zoom;
                    *z = (*z * factor).clamp(0.05, 50.0);
                    self.sync_zoom_from(vp_idx, factor);
                }
            }
            Tool::Rotate => {
                if !is_drag {
                    return;
                }
                let center = img.center();
                if response.drag_started()
                    || self.rot_drag.map(|(id, _, _)| id) != Some(vp_idx)
                {
                    let origin = response.ctx.input(|i| i.pointer.press_origin());
                    if let Some(start) = origin.or(response.interact_pointer_pos()) {
                        let a0 = (start.y - center.y).atan2(start.x - center.x).to_degrees();
                        self.rot_drag = Some((vp_idx, a0, self.viewports[vp_idx].rotation));
                    }
                }
                if let (Some((id, last_a, init_rot)), Some(now)) =
                    (self.rot_drag, response.interact_pointer_pos())
                    && id == vp_idx
                {
                    let a1 = (now.y - center.y).atan2(now.x - center.x).to_degrees();
                    // Ctrl, Cmd (Mac), or Alt turns this image alone to correct for a patient
                    // lying rolled on one date; otherwise linked images turn by the same amount.
                    let alone = response
                        .ctx
                        .input(|i| i.modifiers.command || i.modifiers.ctrl || i.modifiers.alt);
                    if alone
                        && self.viewports[vp_idx].mpr_enabled
                        && let Some(mut plane) = self.effective_mpr_plane(vp_idx)
                    {
                        let step_deg = (a1 - last_a + 540.0).rem_euclid(360.0) - 180.0;
                        if step_deg.abs() > 1e-4 {
                            plane.orbit_3d(0.0, 0.0, -(step_deg as f64));
                            self.set_viewport_mpr_plane(vp_idx, plane, true);
                            if self.link_cut {
                                self.pending_relock = Some(vp_idx);
                            }
                        }
                        self.rot_drag = Some((vp_idx, a1, init_rot));
                    } else {
                        let next_rot = (init_rot + (a1 - last_a)).rem_euclid(360.0);
                        let prev_rot = self.viewports[vp_idx].rotation;
                        self.viewports[vp_idx].rotation = next_rot;
                        if !alone {
                            let delta = (next_rot - prev_rot + 540.0).rem_euclid(360.0) - 180.0;
                            self.sync_rotation_from(vp_idx, delta);
                        }
                    }
                }
                if response.drag_stopped() {
                    self.rot_drag = None;
                }
            }
            Tool::Orbit3D => {
                if !is_drag {
                    return;
                }
                if response.drag_started()
                    && let Some(mut plane) = self.effective_mpr_plane(vp_idx) {
                        let press_pos = response
                            .ctx
                            .input(|i| i.pointer.press_origin())
                            .or(response.interact_pointer_pos())
                            .unwrap_or_else(|| view.center());
                        let px = self.screen_to_pixel(vp_idx, img, frame, press_pos);
                        let (sy, sx) = frame.spacing.unwrap_or((1.0, 1.0));
                        let u_mm = (px.x as f64 - (frame.width.saturating_sub(1) as f64) * 0.5)
                            * sx.max(1e-6);
                        let v_mm = (px.y as f64 - (frame.height.saturating_sub(1) as f64) * 0.5)
                            * sy.max(1e-6);
                        let anchor_lps = add3(
                            plane.slice_center_lps(),
                            add3(scale3(plane.u_axis, u_mm), scale3(plane.v_axis, v_mm)),
                        );
                        self.orbit_anchor = Some((vp_idx, press_pos, anchor_lps));
                        plane.offset_mm = dot3(sub3(anchor_lps, plane.center_lps), plane.normal);
                        self.set_viewport_mpr_plane(vp_idx, plane, true);
                    }
                if delta.length_sq() > 0.0
                    && let Some(mut plane) = self.effective_mpr_plane(vp_idx) {
                        let before = plane.clone();
                        let (shift, alt, alone) = response.ctx.input(|i| {
                            (
                                i.modifiers.shift,
                                i.modifiers.alt,
                                i.modifiers.command || i.modifiers.ctrl,
                            )
                        });
                        let speed = if alt { 0.08 } else { 0.18 };
                        if shift {
                            plane.orbit_3d(0.0, 0.0, delta.x as f64 * speed);
                        } else {
                            plane.orbit_3d(delta.x as f64 * speed, -delta.y as f64 * speed, 0.0);
                        }
                        if let Some((a_vp, _, anchor_lps)) = self.orbit_anchor
                            && a_vp == vp_idx {
                                plane.offset_mm =
                                    dot3(sub3(anchor_lps, plane.center_lps), plane.normal);
                            }
                        let turned = plane.rotation_since(&before);
                        self.set_viewport_mpr_plane(vp_idx, plane, true);
                        // Ctrl or Cmd turns this image alone (see the Rotate tool).
                        if alone {
                            if self.link_cut {
                                self.pending_relock = Some(vp_idx);
                            }
                        } else {
                            self.sync_mpr_orientation_from(vp_idx, turned);
                        }
                    }
                if response.drag_stopped() {
                    self.orbit_drag = None;
                    self.orbit_anchor = None;
                }
            }
            Tool::Length => {
                let cur_px = pointer_px.or(self.hover_px);
                let push_lps_anchor = |app: &mut Self, px: Pos2| {
                    if let Some(plane) = frame_plane.as_ref()
                        && let Some(lps) = plane.patient_point([px.x as f64, px.y as f64])
                        && let Some(k) = app.viewport_measure_key(vp_idx)
                    {
                        app.drawing_lps.push((lps, k));
                    }
                };
                let finish_length = |app: &mut Self, a: Pos2, b: Pos2| {
                    let cur_key = app.viewport_measure_key(vp_idx);
                    if let Some((a_lps, anchor_key)) = app.drawing_lps.first().cloned()
                        && cur_key.as_ref().is_some_and(|ck| *ck != anchor_key)
                        && let Some(plane) = frame_plane.as_ref()
                        && let Some(b_lps) = plane.patient_point([b.x as f64, b.y as f64])
                    {
                        let series_uid = app
                            .viewport_series(vp_idx)
                            .map(|s| s.uid.clone())
                            .unwrap_or_default();
                        let for_uid = frame.frame_of_reference_uid.clone().unwrap_or_default();
                        let m = Measure::VolumeLength {
                            a_lps,
                            b_lps,
                            series_uid,
                            frame_of_reference_uid: for_uid,
                            position_revision:
                                crate::roi::patient_space::RoiPatientPositionRevision::CURRENT,
                        };
                        if !m.is_degenerate() {
                            app.commit_single_roi(anchor_key, m);
                        }
                        app.drawing.clear();
                        app.drawing_lps.clear();
                        return;
                    }
                    if a.distance(b) > 2.0 {
                        if let Some(k) = cur_key {
                            app.commit_single_roi(k, Measure::Length(a, b));
                        }
                        app.drawing.clear();
                        app.drawing_lps.clear();
                    }
                };
                if self.drawing.is_empty() {
                    if response.drag_started() {
                        let origin = response.ctx.input(|i| i.pointer.press_origin());
                        if let Some(p) = origin.or(response.interact_pointer_pos()) {
                            let px = self.screen_to_pixel(vp_idx, img, frame, p);
                            self.drawing.push(px);
                            self.drawing.push(px);
                            self.drawing_lps.clear();
                            push_lps_anchor(self, px);
                        }
                    } else if is_click
                        && let Some(px) = cur_px
                    {
                        self.drawing.push(px);
                        self.drawing_lps.clear();
                        push_lps_anchor(self, px);
                    }
                } else if self.drawing.len() == 1 {
                    if (is_click || response.drag_stopped())
                        && let Some(b) = cur_px
                    {
                        let a = self.drawing[0];
                        finish_length(self, a, b);
                    }
                } else if self.drawing.len() == 2 {
                    if let Some(p) = cur_px {
                        self.drawing[1] = p;
                    }
                    if response.drag_stopped() {
                        let (a, b) = (self.drawing[0], self.drawing[1]);
                        if a.distance(b) > 3.0 {
                            finish_length(self, a, b);
                        } else {
                            // Tiny movement on first click: keep start point and wait for second click.
                            self.drawing.truncate(1);
                        }
                    }
                }
            }
            Tool::Angle => {
                let cur_px = pointer_px.or(self.hover_px);
                // Step 2: First arm (a -> v) is already placed in `angle_pending`.
                // Commit the angle on either click or drag-release of the third point `b`.
                if let Some((a, v)) = self.angle_pending {
                    if (is_click || response.drag_stopped())
                        && let Some(b) = cur_px
                        && v.distance(b) > 2.0
                    {
                        if let Some(k) = self.viewport_measure_key(vp_idx) {
                            self.commit_single_roi(k, Measure::Angle(a, v, b));
                        }
                        self.angle_pending = None;
                        self.drawing.clear();
                    }
                    return;
                }

                // Step 1: Placing the first arm (a -> v) via either 2 clicks or click-and-drag.
                if self.drawing.is_empty() {
                    if response.drag_started() {
                        let origin = response.ctx.input(|i| i.pointer.press_origin());
                        if let Some(p) = origin.or(response.interact_pointer_pos()) {
                            let px = self.screen_to_pixel(vp_idx, img, frame, p);
                            self.drawing.push(px);
                            self.drawing.push(px);
                        }
                    } else if is_click
                        && let Some(px) = cur_px
                    {
                        self.drawing.push(px);
                    }
                } else if self.drawing.len() == 1 {
                    if (is_click || response.drag_stopped())
                        && let Some(v) = cur_px
                    {
                        let a = self.drawing[0];
                        if a.distance(v) > 2.0 {
                            self.angle_pending = Some((a, v));
                            self.drawing.clear();
                        }
                    }
                } else if self.drawing.len() == 2 {
                    if let Some(p) = cur_px {
                        self.drawing[1] = p;
                    }
                    if response.drag_stopped() {
                        let (a, v) = (self.drawing[0], self.drawing[1]);
                        if a.distance(v) > 3.0 {
                            self.angle_pending = Some((a, v));
                            self.drawing.clear();
                        } else {
                            // Tiny movement on first click: keep start point `a` and wait for click at vertex `v`.
                            self.drawing.truncate(1);
                        }
                    }
                }
            }
            Tool::CobbAngle => {
                let cur_px = pointer_px.or(self.hover_px);
                if self.drawing.is_empty() {
                    if response.drag_started() {
                        let origin = response.ctx.input(|i| i.pointer.press_origin());
                        if let Some(p) = origin.or(response.interact_pointer_pos()) {
                            let px = self.screen_to_pixel(vp_idx, img, frame, p);
                            self.drawing.push(px);
                            self.drawing.push(px);
                        }
                    } else if is_click && let Some(px) = cur_px {
                        self.drawing.push(px);
                    }
                } else if self.drawing.len() == 1 {
                    if (is_click || response.drag_stopped()) && let Some(b) = cur_px {
                        let a = self.drawing[0];
                        if a.distance(b) > 2.0 {
                            if let Some((a1, b1)) = self.cobb_pending.take() {
                                if let Some(k) = self.viewport_measure_key(vp_idx) {
                                    self.commit_single_roi(k, Measure::Cobb(a1, b1, a, b));
                                }
                            } else {
                                self.cobb_pending = Some((a, b));
                            }
                            self.drawing.clear();
                        }
                    }
                } else if self.drawing.len() == 2 {
                    if let Some(p) = cur_px {
                        self.drawing[1] = p;
                    }
                    if response.drag_stopped() {
                        let (a, b) = (self.drawing[0], self.drawing[1]);
                        if a.distance(b) > 3.0 {
                            if let Some((a1, b1)) = self.cobb_pending.take() {
                                if let Some(k) = self.viewport_measure_key(vp_idx) {
                                    self.commit_single_roi(k, Measure::Cobb(a1, b1, a, b));
                                }
                            } else {
                                self.cobb_pending = Some((a, b));
                            }
                            self.drawing.clear();
                        } else {
                            self.drawing.truncate(1);
                        }
                    }
                }
            }
            Tool::Arrow => {
                let cur_px = pointer_px.or(self.hover_px);
                if self.drawing.is_empty() {
                    if response.drag_started() {
                        let origin = response.ctx.input(|i| i.pointer.press_origin());
                        if let Some(p) = origin.or(response.interact_pointer_pos()) {
                            let px = self.screen_to_pixel(vp_idx, img, frame, p);
                            self.drawing.push(px);
                            self.drawing.push(px);
                        }
                    } else if is_click && let Some(px) = cur_px {
                        self.drawing.push(px);
                    }
                } else if self.drawing.len() == 1 {
                    if (is_click || response.drag_stopped()) && let Some(tail) = cur_px {
                        let tip = self.drawing[0];
                        if tip.distance(tail) > 2.0 {
                            if let Some(k) = self.viewport_measure_key(vp_idx)
                                && let Some(idx) = self.commit_single_roi(
                                    k.clone(),
                                    Measure::Arrow {
                                        tip,
                                        tail,
                                        text: "Note".to_string(),
                                    },
                                )
                            {
                                self.selected_roi = Some((k.0.clone(), k.1, idx));
                                self.arrow_edit_target = Some((k.0, k.1, idx));
                                self.arrow_edit_text = "Note".to_string();
                            }
                            self.drawing.clear();
                        }
                    }
                } else if self.drawing.len() == 2 {
                    if let Some(p) = cur_px {
                        self.drawing[1] = p;
                    }
                    if response.drag_stopped() {
                        let (tip, tail) = (self.drawing[0], self.drawing[1]);
                        if tip.distance(tail) > 3.0 {
                            if let Some(k) = self.viewport_measure_key(vp_idx)
                                && let Some(idx) = self.commit_single_roi(
                                    k.clone(),
                                    Measure::Arrow {
                                        tip,
                                        tail,
                                        text: "Note".to_string(),
                                    },
                                )
                            {
                                self.selected_roi = Some((k.0.clone(), k.1, idx));
                                self.arrow_edit_target = Some((k.0, k.1, idx));
                                self.arrow_edit_text = "Note".to_string();
                            }
                            self.drawing.clear();
                        } else {
                            self.drawing.truncate(1);
                        }
                    }
                }
            }
            Tool::Oval | Tool::Rect => {
                let is_oval = self.tool == Tool::Oval;
                let cur_px = pointer_px.or(self.hover_px);
                if self.drawing.is_empty() {
                    if response.drag_started() {
                        let origin = response.ctx.input(|i| i.pointer.press_origin());
                        if let Some(p) = origin.or(response.interact_pointer_pos()) {
                            let px = self.screen_to_pixel(vp_idx, img, frame, p);
                            self.drawing.push(px);
                            self.drawing.push(px);
                        }
                    } else if is_click
                        && let Some(px) = cur_px
                    {
                        self.drawing.push(px);
                    }
                } else if self.drawing.len() == 1 {
                    if (is_click || response.drag_stopped())
                        && let Some(b) = cur_px
                    {
                        let a = self.drawing[0];
                        if a.distance(b) > 2.5 {
                            if let Some(k) = self.viewport_measure_key(vp_idx) {
                                let m = if is_oval {
                                    Measure::Oval(a, b)
                                } else {
                                    Measure::Rect(a, b)
                                };
                                self.commit_single_roi(k, m);
                            }
                            self.drawing.clear();
                        }
                    }
                } else if self.drawing.len() == 2 {
                    if let Some(p) = cur_px {
                        self.drawing[1] = p;
                    }
                    if response.drag_stopped() {
                        let (a, b) = (self.drawing[0], self.drawing[1]);
                        if a.distance(b) > 3.0 {
                            if let Some(k) = self.viewport_measure_key(vp_idx) {
                                let m = if is_oval {
                                    Measure::Oval(a, b)
                                } else {
                                    Measure::Rect(a, b)
                                };
                                self.commit_single_roi(k, m);
                            }
                            self.drawing.clear();
                        } else {
                            self.drawing.truncate(1);
                        }
                    }
                }
            }
            Tool::CurvedPath => {
                let cur_px = pointer_px.or(self.hover_px);
                if is_click && let Some(px) = cur_px {
                    self.drawing.push(px);
                }
            }
            Tool::Polygon => {
                let cur_px = pointer_px.or(self.hover_px);
                if is_click
                    && let Some(px) = cur_px
                {
                    // Close polygon if clicking near the first vertex and we already have >= 3 points.
                    if self.drawing.len() >= 3 {
                        let first_scr = self.pixel_to_screen(vp_idx, img, frame, self.drawing[0]);
                        let cur_scr = self.pixel_to_screen(vp_idx, img, frame, px);
                        if first_scr.distance(cur_scr) <= 10.0 {
                            let pts = std::mem::take(&mut self.drawing);
                            self.drawing_lps.clear();
                            if let Some(k) = self.viewport_measure_key(vp_idx) {
                                self.commit_single_roi(k, Measure::Polygon(pts));
                            }
                            return;
                        }
                    }
                    self.drawing.push(px);
                }
            }
            Tool::OpenPolygon => {
                // Each click adds a point (and records its exact 3D patient-space position so
                // scrolling slices builds a cross-slice VolumePath); double-click or Enter finishes.
                if is_click && let Some(px) = pointer_px.or(self.hover_px) {
                    self.drawing.push(px);
                    if let Some(plane) = frame_plane.as_ref()
                        && let Some(lps) = plane.patient_point([px.x as f64, px.y as f64])
                        && let Some(k) = self.viewport_measure_key(vp_idx)
                    {
                        self.drawing_lps.push((lps, k));
                    }
                }
            }
            Tool::Pencil => {
                let cur_px = pointer_px.or(self.hover_px);
                if response.drag_started() {
                    self.drawing.clear();
                    self.drawing_lps.clear();
                    let origin = response.ctx.input(|i| i.pointer.press_origin());
                    if let Some(p) = origin.or(response.interact_pointer_pos()) {
                        self.drawing.push(self.screen_to_pixel(vp_idx, img, frame, p));
                    }
                }
                if response.dragged_by(egui::PointerButton::Primary)
                    && let Some(px) = cur_px
                {
                    let add = self
                        .drawing
                        .last()
                        .is_none_or(|last| last.distance(px) >= 1.5);
                    if add {
                        self.drawing.push(px);
                    }
                }
                if response.drag_stopped() {
                    if self.drawing.len() >= 3 {
                        let pts = std::mem::take(&mut self.drawing);
                        if let Some(k) = self.viewport_measure_key(vp_idx) {
                            self.commit_single_roi(k, Measure::Pencil(pts));
                        }
                    } else {
                        self.drawing.clear();
                    }
                }
            }
            Tool::Point => {
                let cur_px = pointer_px.or(self.hover_px);
                if (is_click || response.drag_stopped())
                    && let Some(px) = cur_px
                    && let Some(k) = self.viewport_measure_key(vp_idx)
                {
                    self.commit_single_roi(k, Measure::Point(px));
                }
            }
            Tool::Brush => {
                let cur_px = pointer_px.or(self.hover_px);
                let alt_erase = response.ctx.input(|i| i.modifiers.alt);
                let erasing = self.brush_erase || alt_erase;
                let paint_val = if erasing { 0u8 } else { 0xFFu8 };
                let bounds = Some((frame.width as i32, frame.height as i32));
                let radius = self.brush_radius.clamp(1.0, 64.0);

                if response.drag_started()
                    && let Some(k) = self.viewport_measure_key(vp_idx)
                {
                    let origin = response.ctx.input(|i| i.pointer.press_origin());
                    if let Some(start_scr) = origin.or(response.interact_pointer_pos()) {
                        let start_px = self.screen_to_pixel(vp_idx, img, frame, start_scr);
                        let before = self.measures.get(&k).cloned().unwrap_or_default();
                        let b_idx = if let Some(idx) = self.target_brush_index_on(&k) {
                            Some(idx)
                        } else if !erasing {
                            let brush_count = before
                                .iter()
                                .filter(|m| matches!(m, Measure::Brush { .. }))
                                .count();
                            let color = crate::roi::brush::RoiFromMask::colour_rgb8(brush_count);
                            let name = format!("Brush {}", brush_count + 1);
                            let entry = self.measures.entry(k.clone()).or_default();
                            let idx = entry.len();
                            entry.push(Measure::Brush {
                                name,
                                mask: crate::roi::brush::RoiBrushMask::new(),
                                color,
                            });
                            Some(idx)
                        } else {
                            None
                        };
                        if let Some(idx) = b_idx {
                            if let Some(list) = self.measures.get_mut(&k)
                                && let Some(Measure::Brush { mask, .. }) = list.get_mut(idx)
                            {
                                mask.paint(
                                    [start_px.x as f64, start_px.y as f64],
                                    [start_px.x as f64, start_px.y as f64],
                                    radius,
                                    paint_val,
                                    bounds,
                                );
                            }
                            self.selected_roi = Some((k.0.clone(), k.1, idx));
                            self.brush_stroke = Some((k, idx, start_px, before));
                        }
                    }
                } else if response.dragged_by(egui::PointerButton::Primary)
                    && let Some(px) = cur_px
                    && let Some((ref k, idx, ref mut last_px, _)) = self.brush_stroke
                {
                    if let Some(list) = self.measures.get_mut(k)
                        && let Some(Measure::Brush { mask, .. }) = list.get_mut(idx)
                    {
                        mask.paint(
                            [last_px.x as f64, last_px.y as f64],
                            [px.x as f64, px.y as f64],
                            radius,
                            paint_val,
                            bounds,
                        );
                    }
                    *last_px = px;
                } else if is_click
                    && let Some(px) = cur_px
                    && let Some(k) = self.viewport_measure_key(vp_idx)
                {
                    let mut after = self.measures.get(&k).cloned().unwrap_or_default();
                    let b_idx = if let Some(idx) = self.target_brush_index_on(&k) {
                        Some(idx)
                    } else if !erasing {
                        let brush_count = after
                            .iter()
                            .filter(|m| matches!(m, Measure::Brush { .. }))
                            .count();
                        let color = crate::roi::brush::RoiFromMask::colour_rgb8(brush_count);
                        let name = format!("Brush {}", brush_count + 1);
                        let idx = after.len();
                        after.push(Measure::Brush {
                            name,
                            mask: crate::roi::brush::RoiBrushMask::new(),
                            color,
                        });
                        Some(idx)
                    } else {
                        None
                    };
                    if let Some(idx) = b_idx {
                        if let Some(Measure::Brush { mask, .. }) = after.get_mut(idx) {
                            mask.paint(
                                [px.x as f64, px.y as f64],
                                [px.x as f64, px.y as f64],
                                radius,
                                paint_val,
                                bounds,
                            );
                            let (empty, _) = mask.reduce_if_possible();
                            if empty {
                                after.remove(idx);
                            }
                        }
                        self.apply_roi_batch(vec![(k, after)]);
                    }
                }
                if response.drag_stopped()
                    && let Some((k, idx, _, before)) = self.brush_stroke.take()
                {
                    let mut after = self.measures.get(&k).cloned().unwrap_or_default();
                    if let Some(Measure::Brush { mask, .. }) = after.get_mut(idx) {
                        let (empty, _) = mask.reduce_if_possible();
                        if empty {
                            after.remove(idx);
                        }
                    }
                    if before.is_empty() {
                        self.measures.remove(&k);
                    } else {
                        self.measures.insert(k.clone(), before);
                    }
                    self.apply_roi_batch(vec![(k, after)]);
                }
            }
            Tool::Repulsor => {
                let cur_px = pointer_px.or(self.hover_px);
                let pixel_ratio = frame.pixel_ratio.clamp(0.1, 10.0) as f32;
                let view_scale = (img.width() / frame.width.max(1) as f32).clamp(0.1, 20.0);
                let rep_r = self.repulsor_radius.round().clamp(4.0, 96.0) as i32;

                if response.drag_started()
                    && let Some(k) = self.viewport_measure_key(vp_idx)
                {
                    let before = self.measures.get(&k).cloned().unwrap_or_default();
                    self.repulsor_undo = Some((k, before));
                }
                if response.dragged_by(egui::PointerButton::Primary)
                    && let Some(px) = cur_px
                    && let Some((ref k, _)) = self.repulsor_undo
                    && let Some(list) = self.measures.get_mut(k)
                {
                    let rep = crate::roi::brush::RoiRepulsor::new(
                        [px.x, px.y],
                        rep_r,
                        pixel_ratio,
                        view_scale,
                    );
                    for m in list.iter_mut() {
                        match m {
                            Measure::Polygon(pts) | Measure::Pencil(pts) => {
                                let mut raw: Vec<[f32; 2]> =
                                    pts.iter().map(|p| [p.x, p.y]).collect();
                                if rep.apply_to_points(&mut raw, true) {
                                    *pts = raw.into_iter().map(|q| pos2(q[0], q[1])).collect();
                                }
                            }
                            Measure::OpenPolygon(pts) => {
                                let mut raw: Vec<[f32; 2]> =
                                    pts.iter().map(|p| [p.x, p.y]).collect();
                                if rep.apply_to_points(&mut raw, false) {
                                    *pts = raw.into_iter().map(|q| pos2(q[0], q[1])).collect();
                                }
                            }
                            Measure::Point(pt) => {
                                let mut raw = vec![[pt.x, pt.y]];
                                if rep.apply_to_points(&mut raw, false) {
                                    *pt = pos2(raw[0][0], raw[0][1]);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                if response.drag_stopped()
                    && let Some((k, before)) = self.repulsor_undo.take()
                {
                    let after = self.measures.get(&k).cloned().unwrap_or_default();
                    if before.is_empty() {
                        self.measures.remove(&k);
                    } else {
                        self.measures.insert(k.clone(), before);
                    }
                    self.apply_roi_batch(vec![(k, after)]);
                }
            }
            Tool::BoneRemoval => {
                if is_click
                    && let Some(px) = pointer_px.or(self.hover_px)
                {
                    let ix = px.x.floor() as isize;
                    let iy = px.y.floor() as isize;
                    if ix >= 0
                        && iy >= 0
                        && (ix as u32) < frame.width
                        && (iy as u32) < frame.height
                    {
                        self.start_bone_removal_at(vp_idx, [ix as usize, iy as usize]);
                    }
                }
            }
        }
    }
}

fn measure_center_on_plane(
    m: &Measure,
    plane: Option<&crate::roi::patient_space::RoiImagePlane>,
    slab: crate::roi::patient_space::RoiPathSlab,
) -> Option<Pos2> {
    match m {
        Measure::Length(a, b) | Measure::Oval(a, b) | Measure::Rect(a, b) => Some(a.lerp(*b, 0.5)),
        Measure::Angle(a, v, b) => Some(pos2((a.x + v.x + b.x) / 3.0, (a.y + v.y + b.y) / 3.0)),
        Measure::Cobb(a1, b1, a2, b2) => Some(pos2(
            (a1.x + b1.x + a2.x + b2.x) * 0.25,
            (a1.y + b1.y + a2.y + b2.y) * 0.25,
        )),
        Measure::Arrow { tip, tail, .. } => Some(tip.lerp(*tail, 0.5)),
        Measure::Polygon(pts) | Measure::Pencil(pts) | Measure::OpenPolygon(pts) => {
            if pts.is_empty() {
                None
            } else {
                let sum = pts.iter().fold(Vec2::ZERO, |acc, p| acc + p.to_vec2());
                Some((sum / pts.len() as f32).to_pos2())
            }
        }
        Measure::Point(p) => Some(*p),
        Measure::VolumeLength { a_lps, b_lps, .. } => {
            let p = plane?;
            let c = crate::roi::patient_space::RoiPatientSpaceLength::new(*a_lps, *b_lps)
                .crossing_on(p, slab);
            c.visible.then(|| {
                pos2(
                    ((c.a[0] + c.b[0]) * 0.5) as f32,
                    ((c.a[1] + c.b[1]) * 0.5) as f32,
                )
            })
        }
        Measure::VolumePath {
            points_lps,
            smoothed,
            ..
        } => {
            let p = plane?;
            let path =
                crate::roi::patient_space::RoiPatientSpacePath::new(points_lps.clone(), *smoothed);
            let app = crate::roi::patient_space::RoiPatientSpacePath::appearance(
                &path.curve(),
                p,
                slab,
            );
            if !app.is_visible() || app.outline.is_empty() {
                return None;
            }
            let mid = app.outline[app.outline.len() / 2];
            Some(pos2(mid[0] as f32, mid[1] as f32))
        }
        Measure::Brush { mask, .. } => mask.centroid().map(|c| pos2(c[0], c[1])),
    }
}

fn measure_handles_on_plane(
    m: &Measure,
    plane: Option<&crate::roi::patient_space::RoiImagePlane>,
    slab: crate::roi::patient_space::RoiPathSlab,
) -> Vec<(usize, Pos2)> {
    match m {
        Measure::Length(a, b) | Measure::Oval(a, b) | Measure::Rect(a, b) => {
            vec![(0, *a), (1, *b)]
        }
        Measure::Angle(a, v, b) => vec![(0, *a), (1, *v), (2, *b)],
        Measure::Cobb(a1, b1, a2, b2) => vec![(0, *a1), (1, *b1), (2, *a2), (3, *b2)],
        Measure::Arrow { tip, tail, .. } => vec![(0, *tip), (1, *tail)],
        Measure::Polygon(pts) | Measure::OpenPolygon(pts) => {
            pts.iter().copied().enumerate().collect()
        }
        Measure::Pencil(_) | Measure::Brush { .. } => Vec::new(),
        Measure::Point(p) => vec![(0, *p)],
        Measure::VolumeLength { a_lps, b_lps, .. } => {
            let Some(p) = plane else {
                return Vec::new();
            };
            let c = crate::roi::patient_space::RoiPatientSpaceLength::new(*a_lps, *b_lps)
                .crossing_on(p, slab);
            if !c.visible {
                return Vec::new();
            }
            let mut out = Vec::new();
            if c.handle_a {
                out.push((0, pos2(c.a[0] as f32, c.a[1] as f32)));
            }
            if c.handle_b {
                out.push((1, pos2(c.b[0] as f32, c.b[1] as f32)));
            }
            out
        }
        Measure::VolumePath {
            points_lps,
            smoothed,
            ..
        } => {
            let Some(p) = plane else {
                return Vec::new();
            };
            let path =
                crate::roi::patient_space::RoiPatientSpacePath::new(points_lps.clone(), *smoothed);
            let app = crate::roi::patient_space::RoiPatientSpacePath::appearance(
                &path.curve(),
                p,
                slab,
            );
            app.handles
                .into_iter()
                .map(|h| (h.vertex, pos2(h.point[0] as f32, h.point[1] as f32)))
                .collect()
        }
    }
}

fn set_measure_handle(m: &mut Measure, h_idx: usize, px: Pos2) {
    match m {
        Measure::Length(a, b) | Measure::Oval(a, b) | Measure::Rect(a, b) => {
            if h_idx == 0 {
                *a = px;
            } else if h_idx == 1 {
                *b = px;
            }
        }
        Measure::Angle(a, v, b) => match h_idx {
            0 => *a = px,
            1 => *v = px,
            2 => *b = px,
            _ => {}
        },
        Measure::Cobb(a1, b1, a2, b2) => match h_idx {
            0 => *a1 = px,
            1 => *b1 = px,
            2 => *a2 = px,
            3 => *b2 = px,
            _ => {}
        },
        Measure::Arrow { tip, tail, .. } => {
            if h_idx == 0 {
                *tip = px;
            } else if h_idx == 1 {
                *tail = px;
            }
        }
        Measure::Polygon(pts) | Measure::OpenPolygon(pts) => {
            if let Some(p) = pts.get_mut(h_idx) {
                *p = px;
            }
        }
        Measure::Pencil(_) | Measure::Brush { .. } => {}
        Measure::Point(p) => {
            if h_idx == 0 {
                *p = px;
            }
        }
        Measure::VolumeLength { .. } | Measure::VolumePath { .. } => {}
    }
}

fn set_volume_measure_handle(m: &mut Measure, h_idx: usize, lps: [f64; 3]) {
    match m {
        Measure::VolumeLength {
            a_lps,
            b_lps,
            position_revision,
            ..
        } => {
            if h_idx == 0 {
                *a_lps = lps;
            } else if h_idx == 1 {
                *b_lps = lps;
            }
            *position_revision = crate::roi::patient_space::RoiPatientPositionRevision::CURRENT;
        }
        Measure::VolumePath {
            points_lps,
            position_revision,
            ..
        } => {
            if let Some(v) = points_lps.get_mut(h_idx) {
                *v = lps;
            }
            *position_revision = crate::roi::patient_space::RoiPatientPositionRevision::CURRENT;
        }
        _ => {}
    }
}

fn translate_volume_measure(
    m: &mut Measure,
    d: Vec2,
    plane: &crate::roi::patient_space::RoiImagePlane,
) {
    let row = plane.row_axis();
    let col = plane.col_axis();
    let du = d.x as f64 * plane.spacing_x;
    let dv = d.y as f64 * plane.spacing_y;
    let delta_lps = [
        du * row[0] + dv * col[0],
        du * row[1] + dv * col[1],
        du * row[2] + dv * col[2],
    ];
    match m {
        Measure::VolumeLength {
            a_lps,
            b_lps,
            position_revision,
            ..
        } => {
            for i in 0..3 {
                a_lps[i] += delta_lps[i];
                b_lps[i] += delta_lps[i];
            }
            *position_revision = crate::roi::patient_space::RoiPatientPositionRevision::CURRENT;
        }
        Measure::VolumePath {
            points_lps,
            position_revision,
            ..
        } => {
            for pt in points_lps {
                for i in 0..3 {
                    pt[i] += delta_lps[i];
                }
            }
            *position_revision = crate::roi::patient_space::RoiPatientPositionRevision::CURRENT;
        }
        _ => {}
    }
}

fn dist_point_to_seg(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 < 1e-4 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn measure_screen_distance_on_plane(
    m: &Measure,
    scr: Pos2,
    plane: Option<&crate::roi::patient_space::RoiImagePlane>,
    slab: crate::roi::patient_space::RoiPathSlab,
    to_scr: impl Fn(Pos2) -> Pos2,
) -> f32 {
    match m {
        Measure::Length(a, b) => dist_point_to_seg(scr, to_scr(*a), to_scr(*b)),
        Measure::Angle(a, v, b) => {
            let sv = to_scr(*v);
            dist_point_to_seg(scr, to_scr(*a), sv).min(dist_point_to_seg(scr, sv, to_scr(*b)))
        }
        Measure::Cobb(a1, b1, a2, b2) => {
            dist_point_to_seg(scr, to_scr(*a1), to_scr(*b1))
                .min(dist_point_to_seg(scr, to_scr(*a2), to_scr(*b2)))
        }
        Measure::Arrow { tip, tail, .. } => dist_point_to_seg(scr, to_scr(*tip), to_scr(*tail)),
        Measure::Oval(a, b) | Measure::Rect(a, b) => {
            let sa = to_scr(*a);
            let sb = to_scr(*b);
            let r = Rect::from_two_pos(sa, sb);
            let d_edges = [
                dist_point_to_seg(scr, r.left_top(), r.right_top()),
                dist_point_to_seg(scr, r.right_top(), r.right_bottom()),
                dist_point_to_seg(scr, r.right_bottom(), r.left_bottom()),
                dist_point_to_seg(scr, r.left_bottom(), r.left_top()),
            ];
            d_edges.into_iter().fold(f32::INFINITY, f32::min)
        }
        Measure::Polygon(pts) | Measure::Pencil(pts) => {
            if pts.len() < 2 {
                return f32::INFINITY;
            }
            let mut best = f32::INFINITY;
            for i in 0..pts.len() {
                let j = (i + 1) % pts.len();
                best = best.min(dist_point_to_seg(scr, to_scr(pts[i]), to_scr(pts[j])));
            }
            best
        }
        Measure::OpenPolygon(pts) => pts
            .windows(2)
            .map(|w| dist_point_to_seg(scr, to_scr(w[0]), to_scr(w[1])))
            .fold(f32::INFINITY, f32::min),
        Measure::Point(p) => scr.distance(to_scr(*p)),
        Measure::VolumeLength { a_lps, b_lps, .. } => {
            let Some(p) = plane else {
                return f32::INFINITY;
            };
            let c = crate::roi::patient_space::RoiPatientSpaceLength::new(*a_lps, *b_lps)
                .crossing_on(p, slab);
            if !c.visible {
                return f32::INFINITY;
            }
            dist_point_to_seg(
                scr,
                to_scr(pos2(c.a[0] as f32, c.a[1] as f32)),
                to_scr(pos2(c.b[0] as f32, c.b[1] as f32)),
            )
        }
        Measure::VolumePath {
            points_lps,
            smoothed,
            ..
        } => {
            let Some(p) = plane else {
                return f32::INFINITY;
            };
            let path =
                crate::roi::patient_space::RoiPatientSpacePath::new(points_lps.clone(), *smoothed);
            let app = crate::roi::patient_space::RoiPatientSpacePath::appearance(
                &path.curve(),
                p,
                slab,
            );
            if !app.is_visible() {
                return f32::INFINITY;
            }
            app.outline
                .windows(2)
                .map(|w| {
                    dist_point_to_seg(
                        scr,
                        to_scr(pos2(w[0][0] as f32, w[0][1] as f32)),
                        to_scr(pos2(w[1][0] as f32, w[1][1] as f32)),
                    )
                })
                .fold(f32::INFINITY, f32::min)
        }
        Measure::Brush { mask, .. } => {
            if mask.is_empty() {
                f32::INFINITY
            } else {
                let tl = to_scr(pos2(mask.up_left_x as f32, mask.up_left_y as f32));
                let br = to_scr(pos2(
                    (mask.up_left_x + mask.width) as f32,
                    (mask.up_left_y + mask.height) as f32,
                ));
                let rect = Rect::from_two_pos(tl, br);
                if rect.contains(scr) {
                    0.0
                } else {
                    rect.distance_to_pos(scr)
                }
            }
        }
    }
}

fn translate_measure(m: &mut Measure, d: Vec2) {
    match m {
        Measure::Length(a, b) | Measure::Oval(a, b) | Measure::Rect(a, b) => {
            *a += d;
            *b += d;
        }
        Measure::Angle(a, v, b) => {
            *a += d;
            *v += d;
            *b += d;
        }
        Measure::Cobb(a1, b1, a2, b2) => {
            *a1 += d;
            *b1 += d;
            *a2 += d;
            *b2 += d;
        }
        Measure::Arrow { tip, tail, .. } => {
            *tip += d;
            *tail += d;
        }
        Measure::Polygon(pts) | Measure::Pencil(pts) | Measure::OpenPolygon(pts) => {
            for p in pts {
                *p += d;
            }
        }
        Measure::Point(p) => {
            *p += d;
        }
        Measure::Brush { mask, .. } => {
            mask.translate(d.x.round() as i32, d.y.round() as i32);
        }
        Measure::VolumeLength { .. } | Measure::VolumePath { .. } => {}
    }
}

fn point_in_polygon(pt: Pos2, pts: &[Pos2]) -> bool {
    if pts.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = pts.len() - 1;
    for i in 0..pts.len() {
        let pi = pts[i];
        let pj = pts[j];
        if ((pi.y > pt.y) != (pj.y > pt.y))
            && (pt.x < (pj.x - pi.x) * (pt.y - pi.y) / (pj.y - pi.y + 1e-6) + pi.x)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn hit_test_roi_interior_on_plane(
    m: &Measure,
    px: Pos2,
    scr: Pos2,
    plane: Option<&crate::roi::patient_space::RoiImagePlane>,
    slab: crate::roi::patient_space::RoiPathSlab,
    to_scr: impl Fn(Pos2) -> Pos2,
) -> bool {
    match m {
        Measure::Oval(a, b) => {
            let cx = (a.x + b.x) * 0.5;
            let cy = (a.y + b.y) * 0.5;
            let rx = ((b.x - a.x) * 0.5).abs().max(1.0);
            let ry = ((b.y - a.y) * 0.5).abs().max(1.0);
            let nx = (px.x - cx) / rx;
            let ny = (px.y - cy) / ry;
            nx * nx + ny * ny <= 1.0
                || measure_screen_distance_on_plane(m, scr, plane, slab, to_scr) <= 9.0
        }
        Measure::Rect(a, b) => {
            Rect::from_two_pos(*a, *b).contains(px)
                || measure_screen_distance_on_plane(m, scr, plane, slab, to_scr) <= 9.0
        }
        Measure::Polygon(pts) | Measure::Pencil(pts) => {
            point_in_polygon(px, pts)
                || measure_screen_distance_on_plane(m, scr, plane, slab, to_scr) <= 9.0
        }
        Measure::Brush { mask, .. } => mask.contains_pixel(px.x.floor() as i32, px.y.floor() as i32),
        _ => measure_screen_distance_on_plane(m, scr, plane, slab, to_scr) <= 9.0,
    }
}

/// A hash of the plane, position and grid of `f`, to know when a fused overlay must
/// be resampled.
fn base_plane_hash(f: &Frame) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    if let Some(o) = f.origin {
        for v in o {
            v.to_bits().hash(&mut h);
        }
    }
    for v in f.orientation {
        v.to_bits().hash(&mut h);
    }
    if let Some((r, c)) = f.spacing {
        r.to_bits().hash(&mut h);
        c.to_bits().hash(&mut h);
    }
    (f.width, f.height).hash(&mut h);
    h.finish()
}

/// The MPR plane through `f` (its centre, row and column directions), to resample
/// another volume along exactly the plane `f` shows.
fn base_plane(f: &Frame) -> Option<crate::volume::MprPlane3D> {
    let center = f.patient_coords_at(f.width as f64 * 0.5, f.height as f64 * 0.5)?;
    let o = f.orientation;
    let u = [o[0], o[1], o[2]];
    let v = [o[3], o[4], o[5]];
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    Some(crate::volume::MprPlane3D {
        center_lps: center,
        u_axis: u,
        v_axis: v,
        normal: n,
        offset_mm: 0.0,
        slab_mode: crate::volume::SlabMode::Thin,
        slab_thickness_mm: 0.0,
    })
}

fn rotate_vec3_around_axis(v: [f64; 3], axis: [f64; 3], angle: f64) -> [f64; 3] {
    let (s, c) = angle.sin_cos();
    let k_dot_v = dot3(axis, v);
    let k_cross_v = [
        axis[1] * v[2] - axis[2] * v[1],
        axis[2] * v[0] - axis[0] * v[2],
        axis[0] * v[1] - axis[1] * v[0],
    ];
    let mut out = [
        v[0] * c + k_cross_v[0] * s + axis[0] * k_dot_v * (1.0 - c),
        v[1] * c + k_cross_v[1] * s + axis[1] * k_dot_v * (1.0 - c),
        v[2] * c + k_cross_v[2] * s + axis[2] * k_dot_v * (1.0 - c),
    ];
    let len = (out[0] * out[0] + out[1] * out[1] + out[2] * out[2]).sqrt();
    if len > 1e-12 {
        out[0] /= len;
        out[1] /= len;
        out[2] /= len;
    }
    out
}

impl ViewerApp {
    /// If the viewport holds a DICOM Structured Report (`SR`) or Grayscale Softcopy
    /// Presentation State (`PR`), renders a clean readable report/summary panel inside `view`.
    fn render_sr_or_gsps_viewport(&mut self, ui: &mut egui::Ui, vp_idx: usize, view: Rect) -> bool {
        let (path, modality) = {
            let Some((si, ri)) = self.viewports.get(vp_idx).and_then(|v| v.selected) else {
                return false;
            };
            let Some(se) = self
                .index
                .as_ref()
                .and_then(|idx| idx.studies.get(si))
                .and_then(|st| st.series.get(ri))
            else {
                return false;
            };
            let sl_idx = self.viewports[vp_idx].slice.min(se.slices.len().saturating_sub(1));
            let Some(sl) = se.slices.get(sl_idx) else {
                return false;
            };
            let is_sr_pr = se.modality.eq_ignore_ascii_case("SR")
                || se.modality.eq_ignore_ascii_case("PR");
            let failed = self
                .viewport_slice_key(vp_idx, sl_idx)
                .is_some_and(|k| self.failed.contains_key(&k));
            if !is_sr_pr && !failed {
                return false;
            }
            (sl.path.clone(), se.modality.clone())
        };

        let cached = self.sr_cache.entry(path.clone()).or_insert_with(|| {
            let obj = dicom_object::open_file(&path).ok()?;
            if let Some(gsps) = crate::imaging::sr::GspsState::from_dicom(&obj) {
                let mut text = String::new();
                if !gsps.label.is_empty() {
                    text.push_str(&format!("Label: {}\n", gsps.label));
                }
                if !gsps.description.is_empty() {
                    text.push_str(&format!("Description: {}\n", gsps.description));
                }
                if let Some(w) = gsps.window {
                    text.push_str(&format!("Window: WL {:.1} / WW {:.1}\n", w.level, w.width));
                }
                if gsps.rotation_deg != 0 || gsps.horizontal_flip || gsps.invert {
                    text.push_str(&format!(
                        "Transform: rot {}°, flip H: {}, invert: {}\n",
                        gsps.rotation_deg, gsps.horizontal_flip, gsps.invert
                    ));
                }
                if !gsps.text_annotations.is_empty() {
                    text.push_str("\nAnnotations:\n");
                    for a in &gsps.text_annotations {
                        text.push_str(&format!("  • {a}\n"));
                    }
                }
                return Some((text, Some(gsps)));
            }
            if let Some(sr) = crate::imaging::sr::SrNode::from_dicom(&obj) {
                let txt = sr.format_plain_text();
                if !txt.trim().is_empty() {
                    return Some((txt, None));
                }
            }
            None
        });

        let Some((text, gsps_opt)) = cached.clone() else {
            return false;
        };

        let t = crate::i18n::l;
        let title = if gsps_opt.is_some() {
            t("Presentation State (GSPS)", "Estado de Presentación (GSPS)")
        } else if modality.eq_ignore_ascii_case("SR") {
            t("Structured Report (DICOM SR)", "Informe Estructurado (DICOM SR)")
        } else {
            t("DICOM Document", "Documento DICOM")
        };

        let inner = view.shrink(16.0);
        let mut apply_gsps: Option<crate::imaging::sr::GspsState> = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(title)
                        .strong()
                        .size(15.0)
                        .color(crate::ui::theme::accent_bright()),
                );
                if ui.small_button(t("Copy text", "Copiar texto")).clicked() {
                    ui.ctx().copy_text(text.clone());
                }
                if let Some(ref gsps) = gsps_opt
                    && ui
                        .small_button(t("Apply to other viewports", "Aplicar a otros visores"))
                        .clicked()
                {
                    apply_gsps = Some(gsps.clone());
                }
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt(("sr_scroll", vp_idx))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&text)
                                .monospace()
                                .size(12.5)
                                .color(Color32::from_gray(230)),
                        )
                        .wrap(),
                    );
                });
        });

        if let Some(gsps) = apply_gsps {
            let count = self.tiling.cell_count();
            for (i, vp) in self.viewports.iter_mut().enumerate().take(count) {
                if i != vp_idx && vp.selected.is_some() {
                    if let Some(w) = gsps.window {
                        vp.window = Some(w);
                    }
                    vp.rotation = (gsps.rotation_deg as f32).rem_euclid(360.0);
                    vp.x_flipped = gsps.horizontal_flip;
                    vp.invert = gsps.invert;
                }
            }
        }
        true
    }

    /// Lists all other non-empty series in the active study for the Fusion overlay picker.
    pub(crate) fn fusion_candidate_series(&self, vp_idx: usize) -> Vec<((usize, usize), String)> {
        let Some((st_idx, cur_se)) = self.viewports.get(vp_idx).and_then(|v| v.selected) else {
            return Vec::new();
        };
        let Some(study) = self.index.as_ref().and_then(|idx| idx.studies.get(st_idx)) else {
            return Vec::new();
        };
        study
            .series
            .iter()
            .enumerate()
            .filter(|&(i, s)| i != cur_se && !s.slices.is_empty())
            .map(|(i, s)| {
                let desc = if s.description.is_empty() {
                    format!("Series {}", s.number)
                } else {
                    s.description.clone()
                };
                (
                    (st_idx, i),
                    format!("[{}] {} ({})", s.modality, desc, s.slices.len()),
                )
            })
            .collect()
    }

    /// Picks the best default overlay series in the same study for PET-CT / multi-modality fusion:
    /// prefers `PT` or `NM` series first, else any other series in the same study.
    pub(crate) fn auto_pick_fusion_series(&self, vp_idx: usize) -> Option<(usize, usize)> {
        let (st_idx, cur_se) = self.viewports.get(vp_idx)?.selected?;
        let study = self.index.as_ref()?.studies.get(st_idx)?;
        // First look for a PET or NM series in the same study.
        if let Some((se_idx, _)) = study.series.iter().enumerate().find(|&(i, s)| {
            i != cur_se
                && !s.slices.is_empty()
                && (s.modality.eq_ignore_ascii_case("PT") || s.modality.eq_ignore_ascii_case("NM"))
        }) {
            return Some((st_idx, se_idx));
        }
        // Otherwise pick the first other multi-slice series in the same study.
        study
            .series
            .iter()
            .enumerate()
            .find(|&(i, s)| i != cur_se && s.slices.len() > 1)
            .map(|(i, _)| (st_idx, i))
    }

    /// Renders the 2D PET-CT / multi-modality fusion overlay on top of the base image in `vp_idx`,
    /// aligned in 3D patient (LPS) space. Returns the overlaid `Arc<Frame>` if drawn, for cursor SUV readout.
    fn draw_fusion_overlay(
        &mut self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        vp_idx: usize,
        view: Rect,
        img: Rect,
        base_frame: &Frame,
    ) -> Option<Arc<Frame>> {
        let (f_st, f_se) = {
            let vp = self.viewports.get(vp_idx)?;
            if !vp.fusion.enabled {
                return None;
            }
            vp.fusion.series?
        };

        let (f_slice_idx, f_path, f_frame_num) = {
            let index = self.index.as_ref()?;
            let f_series = index.studies.get(f_st)?.series.get(f_se)?;
            if f_series.slices.is_empty() {
                return None;
            }
            // Match the fused slice nearest in 3D LPS normal distance to the base frame.
            let mut best_idx = None;
            if let Some(b_orig) = base_frame.origin
                && base_frame.is_3d_plane
            {
                let n = [
                    base_frame.orientation[6],
                    base_frame.orientation[7],
                    base_frame.orientation[8],
                ];
                let b_d = b_orig[0] * n[0] + b_orig[1] * n[1] + b_orig[2] * n[2];
                let mut best_dist = f64::INFINITY;
                for (i, s) in f_series.slices.iter().enumerate() {
                    if let Some(pos) = s.position {
                        let d = (pos[0] * n[0] + pos[1] * n[1] + pos[2] * n[2] - b_d).abs();
                        if d < best_dist {
                            best_dist = d;
                            best_idx = Some(i);
                        }
                    }
                }
            }
            if best_idx.is_none()
                && let Some(b_loc) = base_frame.slice_location
            {
                let mut best_dist = f64::INFINITY;
                for (i, s) in f_series.slices.iter().enumerate() {
                    if let Some(loc) = s.slice_location {
                        let d = (loc - b_loc).abs();
                        if d < best_dist {
                            best_dist = d;
                            best_idx = Some(i);
                        }
                    }
                }
            }
            let idx = best_idx.unwrap_or_else(|| {
                let vp = &self.viewports[vp_idx];
                let base_len = vp
                    .selected
                    .and_then(|(bs, br)| index.studies.get(bs)?.series.get(br))
                    .map_or(1, |s| s.slices.len().max(1));
                ((vp.slice * f_series.slices.len()) / base_len)
                    .min(f_series.slices.len() - 1)
            });
            let sref = &f_series.slices[idx];
            (idx, sref.path.clone(), sref.frame)
        };

        let f_key = SliceKey {
            scan_gen: self.scan_gen,
            study: f_st,
            series: f_se,
            slice: f_slice_idx,
        };

        // Once the fused series is built as a volume, sample it along exactly the plane
        // shown here (axial, coronal, sagittal or turned); until then, the stored slice
        // nearest to the plane stands in (right for native axial views only).
        let plane_hash = base_plane_hash(base_frame);
        let resliced = match (self.volumes.get(&(f_st, f_se)), base_frame.is_3d_plane) {
            (Some(vol), true) => {
                let cached = self.viewports[vp_idx]
                    .fusion
                    .resliced
                    .as_ref()
                    .filter(|(h, _)| *h == plane_hash)
                    .map(|(_, f)| f.clone());
                match cached {
                    Some(f) => Some(f),
                    None => base_plane(base_frame).map(|plane| {
                        let f = vol.reslice_plane(&[], &plane);
                        self.viewports[vp_idx].fusion.resliced = Some((plane_hash, f.clone()));
                        f
                    }),
                }
            }
            _ => None,
        };
        let f_frame = if let Some(f) = resliced {
            f
        } else if let Some(cached) = self.cache.get(&f_key) {
            cached.clone()
        } else {
            self.loader.request(Job {
                key: f_key,
                path: f_path,
                frame: f_frame_num,
                urgent: true,
                distance: 0,
            });
            return None;
        };

        let f_win = self.viewports[vp_idx]
            .fusion
            .window
            .unwrap_or_else(|| f_frame.default_window());
        let clut_name = self.viewports[vp_idx].fusion.clut_name.clone();
        let blend = self.viewports[vp_idx].fusion.blend;
        let desired_key = (
            f_key,
            if self.volumes.contains_key(&(f_st, f_se)) { plane_hash } else { 0 },
            blend.mode,
            (blend.factor * 10.0).round() as i32,
            clut_name.clone(),
            f_win.level.to_bits(),
            f_win.width.to_bits(),
        );

        if self.viewports[vp_idx].fusion.tex_key.as_ref() != Some(&desired_key)
            || self.viewports[vp_idx].fusion.texture.is_none()
        {
            let clut = ColourTableBook::table_named(&clut_name);
            let alpha = blend.current_alpha_table();
            let rgba = f_frame.render_fusion_rgba(f_win, false, clut.as_ref(), &alpha);
            let color_img = egui::ColorImage::from_rgba_unmultiplied(
                [f_frame.width as usize, f_frame.height as usize],
                &rgba,
            );
            let tex = ui.ctx().load_texture(
                format!("fusion-{vp_idx}"),
                color_img,
                egui::TextureOptions::LINEAR,
            );
            self.viewports[vp_idx].fusion.texture = Some(tex);
            self.viewports[vp_idx].fusion.tex_key = Some(desired_key);
        }

        let tex_id = self.viewports[vp_idx].fusion.texture.as_ref()?.id();

        // Map the 4 corners of the fused frame into screen space via patient LPS coordinates
        // when both frames have valid 3D planes, so different matrix sizes/FOVs align accurately.
        let corners_px: [Pos2; 4] = if base_frame.is_3d_plane
            && f_frame.is_3d_plane
            && let (Some(b_orig), Some((b_row, b_col))) = (base_frame.origin, base_frame.spacing)
        {
            let fw = f_frame.width as f64;
            let fh = f_frame.height as f64;
            let bo = &base_frame.orientation;
            let mut out = [Pos2::ZERO; 4];
            let f_corners = [(0.0, 0.0), (fw, 0.0), (fw, fh), (0.0, fh)];
            for (idx, &(cx, cy)) in f_corners.iter().enumerate() {
                if let Some(lps) = f_frame.patient_coords_at(cx, cy) {
                    let rel = [lps[0] - b_orig[0], lps[1] - b_orig[1], lps[2] - b_orig[2]];
                    // Distance from the first pixel's centre, in pixels; the screen
                    // mapping counts from the image's edge, half a pixel earlier.
                    let bx = (rel[0] * bo[0] + rel[1] * bo[1] + rel[2] * bo[2]) / b_col + 0.5;
                    let by = (rel[0] * bo[3] + rel[1] * bo[4] + rel[2] * bo[5]) / b_row + 0.5;
                    out[idx] = pos2(bx as f32, by as f32);
                }
            }
            out
        } else {
            let bw = base_frame.width as f32;
            let bh = base_frame.height as f32;
            [pos2(0.0, 0.0), pos2(bw, 0.0), pos2(bw, bh), pos2(0.0, bh)]
        };

        let scr = [
            self.pixel_to_screen(vp_idx, img, base_frame, corners_px[0]),
            self.pixel_to_screen(vp_idx, img, base_frame, corners_px[1]),
            self.pixel_to_screen(vp_idx, img, base_frame, corners_px[2]),
            self.pixel_to_screen(vp_idx, img, base_frame, corners_px[3]),
        ];

        let mut mesh = egui::Mesh::with_texture(tex_id);
        let uvs = [
            pos2(0.0, 0.0),
            pos2(1.0, 0.0),
            pos2(1.0, 1.0),
            pos2(0.0, 1.0),
        ];
        for i in 0..4 {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: scr[i],
                uv: uvs[i],
                color: Color32::WHITE,
            });
        }
        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        painter.with_clip_rect(view).add(egui::Shape::mesh(mesh));

        Some(f_frame)
    }
}

/// GPU slots for the magnifier start here, apart from the viewports' own.
const LOUPE_GPU_SLOT: usize = 1000;

/// Put the magnifier beside the pointer, below and to the right, flipping to
/// the other side where it would leave the viewport (Ruthos `loupe::placement`).
fn loupe_placement(cell: Rect, pointer: Pos2, size: f32) -> Rect {
    const GAP: f32 = 24.0;
    let mut x = pointer.x + GAP;
    if x + size > cell.right() - 4.0 {
        x = pointer.x - GAP - size;
    }
    let mut y = pointer.y + GAP;
    if y + size > cell.bottom() - 4.0 {
        y = pointer.y - GAP - size;
    }
    let x = x.max(cell.left() + 4.0);
    let y = y.max(cell.top() + 4.0);
    Rect::from_min_size(Pos2::new(x, y), egui::Vec2::splat(size))
}

#[cfg(test)]
mod loupe_tests {
    use super::*;

    // From Ruthos loupe.rs tests.
    #[test]
    fn placement_flips_near_edges() {
        let cell = Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(800.0, 600.0));
        let r = loupe_placement(cell, Pos2::new(100.0, 100.0), 160.0);
        assert_eq!(r.min, Pos2::new(124.0, 124.0));
        let r = loupe_placement(cell, Pos2::new(750.0, 100.0), 160.0);
        assert!(r.right() <= 800.0 && r.left() < 750.0);
        let r = loupe_placement(cell, Pos2::new(100.0, 580.0), 160.0);
        assert!(r.bottom() <= 600.0 && r.top() < 580.0);
        let r = loupe_placement(cell, Pos2::new(790.0, 590.0), 160.0);
        assert!(cell.contains_rect(r));
    }
}
