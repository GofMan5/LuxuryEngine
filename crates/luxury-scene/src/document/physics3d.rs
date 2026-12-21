//! Scene Schema 10 SI physics material presets and parameter validators (`kg`, `m`, `s`).
use super::invalid;
use serde::{Deserialize, Serialize};
use std::io;

/// Physical surface material presets aligned with runtime `Material3D`.
#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum PhysicsMaterialPreset {
    Concrete,
    Wood,
    Steel,
    Rubber,
    Ice,
    Soil,
    Character,
}

impl PhysicsMaterialPreset {
    pub const ALL: [Self; 7] = [
        Self::Concrete,
        Self::Wood,
        Self::Steel,
        Self::Rubber,
        Self::Ice,
        Self::Soil,
        Self::Character,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Concrete => "concrete",
            Self::Wood => "wood",
            Self::Steel => "steel",
            Self::Rubber => "rubber",
            Self::Ice => "ice",
            Self::Soil => "soil",
            Self::Character => "character",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Concrete => "Concrete",
            Self::Wood => "Wood",
            Self::Steel => "Steel",
            Self::Rubber => "Rubber",
            Self::Ice => "Ice",
            Self::Soil => "Soil",
            Self::Character => "Character",
        }
    }
}

/// Validates optional per-body SI physics overrides (mass in kg, restitution in `[0, 1]`,
/// Coulomb friction `[static_mu, kinetic_mu]` with `0 <= mu_k <= mu_s <= 10`).
pub fn validate_body_physics(
    mass_kg: Option<f32>,
    restitution: Option<f32>,
    friction: Option<[f32; 2]>,
) -> io::Result<()> {
    if let Some(m) = mass_kg
        && (!m.is_finite() || !(1e-3..=1e9).contains(&m))
    {
        return Err(invalid("scene3d mass_kg must be finite in [1e-3, 1e9]"));
    }
    if let Some(e) = restitution
        && (!e.is_finite() || !(0.0..=1.0).contains(&e))
    {
        return Err(invalid("scene3d restitution must be finite in [0.0, 1.0]"));
    }
    if let Some([mu_s, mu_k]) = friction
        && (!mu_s.is_finite() || !mu_k.is_finite() || mu_k < 0.0 || mu_s < mu_k || mu_s > 10.0)
    {
        return Err(invalid(
            "scene3d friction [static, kinetic] must satisfy 0 <= kinetic <= static <= 10",
        ));
    }
    Ok(())
}

/// Validates optional atmospheric air density $\rho_{\text{air}}$ in kg/m³ (`0.0` = vacuum, `1.225` = Earth sea level).
pub fn validate_air_density(air_density: Option<f32>) -> io::Result<()> {
    if let Some(rho) = air_density
        && (!rho.is_finite() || !(0.0..=1e4).contains(&rho))
    {
        return Err(invalid("scene3d air_density must be finite in [0.0, 1e4]"));
    }
    Ok(())
}
