//! 3D viewport camera navigation, picking, and snapped axis-gizmo dragging.
use super::EditorApp;
use crate::picking3d::{
    GizmoDrag, GizmoMode, axis_line_parameter, axis_plane_angle, gizmo_handle_length, pick_body3d,
    pick_gizmo_axis, screen_ray,
};
use crate::ui::{UiAction, quat_to_euler_deg};
use luxury_runtime::{CameraView3D, Quat, Vec3, World3D};

impl EditorApp {
    pub(super) fn active_viewport_view(
        &self,
        world: &World3D,
        width: u32,
        height: u32,
    ) -> Option<CameraView3D> {
        let aspect = if width > 0 && height > 0 {
            width as f32 / height as f32
        } else {
            16.0 / 9.0
        };
        self.editor_cam
            .as_ref()
            .and_then(|c| c.view(aspect))
            .or_else(|| world.camera_view())
    }

    pub(super) fn handle_viewport_mouse_press(&mut self) {
        if self.play_3d.is_some() || self.play_runner.is_some() {
            return;
        }
        let (Some((px, py)), Some(window), Some(world)) = (
            self.pointer_pos,
            self.window.as_ref(),
            self.world_3d.as_ref(),
        ) else {
            return;
        };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let Some(view) = self.active_viewport_view(world, size.width, size.height) else {
            return;
        };
        let Some((origin, dir)) = screen_ray(px, py, size.width, size.height, &view) else {
            return;
        };
        if self.ui.gizmo_mode != GizmoMode::Select
            && let Some(sel_id) = self.ui.selected_body3d
            && let Some(body) = world.body(sel_id)
        {
            let center = Vec3::from_array(body.aabb.center());
            let len = gizmo_handle_length(&body);
            if let Some(axis) = pick_gizmo_axis(origin, dir, center, len)
                && let Some(grab_t) = axis_line_parameter(center, axis, origin, dir)
            {
                let grab_angle = axis_plane_angle(center, axis, origin, dir).unwrap_or(0.0);
                let rot = body.rotation.to_array();
                self.gizmo_drag = Some(GizmoDrag {
                    body_id: sel_id,
                    mode: self.ui.gizmo_mode,
                    axis,
                    grab_t,
                    grab_angle,
                    start_center: center.to_array(),
                    current_center: center.to_array(),
                    start_rotation: rot,
                    current_rotation: rot,
                    start_scale: body.scale,
                    current_scale: body.scale,
                });
                window.request_redraw();
                return;
            }
        }
        if let Some(hit_id) = pick_body3d(world, px, py, size.width, size.height, &view)
            && let Ok(gw) = self.gateway.lock()
        {
            self.ui.load_body3d(&gw, hit_id);
            window.request_redraw();
        }
    }

    pub(super) fn handle_viewport_pointer_move(&mut self, px: f32, py: f32) {
        let delta = self.pointer_pos.map(|(ox, oy)| (px - ox, py - oy));
        self.pointer_pos = Some((px, py));
        if self.play_3d.is_none()
            && self.play_runner.is_none()
            && let (Some((dx, dy)), Some(cam), Some(window)) =
                (delta, self.editor_cam.as_mut(), self.window.as_ref())
        {
            if cam.rmb_held {
                cam.look(dx, dy);
                window.request_redraw();
                return;
            }
            if cam.mmb_held {
                if cam.shift_held {
                    cam.pan(dx, dy);
                } else {
                    cam.orbit(dx, dy);
                }
                window.request_redraw();
                return;
            }
            if cam.alt_lmb_held {
                cam.orbit(dx, dy);
                window.request_redraw();
                return;
            }
        }
        let (Some(window), Some(world)) = (self.window.as_ref(), self.world_3d.as_ref()) else {
            return;
        };
        let size = window.inner_size();
        let Some(view) = self.active_viewport_view(world, size.width, size.height) else {
            return;
        };
        let Some((origin, dir)) = screen_ray(px, py, size.width, size.height, &view) else {
            return;
        };
        let Some(drag) = self.gizmo_drag.as_mut() else {
            return;
        };
        let Some(window) = self.window.as_ref() else {
            return;
        };
        let start = Vec3::from_array(drag.start_center);
        match drag.mode {
            GizmoMode::Select => {}
            GizmoMode::Translate => {
                if let Some(t) = axis_line_parameter(start, drag.axis, origin, dir) {
                    let delta = t - drag.grab_t;
                    let idx = drag.axis.index();
                    let mut updated = drag.start_center;
                    updated[idx] =
                        (drag.start_center[idx] + delta).clamp(-1_000_000.0, 1_000_000.0);
                    updated = self.ui.snap.snap_translation(updated);
                    drag.current_center = updated;
                    self.ui.translation_buffer = updated.map(|v| format!("{v:.3}"));
                    window.request_redraw();
                }
            }
            GizmoMode::Rotate => {
                if let Some(angle) = axis_plane_angle(start, drag.axis, origin, dir) {
                    let delta = self.ui.snap.snap_angle_rad(angle - drag.grab_angle);
                    let base = Quat::from_array(drag.start_rotation).normalize();
                    let inc = Quat::from_axis_angle(drag.axis.unit(), delta);
                    let updated = (inc * base).normalize().to_array();
                    drag.current_rotation = updated;
                    self.ui.rotation_deg_buffer =
                        quat_to_euler_deg(updated).map(|v| format!("{v:.1}"));
                    window.request_redraw();
                }
            }
            GizmoMode::Scale => {
                if let Some(t) = axis_line_parameter(start, drag.axis, origin, dir) {
                    let delta = t - drag.grab_t;
                    let idx = drag.axis.index();
                    let mut updated = drag.start_scale;
                    updated[idx] = (drag.start_scale[idx] + delta).clamp(0.05, 100.0);
                    updated = self.ui.snap.snap_scale(updated);
                    drag.current_scale = updated;
                    self.ui.scale_buffer = updated.map(|v| format!("{v:.3}"));
                    window.request_redraw();
                }
            }
        }
    }

    pub(super) fn handle_viewport_mouse_release(&mut self) {
        let Some(drag) = self.gizmo_drag.take() else {
            return;
        };
        let mut center = None;
        let mut rotation_xyzw = None;
        let mut scale = None;
        match drag.mode {
            GizmoMode::Translate if drag.current_center != drag.start_center => {
                center = Some(drag.current_center);
            }
            GizmoMode::Rotate if drag.current_rotation != drag.start_rotation => {
                rotation_xyzw = Some(drag.current_rotation);
            }
            GizmoMode::Scale if drag.current_scale != drag.start_scale => {
                scale = Some(drag.current_scale);
            }
            _ => {}
        }
        if center.is_some() || rotation_xyzw.is_some() || scale.is_some() {
            let key = self.ui.next_key_id();
            self.handle_actions(&[(
                key,
                UiAction::SetBody3D {
                    body_id: drag.body_id,
                    name: None,
                    center,
                    half_extents: None,
                    dynamic: None,
                    rotation_xyzw,
                    scale,
                    shape: None,
                },
            )]);
        }
        if let Some(window) = self.window.as_ref() {
            window.request_redraw();
        }
    }
}
