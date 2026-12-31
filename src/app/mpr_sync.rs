use super::*;

/// Moves the plane's centre sideways (within the plane, never along its normal, so
/// the scroll range is unchanged) so that `target_lps` shows at the image centre:
/// the matching anatomy then sits where it does in the reference viewport. Only for
/// turned planes; a native plane shows the source slice as stored.
fn recenter_in_plane(plane: &mut MprPlane3D, vol: &crate::volume::Volume3D, target_lps: [f64; 3]) {
    let mut moved = plane.clone();
    let d = sub3(target_lps, vol.center_lps);
    moved.center_lps = sub3(target_lps, scale3(plane.normal, dot3(d, plane.normal)));
    if !vol.mpr_plane_geometry(&moved).native_aligned && !vol.mpr_plane_geometry(plane).native_aligned {
        plane.center_lps = moved.center_lps;
    }
}

impl ViewerApp {
    pub(crate) fn disable_viewport_mpr(&mut self, vp_idx: usize) {
        if let (Some(vol), Some(plane)) = (
            self.viewport_volume(vp_idx).cloned(),
            self.viewports[vp_idx].mpr_plane.clone(),
        )
            && vol.depth > 0 {
                let vox = vol.lps_to_voxel(plane.slice_center_lps());
                let mapped = (vox[2].round() as isize).clamp(0, vol.depth as isize - 1) as usize;
                self.viewports[vp_idx].slice = mapped;
            }
        self.viewports[vp_idx].mpr_enabled = false;
        self.viewports[vp_idx].mpr_plane = None;
        self.viewports[vp_idx].mpr_cached = None;
        if self.pending_plane_switch.is_some_and(|ps| ps.vp_idx == vp_idx) {
            self.pending_plane_switch = None;
        }
    }

    pub(crate) fn link_group_color(group: u8) -> Color32 {
        match group {
            1 => Color32::from_rgb(56, 189, 248),  // Blue / Cyan
            2 => Color32::from_rgb(251, 191, 36),  // Gold / Amber
            3 => Color32::from_rgb(52, 211, 153),  // Emerald
            4 => Color32::from_rgb(244, 114, 182), // Pink / Magenta
            _ => Color32::from_gray(140),
        }
    }

    pub(crate) fn any_link_enabled(&self) -> bool {
        self.link_zoom || self.link_wl || self.link_cut
    }

    pub(crate) fn ensure_default_link_pair(&mut self) {
        if self.tiling.cell_count() == 2
            && self.any_link_enabled()
            && self.viewports.iter().take(2).all(|v| v.link_group == 0)
        {
            self.viewports[0].link_group = 1;
            self.viewports[1].link_group = 1;
        }
    }

    pub(crate) fn are_viewports_linked(&self, a: usize, b: usize) -> bool {
        if a == b {
            return false;
        }
        if self.ortho_mpr_active {
            return a < 3 && b < 3;
        }
        if self.tiling.cell_count() <= 1 {
            return false;
        }
        let ga = self.viewports.get(a).map_or(0, |v| v.link_group);
        let gb = self.viewports.get(b).map_or(0, |v| v.link_group);
        if ga != 0 && ga == gb {
            true
        } else if self.tiling.cell_count() == 2 && ga == 0 && gb == 0 {
            self.any_link_enabled()
        } else {
            false
        }
    }

    fn viewport_fov_mm(&self, vp_idx: usize) -> Option<f32> {
        if self.viewports.get(vp_idx)?.mpr_enabled
            && let Some(vol) = self.viewport_volume(vp_idx)
        {
            let fx = vol.width as f32 * vol.spacing[0] as f32;
            let fy = vol.height as f32 * vol.spacing[1] as f32;
            return Some(fx.max(fy).max(1.0));
        }
        let f = self.viewport_frame(vp_idx)?;
        let (rs, cs) = f.spacing?;
        let w = f.width as f32 * cs as f32;
        let h = f.height as f32 * rs as f32;
        Some(w.max(h).max(1.0))
    }

    fn viewport_min_side(&self, vp_idx: usize) -> f32 {
        self.viewport_rects
            .get(vp_idx)
            .filter(|r| r.is_positive())
            .map_or(1.0, |r| r.width().min(r.height()).max(1.0))
    }

    pub(crate) fn apply_same_size_zoom_from(&mut self, leader_idx: usize) {
        // Preferred: match the scale actually on screen (mm per screen pixel).
        if let Some(Some(lead_base)) = self.viewport_mm_per_px.get(leader_idx).copied() {
            let leader_zoom = self.viewports[leader_idx].zoom;
            let count = self.tiling.cell_count();
            let mut all_measured = true;
            let mut updates = Vec::new();
            for i in 0..count {
                if i == leader_idx || !self.are_viewports_linked(leader_idx, i) || self.viewports[i].selected.is_none() {
                    continue;
                }
                match self.viewport_mm_per_px.get(i).copied().flatten() {
                    Some(base) => updates.push((i, leader_zoom * base / lead_base.max(1e-6))),
                    None => all_measured = false,
                }
            }
            for (i, z) in updates {
                self.viewports[i].zoom = z.clamp(0.05, 50.0);
            }
            if all_measured {
                return;
            }
        }
        let Some(leader_fov) = self.viewport_fov_mm(leader_idx) else {
            return;
        };
        let leader_zoom = self.viewports[leader_idx].zoom;
        let leader_side = self.viewport_min_side(leader_idx);
        let count = self.tiling.cell_count();
        for i in 0..count {
            if self.are_viewports_linked(leader_idx, i)
                && self.viewports[i].selected.is_some()
                && let Some(other_fov) = self.viewport_fov_mm(i)
            {
                let other_side = self.viewport_min_side(i);
                let z = leader_zoom * (other_fov / leader_fov.max(1e-3)) * (leader_side / other_side);
                self.viewports[i].zoom = z.clamp(0.05, 50.0);
            }
        }
    }

    pub(super) fn sync_zoom_from(&mut self, leader_idx: usize, factor: f32) {
        if !self.ortho_mpr_active && !self.link_zoom {
            return;
        }
        if self.solo_adjust {
            // Zoomed alone on purpose: keep the sizes different from now on.
            self.link_zoom_same_size = false;
            return;
        }
        if self.link_zoom_same_size && !self.ortho_mpr_active && self.viewport_fov_mm(leader_idx).is_some() {
            self.apply_same_size_zoom_from(leader_idx);
            return;
        }
        let count = self.tiling.cell_count();
        for i in 0..count {
            if self.are_viewports_linked(leader_idx, i) && self.viewports[i].selected.is_some() {
                let vp = &mut self.viewports[i];
                vp.zoom = (vp.zoom * factor).clamp(0.05, 50.0);
            }
        }
    }

    pub(super) fn sync_pan_from(&mut self, leader_idx: usize, delta: Vec2) {
        if self.solo_adjust || (!self.ortho_mpr_active && !self.link_zoom) {
            return;
        }
        let count = self.tiling.cell_count();
        for i in 0..count {
            if self.are_viewports_linked(leader_idx, i) && self.viewports[i].selected.is_some() {
                self.viewports[i].pan += delta;
            }
        }
    }

    /// Turns every linked viewport by the same in-plane amount `delta_deg` the leader
    /// just turned. A difference set on purpose between two viewports (for a patient
    /// lying rolled on one date) is kept: rotation follows as a change, not a copy.
    pub(crate) fn sync_rotation_from(&mut self, leader_idx: usize, delta_deg: f32) {
        if self.solo_adjust || delta_deg == 0.0 || (!self.ortho_mpr_active && !self.any_link_enabled()) {
            return;
        }
        let count = self.tiling.cell_count();
        for i in 0..count {
            if i != leader_idx
                && self.are_viewports_linked(leader_idx, i)
                && self.viewports[i].selected.is_some()
            {
                let r = &mut self.viewports[i].rotation;
                *r = (*r + delta_deg).rem_euclid(360.0);
            }
        }
    }

