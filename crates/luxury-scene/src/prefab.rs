//! Hierarchical [`PrefabDocument`] templates with per-instance [`PrefabFieldOverride`]
//! and deterministic child UUID derivation + live edit propagation.

use crate::{
    Body3DDocument, PhysicsMaterialPreset, SceneLight3DDocument, Trigger3DDocument, Uuid, invalid,
    validate_name,
};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io;

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct PrefabDocument {
    pub id: Uuid,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<Body3DDocument>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<Trigger3DDocument>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lights: Vec<SceneLight3DDocument>,
}

impl PrefabDocument {
    pub fn validate(&self) -> io::Result<()> {
        if self.id.is_nil() {
            return Err(invalid("Prefab id cannot be nil"));
        }
        validate_name(&self.name)?;
        if self.bodies.is_empty() {
            return Err(invalid("Prefab must contain at least one body"));
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct PrefabFieldOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center_offset: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation_xyzw: Option<[f32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<PhysicsMaterialPreset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass_kg: Option<f32>,
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct PrefabInstanceDocument {
    pub instance_id: Uuid,
    pub prefab_id: Uuid,
    pub root_center: [f32; 3],
    pub root_rotation_xyzw: [f32; 4],
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<Uuid, PrefabFieldOverride>,
}

/// Deterministically derives stable child UUID from `(instance_id, template_child_id)`.
pub fn derive_instance_child_id(instance_id: Uuid, child_id: Uuid) -> Uuid {
    let mut h = Sha256::new();
    h.update(instance_id.as_bytes());
    h.update(child_id.as_bytes());
    let digest = h.finalize();
    let mut raw: [u8; 16] = digest[..16].try_into().expect("16 bytes");
    // Enforce non-nil, version-4 shaped RFC-4122 bits for clean validity.
    raw[6] = (raw[6] & 0x0F) | 0x40;
    raw[8] = (raw[8] & 0x3F) | 0x80;
    Uuid::from_bytes(raw)
}

/// Expands a [`PrefabDocument`] at `instance` pose with per-child field overrides applied.
pub fn instantiate_prefab(
    prefab: &PrefabDocument,
    instance: &PrefabInstanceDocument,
) -> io::Result<Vec<Body3DDocument>> {
    prefab.validate()?;
    if instance.instance_id.is_nil() {
        return Err(invalid("Prefab instance_id cannot be nil"));
    }
    let root_rot = Quat::from_array(instance.root_rotation_xyzw).normalize();
    let root_pos = Vec3::from(instance.root_center);
    let mut out = Vec::with_capacity(prefab.bodies.len());

    for template in &prefab.bodies {
        let mut body = template.clone();
        body.id = derive_instance_child_id(instance.instance_id, template.id);
        let ov = instance.overrides.get(&template.id);
        let local_center = ov.and_then(|o| o.center_offset).unwrap_or(template.center);
        let world_center = root_pos + root_rot * Vec3::from(local_center);
        body.center = world_center.to_array();

        let local_rot = Quat::from_array(
            ov.and_then(|o| o.rotation_xyzw)
                .unwrap_or(template.rotation_xyzw),
        )
        .normalize();
        body.rotation_xyzw = (root_rot * local_rot).normalize().to_array();

        if let Some(o) = ov {
            if let Some(name) = &o.name {
                body.name = name.clone();
            }
            if let Some(scale) = o.scale {
                body.scale = scale;
            }
            if let Some(active) = o.active {
                body.active = active;
            }
            if let Some(mat) = o.material {
                body.material = Some(mat);
            }
            if let Some(mass) = o.mass_kg {
                body.mass_kg = Some(mass);
            }
        }
        out.push(body);
    }
    Ok(out)
}

/// Propagates edits made to `updated_prefab` across every instance while preserving overrides.
pub fn propagate_prefab_edit(
    updated_prefab: &PrefabDocument,
    instances: &[PrefabInstanceDocument],
) -> io::Result<Vec<Vec<Body3DDocument>>> {
    instances
        .iter()
        .filter(|inst| inst.prefab_id == updated_prefab.id)
        .map(|inst| instantiate_prefab(updated_prefab, inst))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ColliderShape3D;

    #[test]
    fn prefab_instantiation_applies_overrides_and_live_propagates_template_edits() {
        let prefab_id = Uuid::from_u128(100);
        let wall_id = Uuid::from_u128(101);
        let door_id = Uuid::from_u128(102);
        let base_body = |id, name: &str, center| Body3DDocument {
            id,
            name: name.to_owned(),
            half_extents: [1.0, 1.5, 0.2],
            center,
            dynamic: false,
            asset: None,
            rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            shape: ColliderShape3D::Box,
            active: true,
            tags: Vec::new(),
            mover: None,
            material: Some(PhysicsMaterialPreset::Concrete),
            mass_kg: None,
            restitution: None,
            friction: None,
        };
        let mut prefab = PrefabDocument {
            id: prefab_id,
            name: "Cabin".into(),
            bodies: vec![
                base_body(wall_id, "Wall", [0.0, 1.5, 0.0]),
                base_body(door_id, "Door", [0.0, 1.0, 2.0]),
            ],
            triggers: Vec::new(),
            lights: Vec::new(),
        };
        let inst1 = PrefabInstanceDocument {
            instance_id: Uuid::from_u128(201),
            prefab_id,
            root_center: [10.0, 0.0, 0.0],
            root_rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
            overrides: BTreeMap::from([(
                door_id,
                PrefabFieldOverride {
                    active: Some(false),
                    material: Some(PhysicsMaterialPreset::Wood),
                    ..Default::default()
                },
            )]),
        };
        let inst2 = PrefabInstanceDocument {
            instance_id: Uuid::from_u128(202),
            prefab_id,
            root_center: [-10.0, 0.0, 0.0],
            root_rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
            overrides: BTreeMap::new(),
        };

        // Edit prefab wall height & material -> live-propagate across both instances!
        prefab.bodies[0].half_extents[1] = 2.2;
        prefab.bodies[1].material = Some(PhysicsMaterialPreset::Steel);
        let propagated = propagate_prefab_edit(&prefab, &[inst1, inst2]).unwrap();
        assert_eq!(propagated.len(), 2);
        // Instance 1 wall gets new 2.2 height, while overridden door keeps Wood + active=false!
        assert_eq!(propagated[0][0].half_extents[1], 2.2);
        assert_eq!(propagated[0][1].material, Some(PhysicsMaterialPreset::Wood));
        assert!(!propagated[0][1].active);
        // Instance 2 door inherits new Steel material cleanly.
        assert_eq!(
            propagated[1][1].material,
            Some(PhysicsMaterialPreset::Steel)
        );
    }
}
