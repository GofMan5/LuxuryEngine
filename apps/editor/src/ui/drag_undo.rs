//! Undo coalescing for continuous drag gestures (inspector `DragValue` and 3D gizmos).
//!
//! Ensures dragging a transform chip across 10+ frames previews immediately
//! while emitting exactly **one** `UiAction` (one `CommandGateway` Undo step)
//! when the pointer is released.

use crate::ui::{UiAction, euler_deg_to_quat};
use luxury_scene::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragField {
    BodyCenter,
    BodyHalfExtents,
    BodyRotationDeg,
    BodyScale,
    EntityTranslation,
}

#[derive(Debug, Clone, PartialEq)]
struct ActiveDrag {
    target_id: Uuid,
    field: DragField,
    start: [f32; 3],
    current: [f32; 3],
}

/// Coalesces continuous drag deltas into a single commit on gesture end.
#[derive(Debug, Default)]
pub struct DragUndoCoalescer {
    active: Option<ActiveDrag>,
}

impl DragUndoCoalescer {
    #[cfg(test)]
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    pub fn matches(&self, target_id: Uuid, field: DragField) -> bool {
        self.active
            .as_ref()
            .is_some_and(|d| d.target_id == target_id && d.field == field)
    }

    /// Returns the active live-preview value for `(target_id, field)` if dragging.
    pub fn preview(&self, target_id: Uuid, field: DragField) -> Option<[f32; 3]> {
        self.active
            .as_ref()
            .filter(|d| d.target_id == target_id && d.field == field)
            .map(|d| d.current)
    }

    /// Records the start of a drag gesture (idempotent while the same field is held).
    pub fn begin(&mut self, target_id: Uuid, field: DragField, start: [f32; 3]) {
        if !self.matches(target_id, field) {
            self.active = Some(ActiveDrag {
                target_id,
                field,
                start,
                current: start,
            });
        }
    }

    /// Updates the live value of an in-progress drag gesture without creating an Undo entry.
    pub fn update(&mut self, target_id: Uuid, field: DragField, value: [f32; 3]) {
        if let Some(drag) = self.active.as_mut()
            && drag.target_id == target_id
            && drag.field == field
        {
            drag.current = value;
        }
    }

    /// Finalizes the active drag gesture and returns a single gateway `UiAction` if value changed.
    pub fn commit(&mut self) -> Option<UiAction> {
        let drag = self.active.take()?;
        let changed = drag
            .current
            .iter()
            .zip(drag.start.iter())
            .any(|(a, b)| (a - b).abs() > 1e-6);
        if !changed {
            return None;
        }
        if !drag.current.iter().all(|v| v.is_finite()) {
            return None;
        }
        Some(match drag.field {
            DragField::BodyCenter => UiAction::SetBody3D {
                body_id: drag.target_id,
                name: None,
                center: Some(drag.current),
                half_extents: None,
                dynamic: None,
                rotation_xyzw: None,
                scale: None,
                shape: None,
            },
            DragField::BodyHalfExtents => UiAction::SetBody3D {
                body_id: drag.target_id,
                name: None,
                center: None,
                half_extents: Some(drag.current.map(|v| v.max(0.01))),
                dynamic: None,
                rotation_xyzw: None,
                scale: None,
                shape: None,
            },
            DragField::BodyRotationDeg => UiAction::SetBody3D {
                body_id: drag.target_id,
                name: None,
                center: None,
                half_extents: None,
                dynamic: None,
                rotation_xyzw: Some(euler_deg_to_quat(drag.current)),
                scale: None,
                shape: None,
            },
            DragField::BodyScale => UiAction::SetBody3D {
                body_id: drag.target_id,
                name: None,
                center: None,
                half_extents: None,
                dynamic: None,
                rotation_xyzw: None,
                scale: Some(drag.current.map(|v| v.max(0.01))),
                shape: None,
            },
            DragField::EntityTranslation => UiAction::SetTransform {
                entity: drag.target_id,
                translation: drag.current,
            },
        })
    }

    pub fn cancel(&mut self) {
        self.active = None;
    }
}