    /// After the leader's plane turned by `delta` (see `MprPlane3D::rotation_since`),
    /// turns linked viewports to match. With a trusted or locked registration the
    /// follower takes the registered orientation; otherwise it turns by the same
    /// `delta`, keeping any difference set between the two by hand.
    pub(super) fn sync_mpr_orientation_from(&mut self, leader_idx: usize, delta: [[f64; 3]; 3]) {
        if self.ortho_mpr_active || (!self.link_cut && !self.link_zoom) {
            return;
        }
        if self.solo_adjust {
            self.pending_relock = Some(leader_idx);
            return;
        }
        let Some(leader_sel) = self.viewports.get(leader_idx).and_then(|v| v.selected) else {
            return;
        };
        let Some(lp) = self.effective_mpr_plane(leader_idx) else {
            return;
        };
        let leader_lps = lp.slice_center_lps();
        let count = self.tiling.cell_count();
        for other_idx in 0..count {
            if !self.are_viewports_linked(leader_idx, other_idx) {
                continue;
            }
            let Some(other_sel) = self.viewports[other_idx].selected else {
                continue;
            };
            if !self.viewports[other_idx].mpr_enabled {
                continue;
            }
            let Some(mut op) = self.effective_mpr_plane(other_idx) else {
                continue;
            };
            let reg_opt = self.registrations.get(&(leader_sel, other_sel)).cloned();
            if let Some(reg) = reg_opt.filter(|r| r.is_reliable()) {
                let target_lps = reg.transform_point(leader_lps);
                let rot_v = |m: [[f64; 3]; 3], v: [f64; 3]| -> [f64; 3] {
                    [
                        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
                        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
                        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
                    ]
                };
                let rotation = reg.rotation_at(leader_lps);
                op.u_axis = rot_v(rotation, lp.u_axis);
                op.v_axis = rot_v(rotation, lp.v_axis);
                op.normal = rot_v(rotation, lp.normal);
                op.offset_mm = dot3(sub3(target_lps, op.center_lps), op.normal);
            } else {
                op.rotate_axes(delta);
                if let Some(other_vol) = self.volumes.get(&other_sel) {
                    let proj = dot3(sub3(leader_lps, op.center_lps), op.normal);
                    let half = other_vol.projected_half_span_mm(op.normal).max(1.0);
                    if proj.abs() <= half + 20.0 {
                        op.offset_mm = proj;
                    }
                }
            }
            self.viewports[other_idx].mpr_plane = Some(op);
            self.viewports[other_idx].mpr_cached = None;
            self.sync_slice_index_from_mpr_plane(other_idx);
        }
    }

    pub(super) fn sync_window_delta(&mut self, leader_idx: usize, d_level: f32, d_width: f32) {
        if self.solo_adjust || (!self.ortho_mpr_active && !self.link_wl) {
            return;
        }
        let count = self.tiling.cell_count();
        for i in 0..count {
            if !self.are_viewports_linked(leader_idx, i) || self.viewports[i].selected.is_none() {
                continue;
            }
            let base = if let Some(w) = self.viewports[i].window {
                Some(w)
            } else {
                self.viewport_frame(i).map(|f| self.effective_window(i, f))
            };
            if let Some(w) = base {
                self.viewports[i].window = Some(Window {
                    level: w.level + d_level,
                    width: (w.width + d_width).max(1.0),
                });
            }
        }
    }

    pub(crate) fn viewport_volume(&self, vp_idx: usize) -> Option<&Arc<Volume3D>> {
        let sel = self.viewports.get(vp_idx)?.selected?;
        self.volumes.get(&sel)
    }

    pub(crate) fn viewport_sibling_volumes(&self, vp_idx: usize) -> Vec<Arc<Volume3D>> {
        let Some((st_idx, se_idx)) = self.viewports.get(vp_idx).and_then(|v| v.selected) else {
            return Vec::new();
        };
        let Some(study) = self.study_at(st_idx) else {
            return Vec::new();
        };
        let Some(gid) = study.series.get(se_idx).and_then(|s| s.mpr_group_id) else {
            return Vec::new();
        };
        let Some(group) = study.mpr_groups.get(gid) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for &other_se in &group.series_indices {
            if other_se != se_idx
                && let Some(v) = self.volumes.get(&(st_idx, other_se)) {
                    out.push(v.clone());
                }
        }
        out
    }

    pub(super) fn viewport_slice_key(&self, vp_idx: usize, slice: usize) -> Option<SliceKey> {
        let (study, series) = self.viewports.get(vp_idx)?.selected?;
        Some(SliceKey {
            scan_gen: self.scan_gen,
            study,
            series,
            slice,
        })
    }

    pub(crate) fn viewport_frame(&self, vp_idx: usize) -> Option<&Arc<Frame>> {
        let vp = self.viewports.get(vp_idx)?;
        if vp.mpr_enabled
            && let Some((_, ref f, _)) = vp.mpr_cached {
                return Some(f);
            }
        let slice = vp.slice;
        let key = self.viewport_slice_key(vp_idx, slice)?;
        self.cache.get(&key)
    }

    pub(super) fn ensure_mpr_frame(&mut self, vp_idx: usize) -> Option<(Arc<Frame>, SliceKey)> {
        if !self.viewports.get(vp_idx)?.mpr_enabled {
            return None;
        }
        let vol = self.viewport_volume(vp_idx)?.clone();
        if self.viewports[vp_idx].mpr_plane.is_none() {
            let mut p = MprPlane3D::from_volume_native(&vol);
            let cur_s = self.viewports[vp_idx].slice.min(vol.depth.saturating_sub(1));
            let z_lps = vol.voxel_to_lps([
                vol.width as f64 * 0.5,
                vol.height as f64 * 0.5,
                cur_s as f64,
            ]);
            p.offset_mm = dot3(sub3(z_lps, p.center_lps), p.normal);
            self.viewports[vp_idx].mpr_plane = Some(p);
        }
        let plane = self.viewports[vp_idx].mpr_plane.clone()?;
        if let Some((ref cached_p, ref cached_f, cached_k)) = self.viewports[vp_idx].mpr_cached
            && *cached_p == plane {
                return Some((cached_f.clone(), cached_k));
            }
        let siblings = if self.blend_siblings {
            self.viewport_sibling_volumes(vp_idx)
        } else {
            Vec::new()
        };
        let frame = vol.reslice_plane(&siblings, &plane);
        let vp = &mut self.viewports[vp_idx];
        vp.mpr_seq = vp.mpr_seq.wrapping_add(1);
        let key = SliceKey {
            scan_gen: self.scan_gen | (1u64 << 62),
            study: vp_idx,
            series: 0,
            slice: vp.mpr_seq,
        };
        vp.mpr_cached = Some((plane, frame.clone(), key));
        Some((frame, key))
    }

    /// Returns `(volume, plane_geom, metadata_frame)` when `vp_idx` can render MPR directly
    /// from the GPU 3D texture without CPU reslicing.
    pub(super) fn mpr_gpu_target(
        &mut self,
        vp_idx: usize,
    ) -> Option<(Arc<Volume3D>, crate::volume::MprPlaneGeometry, Arc<Frame>)> {
        let gpu = self.gpu?;
        let vp = &self.viewports[vp_idx];
        if !vp.mpr_enabled || vp.convolution_idx.is_some() {
            return None;
        }
        let vol = self.viewport_volume(vp_idx)?.clone();
        if vol.width as u32 > gpu.max_texture_3d
            || vol.height as u32 > gpu.max_texture_3d
            || vol.depth as u32 > gpu.max_texture_3d
        {
            return None;
        }
        if self.blend_siblings && self.viewport_sibling_volumes(vp_idx).len() > 1 {
            return None;
        }
        if self.viewports[vp_idx].mpr_plane.is_none() {
            let mut p = MprPlane3D::from_volume_native(&vol);
            let cur_s = self.viewports[vp_idx].slice.min(vol.depth.saturating_sub(1));
            let z_lps = vol.voxel_to_lps([
                vol.width as f64 * 0.5,
                vol.height as f64 * 0.5,
                cur_s as f64,
            ]);
            p.offset_mm = dot3(sub3(z_lps, p.center_lps), p.normal);
            self.viewports[vp_idx].mpr_plane = Some(p);
        }
        let plane = self.viewports[vp_idx].mpr_plane.as_ref()?;
        let geom = vol.mpr_plane_geometry(plane);
        if geom.width > gpu.max_texture || geom.height > gpu.max_texture {
            return None;
        }
        let meta_frame = Arc::new(vol.frame_with_pixels(&geom, Vec::new()));
        Some((vol, geom, meta_frame))
    }

