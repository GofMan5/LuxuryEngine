//! Layout-independent movement keys sampled on the event thread. No OS polling.
use crate::settings::{BindKey, KeyBindings};
use luxury_runtime::{Move3D, MoveInput};
use winit::keyboard::{Key, PhysicalKey};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovementAction {
    Left,
    Right,
    Up,
    Down,
    /// Held modifier; scales the controller speed by the authored multiplier.
    Sprint,
}

/// Physical key state mapped through player bindings, with secondary arrow-key
/// navigation when not rebound to another action.
pub fn action_for_key_with(
    bindings: &KeyBindings,
    physical: PhysicalKey,
    logical: &Key,
) -> Option<MovementAction> {
    if bindings.left.matches(physical, logical) {
        return Some(MovementAction::Left);
    }
    if bindings.right.matches(physical, logical) {
        return Some(MovementAction::Right);
    }
    if bindings.up.matches(physical, logical) {
        return Some(MovementAction::Up);
    }
    if bindings.down.matches(physical, logical) {
        return Some(MovementAction::Down);
    }
    if bindings.sprint.matches(physical, logical) {
        return Some(MovementAction::Sprint);
    }
    // Secondary arrow keys keep working unless explicitly assigned elsewhere.
    if let Some(pressed) = BindKey::from_winit(physical, logical)
        && !bindings.contains(pressed)
    {
        return match pressed {
            BindKey::ArrowLeft => Some(MovementAction::Left),
            BindKey::ArrowRight => Some(MovementAction::Right),
            BindKey::ArrowUp => Some(MovementAction::Up),
            BindKey::ArrowDown => Some(MovementAction::Down),
            _ => None,
        };
    }
    None
}

