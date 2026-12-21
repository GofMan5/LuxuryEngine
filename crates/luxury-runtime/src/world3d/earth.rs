//! Earth-standard physical constants (SI: meters, kilograms, seconds, newtons)
//! and quadratic aerodynamic drag helpers.

use super::body::Body3D;
use crate::{Quat, Vec3};
use glam::Mat3;
use luxury_scene::ColliderShape3D;

/// Standard Earth gravitational acceleration at sea level in m/s² (ISO 80000-3).
pub const EARTH_GRAVITY: f32 = 9.80665;

/// Standard International Atmosphere (ISA) air density at sea level (15 °C) in kg/m³.
pub const AIR_DENSITY_SEA_LEVEL: f32 = 1.225;

/// Default human character mass in kilograms.
pub const DEFAULT_CHARACTER_MASS_KG: f32 = 75.0;

/// Closing impact speed threshold (m/s) below which restitution is suppressed so
/// resting contacts do not micro-bounce.
pub const DEFAULT_RESTITUTION_THRESHOLD: f32 = 0.85;

/// Minimum closing speed (m/s) required to emit a physical [`super::ContactEvent3D`] cue.
pub const IMPACT_EVENT_THRESHOLD_MPS: f32 = 1.2;

/// Minimum allowed mass in kg to guard against division by zero on thin shapes.
pub const MIN_BODY_MASS_KG: f32 = 1e-3;

/// Form drag coefficients ($C_d$) by primitive collider geometry.
pub const CD_BOX: f32 = 1.05;
pub const CD_SPHERE: f32 = 0.47;
pub const CD_CAPSULE: f32 = 0.65;

/// Returns the default aerodynamic drag coefficient $C_d$ for `shape`.
#[inline]
pub fn shape_drag_coefficient(shape: ColliderShape3D) -> f32 {
    match shape {
        ColliderShape3D::Box => CD_BOX,
        ColliderShape3D::Sphere => CD_SPHERE,
        ColliderShape3D::Capsule => CD_CAPSULE,
    }
}

/// Computes exact geometric volume in m³ for a solid collider with `effective_half_extents`.
pub fn collider_volume_m3(half_extents: [f32; 3], shape: ColliderShape3D) -> f32 {
    let hx = half_extents[0].max(1e-4);
    let hy = half_extents[1].max(1e-4);
    let hz = half_extents[2].max(1e-4);
    match shape {
        ColliderShape3D::Box => 8.0 * hx * hy * hz,
        ColliderShape3D::Sphere => {
            let r = hx.max(hy).max(hz);
            (4.0 / 3.0) * std::f32::consts::PI * r * r * r
        }
        ColliderShape3D::Capsule => {
            let r = hx.max(hz);
            let seg_len = 2.0 * (hy - r).max(0.0);
            let cylinder = std::f32::consts::PI * r * r * seg_len;
            let sphere = (4.0 / 3.0) * std::f32::consts::PI * r * r * r;
            cylinder + sphere
        }
    }
}

/// Computes projected cross-sectional area $A$ (m²) perpendicular to `unit_dir`
/// for a collider oriented by `rotation`.
pub fn projected_area_m2(
    half_extents: [f32; 3],
    rotation: Quat,
    shape: ColliderShape3D,
    unit_dir: Vec3,
) -> f32 {
    let hx = half_extents[0].max(1e-4);
    let hy = half_extents[1].max(1e-4);
    let hz = half_extents[2].max(1e-4);
    match shape {
        ColliderShape3D::Box => {
            let local_dir = rotation.conjugate() * unit_dir;
            let ax = 4.0 * hy * hz;
            let ay = 4.0 * hx * hz;
            let az = 4.0 * hx * hy;
            ax * local_dir.x.abs() + ay * local_dir.y.abs() + az * local_dir.z.abs()
        }
        ColliderShape3D::Sphere => {
            let r = hx.max(hy).max(hz);
            std::f32::consts::PI * r * r
        }
        ColliderShape3D::Capsule => {
            let r = hx.max(hz);
            let seg_len = 2.0 * (hy - r).max(0.0);
            let axis = rotation * Vec3::Y;
            let sin_alpha = axis.cross(unit_dir).length().min(1.0);
            std::f32::consts::PI * r * r + 2.0 * r * seg_len * sin_alpha
        }
    }
}

/// Applies exact-direction quadratic air drag
/// $F_{\text{drag}} = -\frac{1}{2}\rho_{\text{air}} C_d A \|v\| v$ over `dt` seconds
/// using the unconditionally stable analytical magnitude step $v / (1 + k \|v\| dt)$.
pub fn apply_linear_air_drag(body: &Body3D, velocity: Vec3, air_density: f32, dt: f32) -> Vec3 {
    let cd = body
        .drag_coefficient
        .unwrap_or_else(|| shape_drag_coefficient(body.shape));
    if air_density <= 0.0 || cd <= 0.0 || body.inv_mass <= 0.0 || dt <= 0.0 {
        return velocity;
    }
    let speed_sq = velocity.length_squared();
    if speed_sq <= 1e-12 {
        return velocity;
    }
    let speed = speed_sq.sqrt();
    let unit_dir = velocity / speed;
    let area = projected_area_m2(
        body.effective_half_extents(),
        body.rotation,
        body.shape,
        unit_dir,
    );
    let k = 0.5 * air_density * cd * area * body.inv_mass;
    velocity / (1.0 + k * speed * dt)
}

/// Applies rotational air resistance opposing angular velocity $\omega$ over `dt` seconds.
pub fn apply_angular_air_drag(
    body: &Body3D,
    omega: Vec3,
    inv_inertia_world: Mat3,
    air_density: f32,
    dt: f32,
) -> Vec3 {
    let cd = body
        .drag_coefficient
        .unwrap_or_else(|| shape_drag_coefficient(body.shape));
    if air_density <= 0.0 || cd <= 0.0 || dt <= 0.0 {
        return omega;
    }
    let w_sq = omega.length_squared();
    if w_sq <= 1e-12 {
        return omega;
    }
    let w = w_sq.sqrt();
    let w_dir = omega / w;
    // Directional inverse inertia along spin axis.
    let inv_i_axis = (inv_inertia_world * w_dir).dot(w_dir).max(0.0);
    if inv_i_axis <= 0.0 {
        return omega;
    }
    let half_extents = body.effective_half_extents();
    let r_char = half_extents[0].max(half_extents[1]).max(half_extents[2]);
    let ref_area = match body.shape {
        ColliderShape3D::Sphere => std::f32::consts::PI * r_char * r_char,
        ColliderShape3D::Capsule => {
            let r = half_extents[0].max(half_extents[2]);
            let h = 2.0 * half_extents[1];
            2.0 * r * h
        }
        ColliderShape3D::Box => {
            let ax = 4.0 * half_extents[1] * half_extents[2];
            let ay = 4.0 * half_extents[0] * half_extents[2];
            let az = 4.0 * half_extents[0] * half_extents[1];
            (ax + ay + az) / 3.0
        }
    };
    let eff_arm = 0.5 * r_char;
    let k_quad = 0.5 * air_density * cd * ref_area * eff_arm * eff_arm * eff_arm * inv_i_axis;
    omega / (1.0 + k_quad * w * dt + 0.02 * air_density * dt)
}