    /// Which standard plane the viewport is showing right now, for lighting up the
    /// Ax / Cor / Sag buttons. The series' own acquisition plane counts as its plane
    /// even when the scanner tilted it (gantry tilt); any other plane must be within
    /// about 3° of a patient axis, otherwise it is oblique and no button lights up.
    pub(crate) fn viewport_display_plane(&self, vp_idx: usize) -> crate::dicom_index::DominantPlane {
        use crate::dicom_index::DominantPlane;
        let Some(vp) = self.viewports.get(vp_idx) else {
            return DominantPlane::Unknown;
        };
        let native = self.viewport_series(vp_idx).map(|s| s.dominant_plane);
        let Some(plane) = self.effective_mpr_plane(vp_idx).filter(|_| vp.mpr_enabled) else {
            return native.unwrap_or(DominantPlane::Unknown);
        };
        let n = plane.normal;
        if let Some(vol) = self.viewport_volume(vp_idx) {
            let nat = MprPlane3D::from_volume_native(vol).normal;
            let dot = (n[0] * nat[0] + n[1] * nat[1] + n[2] * nat[2]).abs();
            if dot > 0.9998 {
                return native.unwrap_or(DominantPlane::Unknown);
            }
        }
        let (ax, ay, az) = (n[0].abs(), n[1].abs(), n[2].abs());
        const ON_AXIS: f64 = 0.9986; // cos 3°
        if az > ON_AXIS {
            DominantPlane::Axial
        } else if ay > ON_AXIS {
            DominantPlane::Coronal
        } else if ax > ON_AXIS {
            DominantPlane::Sagittal
        } else {
            DominantPlane::Oblique
        }
    }

    pub(crate) fn effective_mpr_plane(&self, vp_idx: usize) -> Option<MprPlane3D> {
        let vp = self.viewports.get(vp_idx)?;
        if vp.mpr_enabled
            && let Some(ref p) = vp.mpr_plane {
                return Some(p.clone());
            }
        let vol = self.viewport_volume(vp_idx)?;
        let mut p = MprPlane3D::from_volume_native(vol);
        let cur_s = vp.slice.min(vol.depth.saturating_sub(1));
        let z_lps = vol.voxel_to_lps([
            vol.width as f64 * 0.5,
            vol.height as f64 * 0.5,
            cur_s as f64,
        ]);
        p.offset_mm = dot3(sub3(z_lps, p.center_lps), p.normal);
        Some(p)
    }

    pub(super) fn sync_slice_index_from_mpr_plane(&mut self, vp_idx: usize) {
        let Some(vol) = self.viewport_volume(vp_idx).cloned() else {
            return;
        };
        let Some(plane) = self.viewports[vp_idx].mpr_plane.clone() else {
            return;
        };
        let count = self.viewport_slice_count(vp_idx);
        if count <= 1 {
            return;
        }
        let vol_normal = MprPlane3D::from_volume_native(&vol).normal;
        let d = dot3(plane.normal, vol_normal);
        if d.abs() > 0.99 && vol.depth > 1 {
            let vox = vol.lps_to_voxel(plane.slice_center_lps());
            let frac = (vox[2] / (vol.depth - 1) as f64).clamp(0.0, 1.0);
            self.viewports[vp_idx].slice = (frac * (count - 1) as f64).round() as usize;
        } else {
            let (lo, hi) = vol.content_span_mm(plane.normal);
            let mut t = ((plane.offset_mm - lo) / (hi - lo).max(1.0)).clamp(0.0, 1.0);
            if d < 0.0 {
                t = 1.0 - t;
            }
            self.viewports[vp_idx].slice = (t * (count - 1) as f64).round() as usize;
        }
    }

    pub(crate) fn set_viewport_mpr_plane(
        &mut self,
        vp_idx: usize,
        plane: MprPlane3D,
        synchronize_others: bool,
    ) {
        let delta_mm = self.viewports[vp_idx]
            .mpr_plane
            .as_ref()
            .map(|p| plane.offset_mm - p.offset_mm)
            .unwrap_or(0.0);
        self.viewports[vp_idx].mpr_enabled = true;
        self.viewports[vp_idx].mpr_plane = Some(plane);
        self.sync_slice_index_from_mpr_plane(vp_idx);
        if synchronize_others && self.solo_adjust && self.link_cut {
            self.pending_relock = Some(vp_idx);
        }
        if synchronize_others && !self.solo_adjust && self.sync_mode != SliceSynchronization::Off {
            self.synchronize_mpr_followers_with_delta(vp_idx, delta_mm);
        }
    }

    pub(super) fn synchronize_mpr_followers(&mut self, leader_idx: usize) -> bool {
        self.synchronize_mpr_followers_with_delta(leader_idx, 0.0)
    }

    pub(super) fn synchronize_mpr_followers_with_delta(
        &mut self,
        leader_idx: usize,
        delta_mm: f64,
    ) -> bool {
        if !self.ortho_mpr_active && (!self.link_cut || self.sync_mode == SliceSynchronization::Off) {
            return false;
        }
        let cell_count = self.tiling.cell_count();
        if cell_count <= 1 {
            return false;
        }
        let Some(leader_sel) = self.viewports[leader_idx].selected else {
            return false;
        };
        let Some(leader_plane) = self.effective_mpr_plane(leader_idx) else {
            return false;
        };

        let mut synced_any = false;
        let mut updates: Vec<(usize, MprPlane3D)> = Vec::new();
        let mut slice_2d_updates: Vec<(usize, usize)> = Vec::new();
        for other_idx in 0..cell_count {
            if !self.are_viewports_linked(leader_idx, other_idx) {
                continue;
            }
            let Some(other_sel) = self.viewports[other_idx].selected else {
                continue;
            };
            let other_mpr = self.viewports[other_idx].mpr_enabled;
            if other_sel == leader_sel {
                if other_mpr && let Some(mut other_plane) = self.effective_mpr_plane(other_idx) {
                    if dot3(leader_plane.normal, other_plane.normal).abs() > 0.99 {
                        other_plane.offset_mm = leader_plane.offset_mm;
                        updates.push((other_idx, other_plane));
                    } else {
                        let lps = leader_plane.slice_center_lps();
                        other_plane.offset_mm =
                            dot3(sub3(lps, other_plane.center_lps), other_plane.normal);
                        updates.push((other_idx, other_plane));
                    }
                }
                continue;
            }
            let leader_lps = leader_plane.slice_center_lps();
            let reg_opt = self.registrations.get(&(leader_sel, other_sel)).cloned();
            let reliable_reg = reg_opt.as_ref().filter(|r| r.is_reliable());
            if let Some(reg) = reliable_reg {
                let target_lps = reg.transform_point(leader_lps);
                if other_mpr && let Some(mut other_plane) = self.effective_mpr_plane(other_idx) {
                    // Never force-change the follower's plane orientation (Ax/Cor/Sag);
                    // only project the cut position onto the follower's own normal.
                    // With per-level alignment, turn it by the change in the local
                    // fit between the old and new height (a few degrees at most).
                    if !reg.local.is_empty() && delta_mm.abs() > 1e-6 {
                        let before = sub3(leader_lps, scale3(leader_plane.normal, delta_mm));
                        let turn = crate::volume::rotation_between(
                            reg.rotation_at(before),
                            reg.rotation_at(leader_lps),
                        );
                        other_plane.rotate_axes(turn);
                    }
                    if let Some(vol) = self.volumes.get(&other_sel) {
                        recenter_in_plane(&mut other_plane, vol, target_lps);
                    }
                    other_plane.offset_mm =
                        dot3(sub3(target_lps, other_plane.center_lps), other_plane.normal);
                    updates.push((other_idx, other_plane));
                } else if let Some(vol) = self.volumes.get(&other_sel)
                    && vol.depth > 0
                {
                    let vox = vol.lps_to_voxel(target_lps);
                    let mapped = (vox[2].round() as isize).clamp(0, vol.depth as isize - 1) as usize;
                    slice_2d_updates.push((other_idx, mapped));
                }
            } else if other_mpr
                && let Some(mut other_plane) = self.effective_mpr_plane(other_idx)
                && let Some(other_vol) = self.volumes.get(&other_sel)
            {
                let same_for = matches!(
                    (
                        self.volumes.get(&leader_sel).and_then(|v| v.frame_of_reference_uid.as_deref()),
                        other_vol.frame_of_reference_uid.as_deref(),
                    ),
                    (Some(a), Some(b)) if !a.is_empty() && a == b
                );
                let proj_offset =
                    dot3(sub3(leader_lps, other_plane.center_lps), other_plane.normal);
                let other_half = other_vol.projected_half_span_mm(other_plane.normal).max(1.0);
                if same_for || proj_offset.abs() <= other_half + 20.0 {
                    other_plane.offset_mm = proj_offset;
                    updates.push((other_idx, other_plane));
                } else if delta_mm.abs() > 1e-6 {
                    other_plane.offset_mm =
                        (other_plane.offset_mm + delta_mm).clamp(-other_half, other_half);
                    updates.push((other_idx, other_plane));
                }
            }
        }

        for (other_idx, target_plane) in updates {
            self.viewports[other_idx].mpr_plane = Some(target_plane);
            self.sync_slice_index_from_mpr_plane(other_idx);
            synced_any = true;
        }
        for (other_idx, mapped_slice) in slice_2d_updates {
            self.viewports[other_idx].slice = mapped_slice;
            synced_any = true;
        }
        synced_any
    }