/// Default-bindings movement helper preserved for existing call sites and tests.
pub fn action_for_key(physical: PhysicalKey, logical: &Key) -> Option<MovementAction> {
    action_for_key_with(&KeyBindings::default(), physical, logical)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlAction {
    Pause,
    Restart,
    Mute,
}

/// One-shot session controls mapped through player bindings.
pub fn control_for_key_with(
    bindings: &KeyBindings,
    physical: PhysicalKey,
    logical: &Key,
) -> Option<ControlAction> {
    if bindings.pause.matches(physical, logical) {
        Some(ControlAction::Pause)
    } else if bindings.restart.matches(physical, logical) {
        Some(ControlAction::Restart)
    } else if bindings.mute.matches(physical, logical) {
        Some(ControlAction::Mute)
    } else {
        None
    }
}

pub fn control_for_key(physical: PhysicalKey, logical: &Key) -> Option<ControlAction> {
    control_for_key_with(&KeyBindings::default(), physical, logical)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MovementKeys {
    left: bool,
    right: bool,
    up: bool,
    down: bool,
    sprint: bool,
    jump_pending: bool,
    interact_pending: bool,
}

impl MovementKeys {
    /// Returns `true` when the stored state changed, so callers can skip unchanged updates.
    pub fn set(&mut self, action: MovementAction, pressed: bool) -> bool {
        let slot = match action {
            MovementAction::Left => &mut self.left,
            MovementAction::Right => &mut self.right,
            MovementAction::Up => &mut self.up,
            MovementAction::Down => &mut self.down,
            MovementAction::Sprint => &mut self.sprint,
        };
        let changed = *slot != pressed;
        *slot = pressed;
        changed
    }

    pub fn input(self) -> MoveInput {
        MoveInput::from_digital_sprint(self.left, self.right, self.up, self.down, self.sprint)
    }

    /// Accept only a fresh press. Synthetic focus-recovery events do not jump.
    pub fn record_jump_key_with(
        &mut self,
        bindings: &KeyBindings,
        physical: PhysicalKey,
        logical: &Key,
        pressed: bool,
        repeat: bool,
        synthetic: bool,
    ) {
        let is_jump = bindings.jump.matches(physical, logical);
        self.jump_pending |= pressed && !repeat && !synthetic && is_jump;
    }

    pub fn record_jump_key(
        &mut self,
        physical: PhysicalKey,
        logical: &Key,
        pressed: bool,
        repeat: bool,
        synthetic: bool,
    ) {
        self.record_jump_key_with(
            &KeyBindings::default(),
            physical,
            logical,
            pressed,
            repeat,
            synthetic,
        );
    }

    /// Record a fresh `[E]` interact press (excludes repeats and focus-recovery events).
    pub fn record_interact_key(
        &mut self,
        physical: PhysicalKey,
        logical: &Key,
        pressed: bool,
        repeat: bool,
        synthetic: bool,
    ) {
        let is_e = matches!(physical, PhysicalKey::Code(winit::keyboard::KeyCode::KeyE))
            || matches!(logical, Key::Character(c) if c.eq_ignore_ascii_case("e"));
        self.interact_pending |= pressed && !repeat && !synthetic && is_e;
    }

    /// Convert held input to world-axis controls and deliver any Space/E edges
    /// once. The default authored camera looks toward -Z, so W means -Z.
    pub fn input_3d(&mut self) -> Move3D {
        Move3D {
            left: self.left,
            right: self.right,
            forward: self.down,
            back: self.up,
            sprint: self.sprint,
            jump: std::mem::take(&mut self.jump_pending),
            interact: std::mem::take(&mut self.interact_pending),
            move_xz_milli: [0, 0],
        }
    }

    /// Convert held WASD/Sprint input into horizontal world-space XZ motion aligned
    /// with `camera_forward` (W walks toward the camera's XZ forward; D walks right).
    pub fn input_3d_relative(&mut self, camera_forward: [f32; 3]) -> Move3D {
        let local_x = f32::from(self.right) - f32::from(self.left);
        let local_fwd = f32::from(self.up) - f32::from(self.down);
        let fx = camera_forward[0];
        let fz = camera_forward[2];
        let f_len_sq = fx * fx + fz * fz;
        let (fwd_x, fwd_z) = if f_len_sq.is_finite() && f_len_sq > 1e-6 {
            let inv = f_len_sq.sqrt().recip();
            (fx * inv, fz * inv)
        } else {
            (0.0, -1.0)
        };
        // Right-handed +Y up: forward × up = (fx, 0, fz) × (0, 1, 0) = (-fz, 0, fx).
        let (right_x, right_z) = (-fwd_z, fwd_x);
        let world_x = right_x * local_x + fwd_x * local_fwd;
        let world_z = right_z * local_x + fwd_z * local_fwd;
        Move3D::with_world_dir(
            [world_x, world_z],
            self.sprint,
            std::mem::take(&mut self.jump_pending),
            std::mem::take(&mut self.interact_pending),
        )
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::{KeyCode, NamedKey};

    fn key(code: KeyCode) -> PhysicalKey {
        PhysicalKey::Code(code)
    }

    #[test]
    fn physical_keys_cover_wasd_and_arrows_without_layout_dependence() {
        for (code, action) in [
            (KeyCode::KeyA, MovementAction::Left),
            (KeyCode::KeyD, MovementAction::Right),
            (KeyCode::KeyW, MovementAction::Up),
            (KeyCode::KeyS, MovementAction::Down),
            (KeyCode::ArrowLeft, MovementAction::Left),
            (KeyCode::ArrowRight, MovementAction::Right),
            (KeyCode::ArrowUp, MovementAction::Up),
            (KeyCode::ArrowDown, MovementAction::Down),
        ] {
            assert_eq!(
                action_for_key(key(code), &Key::Named(NamedKey::F1)),
                Some(action)
            );
        }
        for code in [KeyCode::KeyQ, KeyCode::Space, KeyCode::Escape] {
            assert_eq!(action_for_key(key(code), &Key::Named(NamedKey::F1)), None);
        }
    }

    #[test]
    fn pause_and_restart_are_one_shot_physical_controls() {
        assert_eq!(
            control_for_key(key(KeyCode::KeyP), &Key::Named(NamedKey::F1)),
            Some(ControlAction::Pause)
        );
        assert_eq!(
            control_for_key(key(KeyCode::KeyR), &Key::Named(NamedKey::F1)),
            Some(ControlAction::Restart)
        );
        assert_eq!(
            control_for_key(key(KeyCode::KeyM), &Key::Named(NamedKey::F1)),
            Some(ControlAction::Mute)
        );
        assert_eq!(
            control_for_key(key(KeyCode::KeyW), &Key::Named(NamedKey::F1)),
            None
        );
        assert_eq!(
            control_for_key(
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                &Key::Character("R".into())
            ),
            Some(ControlAction::Restart)
        );
        assert_eq!(
            control_for_key(
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                &Key::Character("x".into())
            ),
            None
        );
    }

    #[test]
    fn input_3d_uses_negative_z_for_w_and_space_is_an_edge() {
        let mut keys = MovementKeys::default();
        keys.set(MovementAction::Up, true);
        keys.set(MovementAction::Right, true);
        let space = key(KeyCode::Space);
        let logical = Key::Named(NamedKey::Space);
        keys.record_jump_key(space, &logical, true, true, false);
        keys.record_jump_key(space, &logical, true, false, true);
        keys.record_jump_key(space, &logical, false, false, false);
        assert!(!keys.input_3d().jump);
        keys.record_jump_key(space, &logical, true, false, false);
        assert_eq!(
            keys.input_3d(),
            Move3D {
                right: true,
                back: true,
                jump: true,
                ..Move3D::default()
            }
        );
        assert!(!keys.input_3d().jump);
        keys.record_jump_key(space, &logical, true, false, false);
        keys.clear();
        assert_eq!(keys.input_3d(), Move3D::default());
    }

    #[test]
    fn logical_fallback_and_opposite_directions() {
        assert_eq!(
            action_for_key(
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                &Key::Character("A".into())
            ),
            Some(MovementAction::Left)
        );
        assert_eq!(
            action_for_key(
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                &Key::Named(NamedKey::ArrowDown)
            ),
            Some(MovementAction::Down)
        );
        assert_eq!(
            action_for_key(
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                &Key::Character("q".into())
            ),
            None
        );

        let mut keys = MovementKeys::default();
        assert!(keys.set(MovementAction::Right, true));
        assert!(!keys.set(MovementAction::Right, true));
        assert_eq!(keys.input().axis, [1.0, 0.0]);
        assert!(keys.set(MovementAction::Left, true));
        assert_eq!(keys.input(), MoveInput::ZERO);
        keys.clear();
        assert!(keys.set(MovementAction::Right, true));
        assert!(keys.set(MovementAction::Up, true));
        let diagonal = keys.input().axis;
        assert!((diagonal[0] * diagonal[0] + diagonal[1] * diagonal[1] - 1.0).abs() < 1e-6);
        keys.clear();
        assert_eq!(keys.input(), MoveInput::ZERO);
    }

    /// M5: sprint is bound to both physical Shift keys and the logical Shift
    /// fallback, and losing window focus releases every held action — the
    /// modifier included — so nothing stays "stuck" when the player alt-tabs.
    #[test]
    fn sprint_is_bound_and_focus_loss_releases_all_held_actions() {
        for code in [KeyCode::ShiftLeft, KeyCode::ShiftRight] {
            assert_eq!(
                action_for_key(
                    PhysicalKey::Code(code),
                    &Key::Unidentified(winit::keyboard::NativeKey::Unidentified)
                ),
                Some(MovementAction::Sprint),
                "{code:?} must be sprint"
            );
        }
        assert_eq!(
            action_for_key(
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                &Key::Named(NamedKey::Shift)
            ),
            Some(MovementAction::Sprint)
        );

        let mut keys = MovementKeys::default();
        keys.set(MovementAction::Right, true);
        keys.set(MovementAction::Sprint, true);
        let held = keys.input();
        assert_eq!(held.axis, [1.0, 0.0]);
        assert!(
            held.sprint,
            "the modifier is held while the window has focus"
        );

        // The window lost focus: the player is no longer holding anything.
        keys.clear();
        assert_eq!(
            keys.input(),
            MoveInput::ZERO,
            "focus loss must release movement and sprint together"
        );
        // Re-pressing after refocus reports a change again.
        assert!(keys.set(MovementAction::Sprint, true));
        assert!(keys.input().sprint);
    }

    #[test]
    fn custom_bindings_remap_movement_jump_and_controls() {
        use crate::settings::BindAction;
        let mut bindings = KeyBindings::default();
        bindings.set(BindAction::Left, BindKey::KeyJ).unwrap();
        bindings.set(BindAction::Jump, BindKey::KeyK).unwrap();
        bindings.set(BindAction::Pause, BindKey::Tab).unwrap();
        let unid = Key::Unidentified(winit::keyboard::NativeKey::Unidentified);
        assert_eq!(
            action_for_key_with(&bindings, key(KeyCode::KeyJ), &unid),
            Some(MovementAction::Left)
        );
        assert_eq!(
            action_for_key_with(&bindings, key(KeyCode::KeyA), &unid),
            None
        );
        assert_eq!(
            control_for_key_with(&bindings, key(KeyCode::Tab), &unid),
            Some(ControlAction::Pause)
        );
        let mut keys = MovementKeys::default();
        keys.record_jump_key_with(&bindings, key(KeyCode::KeyK), &unid, true, false, false);
        assert!(keys.input_3d().jump);
    }

    #[test]
    fn input_3d_relative_rotates_wasd_with_camera_yaw_and_sprint() {
        let mut keys = MovementKeys::default();
        keys.set(MovementAction::Up, true);
        keys.set(MovementAction::Sprint, true);
        // Camera looking toward +X: pressing W walks +X (`[1000, 0]`) and holds sprint.
        let m = keys.input_3d_relative([1.0, -0.3, 0.0]);
        assert!(m.sprint);
        assert_eq!(m.move_xz_milli, [1000, 0]);

        keys.clear();
        keys.set(MovementAction::Right, true);
        // Camera looking toward +X -> D walks +Z (`[0, 1000]`).
        let strafe = keys.input_3d_relative([1.0, 0.0, 0.0]);
        assert!(!strafe.sprint);
        assert_eq!(strafe.move_xz_milli, [0, 1000]);
    }
}