    /// Manually locks the current 3D plane & slice offset of all visible follower viewports
    /// to the active leader viewport (`⚓ Lock 3D Sync`).
    pub(crate) fn lock_current_3d_alignment(&mut self) {
        self.ensure_default_link_pair();
        self.link_cut = true;
        let leader_idx = self.active_viewport;
        let Some(leader_sel) = self.viewports[leader_idx].selected else {
            return;
        };
        let Some(leader_plane) = self.effective_mpr_plane(leader_idx) else {
            return;
        };
        let leader_slice_pt = leader_plane.slice_center_lps();
        let cell_count = self.tiling.cell_count();

        let mut new_regs = Vec::new();
        for other_idx in 0..cell_count {
            if !self.are_viewports_linked(leader_idx, other_idx) {
                continue;
            }
            let Some(other_sel) = self.viewports[other_idx].selected else {
                continue;
            };
            if other_sel == leader_sel {
                continue;
            }
            let Some(mut other_plane) = self.effective_mpr_plane(other_idx) else {
                continue;
            };
            let rel_rot = (self.viewports[other_idx].rotation - self.viewports[leader_idx].rotation
                + 540.0)
                .rem_euclid(360.0)
                - 180.0;
            if rel_rot.abs() > 0.01 {
                other_plane.orbit_3d(0.0, 0.0, -(rel_rot as f64));
                self.viewports[other_idx].mpr_plane = Some(other_plane.clone());
                self.viewports[other_idx].mpr_cached = None;
                self.viewports[other_idx].rotation = self.viewports[leader_idx].rotation;
            }
            let other_slice_pt = other_plane.slice_center_lps();
            // Build the orthogonal rotation mapping `leader_plane` axes `(u, v, n)` to `other_plane` axes `(u, v, n)`.
            let u_a = leader_plane.u_axis;
            let v_a = leader_plane.v_axis;
            let n_a = leader_plane.normal;
            let u_b = other_plane.u_axis;
            let v_b = other_plane.v_axis;
            let n_b = other_plane.normal;
            // R = [u_b | v_b | n_b] * [u_a | v_a | n_a]^T
            let mut rot = [[0.0f64; 3]; 3];
            for r in 0..3 {
                for c in 0..3 {
                    rot[r][c] = u_b[r] * u_a[c] + v_b[r] * v_a[c] + n_b[r] * n_a[c];
                }
            }
            let reg_fwd = RigidTransform3D {
                pivot_source_lps: leader_slice_pt,
                pivot_target_lps: other_slice_pt,
                rotation: rot,
                correlation: 1.0,
                outline_based: false,
                local: Vec::new(),
            };
            let rot_inv = [
                [rot[0][0], rot[1][0], rot[2][0]],
                [rot[0][1], rot[1][1], rot[2][1]],
                [rot[0][2], rot[1][2], rot[2][2]],
            ];
            let reg_rev = RigidTransform3D {
                pivot_source_lps: other_slice_pt,
                pivot_target_lps: leader_slice_pt,
                rotation: rot_inv,
                correlation: 1.0,
                outline_based: false,
                local: Vec::new(),
            };
            new_regs.push(((leader_sel, other_sel), reg_fwd));
            new_regs.push(((other_sel, leader_sel), reg_rev));
        }
        for (pair, reg) in new_regs {
            self.locked_pairs.insert(pair);
            self.registrations_in_flight.remove(&pair);
            self.registrations.insert(pair, reg);
        }
        self.message = Some(crate::i18n::l("Alignment locked: each viewport keeps its current position and angle relative to the others.", "Alineación fijada: posición y ángulo actuales de cada visor se mantienen al desplazar o rotar.").into());
    }

    /// Optimal side-by-side comparison mode: links Zoom (`= mm` same physical size), Cut,
    /// and optionally WL/WW across the selected viewports, enables 3D MPR where volumes exist,
    /// and aligns XYZ planes (orientation + slice height) across the compared viewports.
    /// Turns `other_idx` to look like `leader_idx`: the same plane orientation and the
    /// matching position (through a trusted or locked registration when there is one,
    /// otherwise by patient coordinates), and the same 2D rotation and flips.
    pub(crate) fn align_plane_to(&mut self, leader_idx: usize, other_idx: usize) {
        let (Some(leader_sel), Some(other_sel)) =
            (self.viewports[leader_idx].selected, self.viewports[other_idx].selected)
        else {
            return;
        };
        self.viewports[other_idx].rotation = self.viewports[leader_idx].rotation;
        self.viewports[other_idx].x_flipped = self.viewports[leader_idx].x_flipped;
        self.viewports[other_idx].y_flipped = self.viewports[leader_idx].y_flipped;
        self.viewports[other_idx].pan = self.viewports[leader_idx].pan;
        // Its image changes size when turned: match "= mm" again once it is drawn.
        if let Some(slot) = self.viewport_mm_per_px.get_mut(other_idx) {
            *slot = None;
        }
        if self.link_zoom && self.link_zoom_same_size {
            self.pending_zoom_match = Some(leader_idx);
        }
        let Some(lp) = self.effective_mpr_plane(leader_idx) else {
            return;
        };
        if self.viewport_volume(other_idx).is_some() {
            self.viewports[other_idx].mpr_enabled = true;
        }
        let Some(mut op) = self.effective_mpr_plane(other_idx) else {
            return;
        };
        let leader_lps = lp.slice_center_lps();
        if let Some(reg) = self
            .registrations
            .get(&(leader_sel, other_sel))
            .filter(|r| r.is_reliable())
            .cloned()
        {
            let target_lps = reg.transform_point(leader_lps);
            let rotation = reg.rotation_at(leader_lps);
            op.u_axis = crate::volume::mat3_mul_vec(rotation, lp.u_axis);
            op.v_axis = crate::volume::mat3_mul_vec(rotation, lp.v_axis);
            op.normal = crate::volume::mat3_mul_vec(rotation, lp.normal);
            if let Some(vol) = self.volumes.get(&other_sel) {
                recenter_in_plane(&mut op, vol, target_lps);
            }
            op.offset_mm = dot3(sub3(target_lps, op.center_lps), op.normal);
        } else {
            op.u_axis = lp.u_axis;
            op.v_axis = lp.v_axis;
            op.normal = lp.normal;
            let proj = dot3(sub3(leader_lps, op.center_lps), op.normal);
            let in_range = self.volumes.get(&other_sel).is_some_and(|v| {
                proj.abs() <= v.projected_half_span_mm(op.normal).max(1.0) + 20.0
            });
            if in_range {
                op.offset_mm = proj;
            }
        }
        self.viewports[other_idx].mpr_plane = Some(op);
        self.viewports[other_idx].mpr_cached = None;
        self.sync_slice_index_from_mpr_plane(other_idx);
    }

    /// Matches "= mm" zoom from the viewport set by `pending_zoom_match` once every
    /// viewport linked to it has been drawn and measured with its current image.
    pub(super) fn finish_pending_zoom_match(&mut self, ctx: &egui::Context) {
        let Some(leader) = self.pending_zoom_match else {
            return;
        };
        let count = self.tiling.cell_count();
        if leader >= count || !self.link_zoom || !self.link_zoom_same_size {
            self.pending_zoom_match = None;
            return;
        }
        let measured = |i: usize| self.viewport_mm_per_px.get(i).copied().flatten().is_some();
        let ready = measured(leader)
            && (0..count).all(|i| {
                i == leader
                    || self.viewports[i].selected.is_none()
                    || !self.are_viewports_linked(leader, i)
                    || measured(i)
            });
        if ready {
            self.pending_zoom_match = None;
            self.apply_same_size_zoom_from(leader);
        }
        ctx.request_repaint();
    }

    /// When a link is switched on, the viewport being worked in (`leader_idx`) is the
    /// reference: every viewport linked to it takes its zoom (`zoom`), its window
    /// (`wl`) and its plane, position and rotation (`cut`). To make the first viewport
    /// look like the second instead, start from the second.
    pub(crate) fn align_linked_to(&mut self, leader_idx: usize, zoom: bool, wl: bool, cut: bool) {
        self.link_master = Some(leader_idx);
        let count = self.tiling.cell_count();
        let leader_win = if wl {
            self.viewports[leader_idx]
                .window
                .or_else(|| self.viewport_frame(leader_idx).map(|f| self.effective_window(leader_idx, f)))
        } else {
            None
        };
        for other_idx in 0..count {
            if other_idx == leader_idx
                || !self.are_viewports_linked(leader_idx, other_idx)
                || self.viewports[other_idx].selected.is_none()
            {
                continue;
            }
            if let Some(w) = leader_win {
                self.viewports[other_idx].window = Some(w);
            }
            if cut {
                self.align_plane_to(leader_idx, other_idx);
            }
        }
        if zoom && self.link_zoom_same_size {
            self.apply_same_size_zoom_from(leader_idx);
        }
    }

    pub(crate) fn compare_align_linked_viewports(&mut self) {
        let cell_count = self.tiling.cell_count();
        let chosen: Vec<usize> = (0..cell_count)
            .filter(|&i| {
                self.viewports[i].selected.is_some()
                    && self.compare_vp_selected.get(i).copied().unwrap_or(true)
            })
            .collect();
        if chosen.len() < 2 {
            return;
        }
        for (i, vp) in self.viewports.iter_mut().enumerate().take(cell_count) {
            vp.link_group = if chosen.contains(&i) { 1 } else { 0 };
        }
        if !chosen.contains(&self.active_viewport) {
            self.active_viewport = chosen[0];
        }

        self.link_zoom = true;
        self.link_zoom_same_size = true;
        self.link_wl = self.compare_link_wl;
        self.link_cut = true;

        let leader_idx = self.active_viewport;
        if self.viewports[leader_idx].selected.is_none() {
            return;
        }
        self.link_master = Some(leader_idx);
        if self.viewport_volume(leader_idx).is_some() && !self.viewports[leader_idx].mpr_enabled {
            self.viewports[leader_idx].mpr_enabled = true;
        }
        let leader_win = if self.compare_link_wl {
            self.viewports[leader_idx]
                .window
                .or_else(|| self.viewport_frame(leader_idx).map(|f| self.effective_window(leader_idx, f)))
        } else {
            None
        };
        let leader_pan = self.viewports[leader_idx].pan;

        for &other_idx in &chosen {
            if other_idx == leader_idx {
                continue;
            }
            if self.viewports[other_idx].selected.is_none() {
                continue;
            }
            if let Some(w) = leader_win {
                self.viewports[other_idx].window = Some(w);
            }
            self.viewports[other_idx].pan = leader_pan;
            self.viewports[other_idx].rotation = self.viewports[leader_idx].rotation;

            self.align_plane_to(leader_idx, other_idx);
        }

        self.apply_same_size_zoom_from(leader_idx);
        self.message = Some(crate::i18n::l("Compare active: Zoom (= mm), Cut & XYZ planes synchronized", "Comparación activa: Zoom (= mm), Corte y planos XYZ sincronizados").into());
    }

    /// Returns whether `vp_idx` is currently linked in an active comparison/link group.
    pub(crate) fn is_viewport_linked(&self, vp_idx: usize) -> bool {
        let cell_count = self.tiling.cell_count();
        if cell_count <= 1 || self.ortho_mpr_active || !self.any_link_enabled() {
            return false;
        }
        let raw_group = self.viewports.get(vp_idx).map_or(0, |v| v.link_group);
        raw_group > 0 || cell_count == 2
    }

    /// Toggles `vp_idx` in or out of the active comparison link with a single click.
    pub(crate) fn toggle_viewport_compare_link(&mut self, vp_idx: usize) {
        let cell_count = self.tiling.cell_count();
        if cell_count <= 1 || vp_idx >= cell_count || self.viewports[vp_idx].selected.is_none() {
            return;
        }
        let currently_linked = self.is_viewport_linked(vp_idx);
        // Materialize implicit 2-viewport linking into explicit group flags before toggling.
        if cell_count == 2 && self.any_link_enabled() {
            for vp in self.viewports.iter_mut().take(2) {
                if vp.link_group == 0 && vp.selected.is_some() {
                    vp.link_group = 1;
                }
            }
        }
        if currently_linked {
            self.viewports[vp_idx].link_group = 0;
            if let Some(flag) = self.compare_vp_selected.get_mut(vp_idx) {
                *flag = false;
            }
            let remaining: Vec<usize> = (0..cell_count)
                .filter(|&i| self.viewports[i].selected.is_some() && self.viewports[i].link_group > 0)
                .collect();
            if remaining.len() < 2 {
                for vp in self.viewports.iter_mut().take(cell_count) {
                    vp.link_group = 0;
                }
                self.link_zoom = false;
                self.link_wl = false;
                self.link_cut = false;
                self.link_master = None;
                self.message = Some(
                    crate::i18n::l("Comparison unlinked", "Comparación desvinculada").into(),
                );
            } else {
                self.message = Some(
                    crate::i18n::lf(
                        "Viewport {n} unlinked",
                        "Visor {n} desvinculado",
                        &[("n", &(vp_idx + 1))],
                    ),
                );
            }
            return;
        }

        // Link this viewport into group 1.
        self.viewports[vp_idx].link_group = 1;
        // Sync `compare_vp_selected` with current linked viewports.
        let mut linked_now: Vec<usize> = (0..cell_count)
            .filter(|&i| self.viewports[i].selected.is_some() && self.viewports[i].link_group > 0)
            .collect();
        // If only 1 viewport is linked so far and we're not in multi-pick mode, automatically
        // pair it with the active viewport (or the first other loaded viewport) for 1-click compare!
        if linked_now.len() == 1 && !self.compare_pick_mode {
            let partner = if self.active_viewport != vp_idx
                && self.active_viewport < cell_count
                && self.viewports[self.active_viewport].selected.is_some()
            {
                Some(self.active_viewport)
            } else {
                (0..cell_count)
                    .find(|&i| i != vp_idx && self.viewports[i].selected.is_some())
            };
            if let Some(p) = partner {
                self.viewports[p].link_group = 1;
                linked_now.push(p);
            }
        }
        for i in 0..cell_count {
            if let Some(flag) = self.compare_vp_selected.get_mut(i) {
                *flag = self.viewports[i].selected.is_some() && self.viewports[i].link_group > 0;
            }
        }
        if linked_now.len() >= 2 {
            self.compare_align_linked_viewports();
        } else {
            self.link_zoom = true;
            self.link_zoom_same_size = true;
            self.link_cut = true;
            self.message = Some(
                crate::i18n::lf(
                    "Viewport {n} selected — click another viewport to compare",
                    "Visor {n} seleccionado — haz clic en otro visor para comparar",
                    &[("n", &(vp_idx + 1))],
                ),
            );
        }
    }

    /// Links and compares all currently loaded viewports in one click.
    pub(crate) fn compare_all_visible_viewports(&mut self) {
        let cell_count = self.tiling.cell_count();
        for i in 0..cell_count {
            if let Some(flag) = self.compare_vp_selected.get_mut(i) {
                *flag = self.viewports[i].selected.is_some();
            }
        }
        self.compare_pick_mode = false;
        self.compare_align_linked_viewports();
    }

    /// Stops comparison and unlinks all viewports.
    pub(crate) fn stop_compare(&mut self) {
        let cell_count = self.tiling.cell_count();
        self.compare_pick_mode = false;
        for vp in self.viewports.iter_mut().take(cell_count) {
            vp.link_group = 0;
        }
        for flag in self.compare_vp_selected.iter_mut().take(cell_count) {
            *flag = false;
        }
        self.link_zoom = false;
        self.link_wl = false;
        self.link_cut = false;
        self.link_master = None;
        self.message = Some(
            crate::i18n::l("Comparison stopped", "Comparación detenida").into(),
        );
    }

    pub(super) fn assign_series_to_viewport(&mut self, vp_idx: usize, sel: Option<(usize, usize)>) {
        if vp_idx >= self.viewports.len() {
            return;
        }
        if self.viewports[vp_idx].selected == sel {
            return;
        }
        let prev_study = self.viewports[vp_idx].selected.map(|(si, _)| si);
        if self.pending_plane_switch.is_some_and(|ps| ps.vp_idx == vp_idx) {
            self.pending_plane_switch = None;
        }
        self.viewports[vp_idx].reset_series_state(sel);
        self.wl_drag = None;
        self.scroll_drag = None;
        self.rot_drag = None;
        self.drawing.clear();
        self.drawing_lps.clear();
        self.angle_pending = None;
        if let Some((new_study, _)) = sel
            && prev_study != Some(new_study)
        {
            self.tool = Tool::Scroll;
            self.spine_stamp.active = false;
        }

        if let Some((study, series)) = sel {
            if let Some(uid) = self.study_at(study).map(|st| st.uid.clone()) {
                self.record_study_opened(&uid);
            }
            // Queue the middle slice urgently so the series default window is ready immediately.
            if let Some(se) = self.series_at((study, series))
                && let Some(idx) = defaults::reference_index(se.slices.len()) {
                    let s = &se.slices[idx];
                    self.loader.request(Job {
                        key: SliceKey {
                            scan_gen: self.scan_gen,
                            study,
                            series,
                            slice: idx,
                        },
                        path: s.path.clone(),
                        frame: s.frame,
                        urgent: true,
                        distance: 0,
                    });
                }
        }
    }

    /// Sets the multi-series comparison tiling layout and auto-populates newly exposed
    /// viewports with consecutive series from the active study.
    /// Updates the shared 3D Orthogonal MPR crosshair position (LPS mm) and reslices
    /// all visible Axial / Coronal / Sagittal panes to pass through `pt_lps`.
    pub(super) fn set_ortho_crosshair_lps(&mut self, pt_lps: [f64; 3]) {
        self.ortho_crosshair_lps = Some(pt_lps);
        let count = self.tiling.cell_count().min(3);
        for vp_idx in 0..count {
            if !self.viewports[vp_idx].mpr_enabled {
                continue;
            }
            if let Some(mut plane) = self.viewports[vp_idx].mpr_plane.clone() {
                plane.offset_mm = dot3(sub3(pt_lps, plane.center_lps), plane.normal);
                self.viewports[vp_idx].mpr_plane = Some(plane);
                self.sync_slice_index_from_mpr_plane(vp_idx);
            }
        }
    }

    /// Returns `true` when `vp_idx` can switch between Axial, Coronal, and Sagittal views,
    /// either via an assembled `Volume3D` or native sibling series in its `mpr_group`.
    pub(crate) fn can_switch_viewport_planes(&self, vp_idx: usize) -> bool {
        let Some(vp) = self.viewports.get(vp_idx) else {
            return false;
        };
        if vp.mpr_enabled || self.viewport_volume(vp_idx).is_some() {
            return true;
        }
        let Some((st_idx, se_idx)) = vp.selected else {
            return false;
        };
        let Some(study) = self.study_at(st_idx) else {
            return false;
        };
        let Some(se) = study.series.get(se_idx) else {
            return false;
        };
        if se.is_mpr_capable() && !self.volume_errors.contains_key(&(st_idx, se_idx)) {
            return true;
        }
        if let Some(gid) = se.mpr_group_id
            && let Some(group) = study.mpr_groups.get(gid)
        {
            return [group.axial_series, group.coronal_series, group.sagittal_series]
                .into_iter()
                .flatten()
                .any(|idx| idx != se_idx);
        }
        false
    }

    /// Returns `(study_idx, series_idx)` for a native `plane` sibling inside `sel`'s MPR group, if present.
    pub(crate) fn mpr_group_series_for_plane(
        &self,
        sel: (usize, usize),
        plane: crate::dicom_index::DominantPlane,
    ) -> Option<(usize, usize)> {
        let (st_idx, se_idx) = sel;
        let study = self.study_at(st_idx)?;
        let gid = study.series.get(se_idx)?.mpr_group_id?;
        let group = study.mpr_groups.get(gid)?;
        let target_se = match plane {
            crate::dicom_index::DominantPlane::Axial => group.axial_series,
            crate::dicom_index::DominantPlane::Coronal => group.coronal_series,
            crate::dicom_index::DominantPlane::Sagittal => group.sagittal_series,
            crate::dicom_index::DominantPlane::Oblique
            | crate::dicom_index::DominantPlane::Unknown => None,
        }?;
        Some((st_idx, target_se))
    }

    fn nearest_slice_for_lps(series: &crate::dicom_index::Series, lps: [f64; 3]) -> Option<usize> {
        let n = series.normal;
        series
            .slices
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let p = s.position?;
                let d = sub3(p, lps);
                let dist = if let Some(norm) = n {
                    dot3(d, norm).abs()
                } else {
                    dot3(d, d)
                };
                Some((i, dist))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// Switches `vp_idx` to `target_plane`: if the active series's MPR group already contains a
    /// native high-definition series for `target_plane`, switches to that native series at the
    /// matching anatomical position instead of reslicing a lower-resolution axis.
    pub(crate) fn switch_viewport_to_plane(
        &mut self,
        vp_idx: usize,
        target_plane: crate::dicom_index::DominantPlane,
    ) {
        let Some(mut cur_sel) = self.viewports.get(vp_idx).and_then(|v| v.selected) else {
            return;
        };
        self.viewports[vp_idx].pan = Vec2::ZERO;
        // If another linked viewport is already in `target_plane`, snap to its anatomical LPS
        // so returning from Coronal/Sagittal to Axial lands at the active comparison level.
        let linked_target_lps = (0..self.tiling.cell_count())
            .filter(|&i| self.are_viewports_linked(vp_idx, i))
            .find_map(|i| {
                let op = self.effective_mpr_plane(i)?;
                let is_same_axis = match target_plane {
                    crate::dicom_index::DominantPlane::Axial => op.normal[2].abs() > 0.9,
                    crate::dicom_index::DominantPlane::Coronal => op.normal[1].abs() > 0.9,
                    crate::dicom_index::DominantPlane::Sagittal => op.normal[0].abs() > 0.9,
                    _ => false,
                };
                if !is_same_axis {
                    return None;
                }
                let lps = op.slice_center_lps();
                let o_sel = self.viewports[i].selected?;
                if let Some(reg) = self
                    .registrations
                    .get(&(o_sel, cur_sel))
                    .filter(|r| r.is_reliable())
                {
                    Some(reg.transform_point(lps))
                } else {
                    Some(lps)
                }
            });
        let current_lps = linked_target_lps.or_else(|| {
            self.effective_mpr_plane(vp_idx)
                .map(|p| add3(p.center_lps, scale3(p.normal, p.offset_mm)))
        });

        let sib_opt = self.mpr_group_series_for_plane(cur_sel, target_plane);
        if let Some(sib_sel) = sib_opt
            && sib_sel != cur_sel
        {
            let win = self.viewports[vp_idx].window;
            let clut = self.viewports[vp_idx].clut_name.clone();
            let inv = self.viewports[vp_idx].invert;
            let conv = self.viewports[vp_idx].convolution_idx;
            let mpr_enabled = self.viewports[vp_idx].mpr_enabled;

            self.assign_series_to_viewport(vp_idx, Some(sib_sel));
            {
                let vp = &mut self.viewports[vp_idx];
                vp.window = win;
                vp.clut_name = clut;
                vp.invert = inv;
                vp.convolution_idx = conv;
                vp.conv_cached = None;
            }
            if let Some(sib_vol) = self.volumes.get(&sib_sel).cloned() {
                let mut p = MprPlane3D::from_volume_native(&sib_vol);
                if let Some(lps) = current_lps {
                    let proj = dot3(sub3(lps, p.center_lps), p.normal);
                    let half = sib_vol.projected_half_span_mm(p.normal).max(1.0);
                    if proj.abs() <= half + 20.0 {
                        p.offset_mm = proj;
                    }
                }
                self.set_viewport_mpr_plane(vp_idx, p, false);
            } else {
                if let Some(lps) = current_lps
                    && let Some(sib_se) = self.series_at(sib_sel)
                    && let Some(near) = Self::nearest_slice_for_lps(sib_se, lps)
                {
                    self.viewports[vp_idx].slice = near;
                }
                let can_auto = !self.volume_errors.contains_key(&sib_sel)
                    && (mpr_enabled
                        || self.forced_mpr_series.contains(&sib_sel)
                        || self.series_at(sib_sel).is_some_and(|s| s.is_mpr_capable()));
                if can_auto {
                    self.pending_plane_switch = Some(super::PendingPlaneSwitch {
                        vp_idx,
                        key: sib_sel,
                        target_plane,
                        target_lps: current_lps,
                    });
                }
            }
            return;
        }

        // If no native sibling exists for `target_plane` and the current sibling is a thick/partial
        // series (or lacks a volume), switch to the MPR group's primary full volume to reslice.
        if sib_opt.is_none()
            && let Some(study) = self.study_at(cur_sel.0)
            && let Some(gid) = study.series.get(cur_sel.1).and_then(|s| s.mpr_group_id)
            && let Some(group) = study.mpr_groups.get(gid)
        {
            let primary_sel = (cur_sel.0, group.primary_series);
            if primary_sel != cur_sel {
                let cur_weak = !self.volumes.contains_key(&cur_sel)
                    || !study.is_full_volume(cur_sel.1);
                let primary_better = self.volumes.contains_key(&primary_sel)
                    || study.is_full_volume(primary_sel.1);
                if cur_weak && primary_better {
                    let win = self.viewports[vp_idx].window;
                    let clut = self.viewports[vp_idx].clut_name.clone();
                    let inv = self.viewports[vp_idx].invert;
                    let conv = self.viewports[vp_idx].convolution_idx;
                    self.assign_series_to_viewport(vp_idx, Some(primary_sel));
                    let vp = &mut self.viewports[vp_idx];
                    vp.window = win;
                    vp.clut_name = clut;
                    vp.invert = inv;
                    vp.convolution_idx = conv;
                    vp.conv_cached = None;
                    cur_sel = primary_sel;
                }
            }
        }

        if let Some(vol) = self.viewport_volume(vp_idx).cloned() {
            let mut plane = match target_plane {
                crate::dicom_index::DominantPlane::Axial => MprPlane3D::axial(vol.center_lps),
                crate::dicom_index::DominantPlane::Coronal => MprPlane3D::coronal(vol.center_lps),
                crate::dicom_index::DominantPlane::Sagittal => MprPlane3D::sagittal(vol.center_lps),
                crate::dicom_index::DominantPlane::Oblique
                | crate::dicom_index::DominantPlane::Unknown => MprPlane3D::from_volume_native(&vol),
            };
            if let Some(lps) = current_lps {
                let proj = dot3(sub3(lps, plane.center_lps), plane.normal);
                let half = vol.projected_half_span_mm(plane.normal).max(1.0);
                if proj.abs() <= half + 20.0 {
                    plane.offset_mm = proj;
                }
            }
            self.set_viewport_mpr_plane(vp_idx, plane, false);
        } else {
            let forced = self.forced_mpr_series.contains(&cur_sel);
            if !self.volume_errors.contains_key(&cur_sel)
                && (forced || self.series_at(cur_sel).is_some_and(|s| s.is_mpr_capable()))
            {
                self.pending_plane_switch = Some(super::PendingPlaneSwitch {
                    vp_idx,
                    key: cur_sel,
                    target_plane,
                    target_lps: current_lps,
                });
                let es = self.lang == crate::i18n::Lang::Es;
                let pname = match (target_plane, es) {
                    (crate::dicom_index::DominantPlane::Axial, _) => "Axial",
                    (crate::dicom_index::DominantPlane::Coronal, _) => "Coronal",
                    (crate::dicom_index::DominantPlane::Sagittal, true) => "Sagital",
                    (crate::dicom_index::DominantPlane::Sagittal, false) => "Sagittal",
                    _ => "MPR",
                };
                self.message = Some(crate::i18n::lf("Loading 3D volume for {pname} view…", "Cargando volumen 3D para vista {pname}…", &[("pname", &pname)]));
            } else if self.volume_errors.contains_key(&cur_sel) && !forced {
                self.pending_force_mpr = Some(super::PendingForceMpr {
                    vp_idx,
                    key: cur_sel,
                    ortho: false,
                });
            }
        }
    }

    /// Toggles the classic Horos 3-pane Orthogonal MPR layout (`Axial | Coronal | Sagittal`)
    /// for the active viewport's 3D volume.
    pub(crate) fn toggle_orthogonal_mpr(&mut self) {
        if self.ortho_mpr_active {
            self.ortho_mpr_active = false;
            self.ortho_crosshair_lps = None;
            self.crosshair_drag = None;
            let restore = self.ortho_saved_tiling.take().unwrap_or_default();
            self.set_tiling(restore);
            if let Some(vp) = self.viewports.get_mut(self.active_viewport) {
                vp.mpr_enabled = false;
                vp.mpr_plane = None;
                vp.mpr_cached = None;
            }
            return;
        }

        let src_idx = self.active_viewport;
        let Some(sel) = self.viewports[src_idx].selected else {
            return;
        };
        let Some(vol) = self.volumes.get(&sel).cloned() else {
            return;
        };

        self.ortho_saved_tiling = Some(self.tiling);
        let win = self.viewports[src_idx].window;
        let clut = self.viewports[src_idx].clut_name.clone();
        let inv = self.viewports[src_idx].invert;
        let conv = self.viewports[src_idx].convolution_idx;

        self.set_tiling(ViewportTiling::new(1, 3));
        self.ortho_mpr_active = true;
        let center = vol.center_lps;
        self.ortho_crosshair_lps = Some(center);

        let planes = [
            (
                crate::dicom_index::DominantPlane::Axial,
                MprPlane3D::axial(center),
            ),
            (
                crate::dicom_index::DominantPlane::Coronal,
                MprPlane3D::coronal(center),
            ),
            (
                crate::dicom_index::DominantPlane::Sagittal,
                MprPlane3D::sagittal(center),
            ),
        ];
        for (vp_idx, (anat, fallback_plane)) in planes.into_iter().enumerate() {
            let native_sel = self
                .mpr_group_series_for_plane(sel, anat)
                .filter(|&s| self.volumes.contains_key(&s));
            let pane_sel = native_sel.unwrap_or(sel);
            let pane_plane = if native_sel.is_some() {
                if let Some(native_vol) = self.volumes.get(&pane_sel) {
                    let mut p = MprPlane3D::from_volume_native(native_vol);
                    p.offset_mm = dot3(sub3(center, p.center_lps), p.normal);
                    p
                } else {
                    fallback_plane
                }
            } else {
                fallback_plane
            };
            self.assign_series_to_viewport(vp_idx, Some(pane_sel));
            let vp = &mut self.viewports[vp_idx];
            vp.window = win;
            vp.clut_name = clut.clone();
            vp.invert = inv;
            vp.convolution_idx = conv;
            vp.conv_cached = None;
            vp.mpr_enabled = true;
            vp.mpr_plane = Some(pane_plane);
            self.sync_slice_index_from_mpr_plane(vp_idx);
        }
        self.active_viewport = 0;
    }

    pub(crate) fn set_tiling(&mut self, tiling: ViewportTiling) {
        let prev_count = self.tiling.cell_count();
        self.tiling = tiling;
        self.maximized_viewport = None;
        let count = tiling.cell_count();
        if self.active_viewport >= count {
            self.active_viewport = 0;
        }
        // Unload any viewports closed by shrinking the layout (double-click maximize does not
        // call set_tiling, so zooming a single viewport in and back out keeps memory intact).
        for vp in self.viewports.iter_mut().skip(count) {
            vp.reset_series_state(None);
            vp.link_group = 0;
        }
        if count < prev_count {
            if self.link_master.is_some_and(|m| m >= count) {
                self.link_master = None;
            }
            self.prune_unreferenced_memory();
        }
        self.populate_unassigned_viewports();
    }

    pub(super) fn populate_unassigned_viewports(&mut self) {
        let Some(index) = &self.index else {
            return;
        };
        if index.studies.is_empty() {
            return;
        }
        let base_sel = self
            .viewports[self.active_viewport]
            .selected
            .or_else(|| (!index.studies[0].series.is_empty()).then_some((0, 0)));
        let Some((study_idx, start_series)) = base_sel else {
            return;
        };
        let series_len = index.studies[study_idx].series.len();
        if series_len == 0 {
            return;
        }

        let cell_count = self.tiling.cell_count();
        let mut to_assign = Vec::new();
        for (vp_idx, vp) in self.viewports.iter().enumerate().take(cell_count) {
            if vp.selected.is_none() {
                let candidate = start_series + vp_idx;
                if candidate < series_len {
                    to_assign.push((vp_idx, (study_idx, candidate)));
                }
            }
        }
        for (vp_idx, sel) in to_assign {
            self.assign_series_to_viewport(vp_idx, Some(sel));
        }
    }

    pub(crate) fn set_viewport_slice(&mut self, vp_idx: usize, idx: isize, synchronize_others: bool) {
        let n = self.viewport_slice_count(vp_idx);
        if n == 0 {
            return;
        }
        let prev_slice = self.viewports[vp_idx].slice;
        let new_slice = idx.clamp(0, n as isize - 1) as usize;
        if new_slice == prev_slice && !synchronize_others {
            return;
        }
        self.viewports[vp_idx].slice = new_slice;
        let mut delta_mm = 0.0;
        if self.viewports[vp_idx].mpr_enabled
            && let (Some(vol), Some(mut plane)) = (
                self.viewport_volume(vp_idx).cloned(),
                self.viewports[vp_idx].mpr_plane.clone(),
            ) {
                let vol_normal = MprPlane3D::from_volume_native(&vol).normal;
                let d = dot3(plane.normal, vol_normal);
                let frac = if n > 1 {
                    new_slice as f64 / (n - 1) as f64
                } else {
                    0.5
                };
                let new_offset = if d.abs() > 0.99 && vol.depth > 1 {
                    let vox_z = frac * (vol.depth - 1) as f64;
                    let lps = vol.voxel_to_lps([
                        (vol.width.saturating_sub(1)) as f64 * 0.5,
                        (vol.height.saturating_sub(1)) as f64 * 0.5,
                        vox_z,
                    ]);
                    dot3(sub3(lps, plane.center_lps), plane.normal)
                } else {
                    let (lo, hi) = vol.content_span_mm(plane.normal);
                    let t = if d < 0.0 { 1.0 - frac } else { frac };
                    lo + t * (hi - lo)
                };
                let delta_off = new_offset - plane.offset_mm;
                delta_mm = delta_off;
                plane.offset_mm = new_offset;
                let normal = plane.normal;
                self.viewports[vp_idx].mpr_plane = Some(plane);
                if self.ortho_mpr_active && vp_idx < 3
                    && let Some(cur_pt) = self.ortho_crosshair_lps {
                        self.ortho_crosshair_lps = Some(add3(cur_pt, scale3(normal, delta_off)));
                    }
            }
        if vp_idx == self.active_viewport {
            let keep_cross_slice = matches!(self.tool, Tool::Length | Tool::OpenPolygon)
                && !self.drawing_lps.is_empty();
            if !keep_cross_slice {
                self.drawing.clear();
                self.drawing_lps.clear();
            }
            self.angle_pending = None;
        }

        if synchronize_others && self.solo_adjust && self.link_cut && !self.ortho_mpr_active {
            self.pending_relock = Some(vp_idx);
        }
        if synchronize_others
            && !self.solo_adjust
            && self.link_cut
            && self.sync_mode != SliceSynchronization::Off
            && !self.ortho_mpr_active
        {
            self.synchronize_mpr_followers_with_delta(vp_idx, delta_mm);
            self.synchronize_from_leader(vp_idx, prev_slice, new_slice);
        }
    }

    pub(crate) fn step_viewport_slice(&mut self, vp_idx: usize, delta: isize) {
        if self.key_images_only && !self.series_key_image_indices(vp_idx).is_empty() {
            self.step_key_image(vp_idx, delta);
            return;
        }
        let cur = self.viewports[vp_idx].slice as isize;
        self.set_viewport_slice(vp_idx, cur + delta, true);
    }

    pub(crate) fn all_series_pairs(&self) -> Vec<(usize, usize)> {
        let Some(index) = &self.index else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (si, st) in index.studies.iter().enumerate() {
            for ri in 0..st.series.len() {
                out.push((si, ri));
            }
        }
        out
    }

    pub(crate) fn step_active_series(&mut self, delta: isize) {
        let pairs = self.all_series_pairs();
        if pairs.is_empty() {
            return;
        }
        let vp = self.active_viewport;
        let cur_sel = self.viewports[vp].selected;
        let cur_pos = cur_sel
            .and_then(|sel| pairs.iter().position(|&p| p == sel))
            .unwrap_or(0) as isize;
        let next_pos = (cur_pos + delta).clamp(0, pairs.len() as isize - 1) as usize;
        self.assign_series_to_viewport(vp, Some(pairs[next_pos]));
    }

    /// Synchronizes all other visible viewports to the leader viewport `leader_idx`
    /// using IsiX's `SliceSynchronizer` rules.
    pub(super) fn synchronize_from_leader(
        &mut self,
        leader_idx: usize,
        leader_prev_slice: usize,
        leader_new_slice: usize,
    ) {
        let mode = self.sync_mode;
        if !self.link_cut || mode == SliceSynchronization::Off {
            return;
        }
        let cell_count = self.tiling.cell_count();
        if cell_count <= 1 {
            return;
        }

        // Gather leader geometry from the index so synchronization works even before
        // adjacent frames finish decoding.
        let leader_info: Option<LeaderSyncInfo> = self.viewport_series(leader_idx).and_then(|se| {
            let sel = self.viewports[leader_idx].selected?;
            let prev_ref = se.slices.get(leader_prev_slice)?;
            let new_ref = se.slices.get(leader_new_slice)?;
            let orient = new_ref.orientation.map(|v| v as f32);
            let prev_sync = Self::sync_slice_from_ref(prev_ref);
            let new_sync = Self::sync_slice_from_ref(new_ref);
            let center_3d = if new_ref.is_3d_plane {
                let sp = new_ref.spacing.unwrap_or((1.0, 1.0));
                let origin = new_ref.position.unwrap_or([0.0; 3]).map(|v| v as f32);
                Some(ImagePlaneCoordinates::slice_center_patient(
                    se.columns as isize,
                    se.rows as isize,
                    origin,
                    &orient,
                    sp.1,
                    sp.0,
                ))
            } else {
                None
            };
            Some((
                sel,
                orient,
                prev_sync,
                new_sync,
                center_3d,
                se.frame_of_reference_uid.clone(),
            ))
        });
        let Some((leader_sel, leader_orient, leader_prev_sync, leader_new_sync, leader_center_3d, leader_for)) =
            leader_info
        else {
            return;
        };

        // In IsiX, Relative mode passes `before` as `targetCurrentSlice` and `after` as `sourceSlice`.
        let mut updates: Vec<(usize, usize)> = Vec::new();
        for other_idx in 0..cell_count {
            if !self.are_viewports_linked(leader_idx, other_idx) {
                continue;
            }
            let Some(other_sel) = self.viewports[other_idx].selected else {
                continue;
            };
            if other_sel == leader_sel {
                // Same series open in two viewports (e.g. different window/CLUT): keep slices in lockstep.
                updates.push((other_idx, leader_new_slice));
                continue;
            }
            // If 3D MPR is active on `other_idx` (or 3D registration exists), `synchronize_mpr_followers` already updated its plane or 2D slice.
            if (self.registrations.contains_key(&(leader_sel, other_sel))
                || self.viewports[other_idx].mpr_enabled)
                && (self.viewports[other_idx].mpr_enabled || self.volumes.contains_key(&other_sel))
            {
                continue;
            }
            let Some(other_se) = self.series_at(other_sel) else {
                continue;
            };
            if other_se.slices.is_empty() {
                continue;
            }
            let other_cur_idx = self.viewports[other_idx]
                .slice
                .min(other_se.slices.len() - 1);
            let other_cur_ref = &other_se.slices[other_cur_idx];
            let other_orient = other_cur_ref.orientation.map(|v| v as f32);
            let target_slices: Vec<SynchronizableSlice> = other_se
                .slices
                .iter()
                .map(Self::sync_slice_from_ref)
                .collect();
            let same_for = match (&leader_for, &other_se.frame_of_reference_uid) {
                (Some(a), Some(b)) => a == b,
                // If FrameOfReferenceUID was omitted by the scanner, treat series within the same study as sharing FOR.
                (None, None) => leader_sel.0 == other_sel.0,
                _ => false,
            };

            // When comparing two different studies before 3D volume registration finishes,
            // align by normalized physical stack progress rather than raw slice index.
            if !same_for && mode == SliceSynchronization::Absolute {
                let leader_len = self
                    .series_at(leader_sel)
                    .map_or(1, |s| s.slices.len())
                    .max(1);
                let frac = if leader_len > 1 {
                    leader_new_slice as f64 / (leader_len - 1) as f64
                } else {
                    0.5
                };
                let mapped =
                    (frac * (other_se.slices.len().saturating_sub(1)) as f64).round() as usize;
                updates.push((other_idx, mapped));
                continue;
            }

            let target_current_for_sync = if mode == SliceSynchronization::Relative {
                leader_prev_sync
            } else {
                target_slices[other_cur_idx]
            };

            let target = SliceSynchronizer::synchronize(
                mode,
                leader_new_sync,
                &leader_orient,
                leader_new_slice,
                false,
                leader_center_3d,
                target_current_for_sync,
                &other_orient,
                &target_slices,
                other_cur_idx,
                false,
                same_for,
            );

            match target {
                SynchronizationTarget::None => {}
                SynchronizationTarget::SliceIndex(idx) => {
                    updates.push((other_idx, idx));
                }
                SynchronizationTarget::PatientPoint(pt) => {
                    let planes: Vec<SlicePlaneParams> = other_se
                        .slices
                        .iter()
                        .map(|s| {
                            let sp = s.spacing.unwrap_or((1.0, 1.0));
                            SlicePlaneParams {
                                origin: s.position.unwrap_or([0.0; 3]).map(|v| v as f32),
                                orientation: s.orientation.map(|v| v as f32),
                                spacing_x: sp.1,
                                spacing_y: sp.0,
                            }
                        })
                        .collect();
                    if let Some((best_idx, _)) = ImagePlaneCoordinates::nearest_slice(&planes, pt) {
                        updates.push((other_idx, best_idx));
                    }
                }
            }
        }

        for (other_idx, new_idx) in updates {
            self.viewports[other_idx].slice = new_idx;
        }
    }

    pub(super) fn sync_slice_from_ref(s: &SliceRef) -> SynchronizableSlice {
        SynchronizableSlice {
            is_3d_plane: s.is_3d_plane,
            slice_location: s.slice_location.unwrap_or(0.0),
            origin_z: s.position.map_or(0.0, |p| p[2]),
        }
    }

}
