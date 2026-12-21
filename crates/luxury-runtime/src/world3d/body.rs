//! Rigid-body state (`Body3D`), broadphase wrapper (`Aabb3`), and analytical
//! solid inertia tensors for `Box`, `Sphere`, and `Capsule` colliders in SI units.

use super::{
    bvh::CollisionFilter,
    earth::{MIN_BODY_MASS_KG, collider_volume_m3},
    materials::Material3D,
    obb,
};
use crate::{Quat, Vec3};
use glam::Mat3;
use luxury_scene::{AssetBinding, ColliderShape3D};

/// Axis-aligned bounding box used strictly as a broadphase, trigger, and
/// debug-bounds wrapper computed from a body's canonical `position` and `rotation`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb3 {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Aabb3 {
    pub fn centered(center: [f32; 3], half_extents: [f32; 3]) -> Self {
        let mut min = [0.0; 3];
        let mut max = [0.0; 3];
        for ((min, max), (center, half)) in min
            .iter_mut()
            .zip(max.iter_mut())
            .zip(center.iter().zip(half_extents))
        {
            *min = center - half;
            *max = center + half;
        }
        Self { min, max }
    }

    pub fn center(&self) -> [f32; 3] {
        let mut center = [0.0; 3];
        for (out, (min, max)) in center.iter_mut().zip(self.min.iter().zip(self.max.iter())) {
            *out = (min + max) * 0.5;
        }
        center
    }

    /// Strict overlap on every axis; flush touching faces do not count as overlap.
    pub fn overlaps(&self, other: &Self) -> bool {
        (0..3).all(|axis| self.min[axis] < other.max[axis] && self.max[axis] > other.min[axis])
    }

    /// Returns an AABB expanded uniformly on every face by `margin` meters.
    #[inline]
    pub fn inflated(&self, margin: f32) -> Self {
        Self {
            min: [
                self.min[0] - margin,
                self.min[1] - margin,
                self.min[2] - margin,
            ],
            max: [
                self.max[0] + margin,
                self.max[1] + margin,
                self.max[2] + margin,
            ],
        }
    }
}

/// 3D rigid body in SI units (meters, kilograms, seconds).
///
/// Canonical pose truth is `(position, rotation)`; `aabb` is kept synchronized
/// exclusively as a conservative broadphase/render wrapper.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body3D {
    pub half_extents: [f32; 3],
    /// Dynamic bodies integrate forces, impulses, and 6-DOF rotation; static/kinematic
    /// bodies carry infinite mass (`inv_mass == 0.0`).
    pub dynamic: bool,
    /// Canonical center-of-mass position in world-space meters.
    pub position: [f32; 3],
    /// Conservative world-space AABB enclosing the oriented collider; synchronized from `(position, rotation)`.
    pub aabb: Aabb3,
    /// Authored center-of-mass restored by `restart_game`.
    pub(super) authored_position: [f32; 3],
    /// Authored enclosing AABB restored by `restart_game`.
    pub(super) authored: Aabb3,
    /// Optional visual mesh binding; physics remains governed solely by the collider.
    pub asset: Option<AssetBinding>,
    /// Linear velocity in m/s.
    pub velocity: [f32; 3],
    /// Angular velocity in world-space rad/s.
    pub angular_velocity: [f32; 3],
    /// Whether the body is currently supported from below by a resting/walkable surface.
    pub grounded: bool,
    /// Kinetic friction alias kept synchronized with `material.kinetic_friction`.
    pub friction: f32,
    /// Restitution alias kept synchronized with `material.restitution`.
    pub restitution: f32,
    /// Physical surface material (density, static/kinetic Coulomb friction, restitution).
    pub material: Material3D,
    /// Mass in kilograms (`0.0` for infinite-mass static/kinematic bodies).
    pub mass_kg: f32,
    /// Inverse mass ($1/m$, or `0.0` for static/kinematic bodies).
    pub inv_mass: f32,
    /// Diagonal local-space inverse principal inertia tensor $(1/I_x, 1/I_y, 1/I_z)$.
    pub inv_inertia_local: [f32; 3],
    /// When true, rotational impulses do not spin this body (used by upright character controllers).
    pub angular_locked: bool,
    /// Optional explicit aerodynamic drag coefficient $C_d$; falls back to shape $C_d$ when `None`.
    pub drag_coefficient: Option<f32>,
    /// True once a resting body falls below sleep thresholds for the settle window.
    pub sleeping: bool,
    /// Accumulated continuous low-energy duration in seconds.
    pub(super) sleep_timer: f32,
    /// Canonical unit orientation quaternion.
    pub rotation: Quat,
    pub(super) authored_rotation: Quat,
    /// Non-uniform positive scale multipliers.
    pub scale: [f32; 3],
    /// Collider geometric primitive.
    pub shape: ColliderShape3D,
    /// Active simulation/query flag.
    pub active: bool,
    /// Collision group/mask bitflags controlling which layers interact.
    pub collision_filter: CollisionFilter,
    pub(super) authored_active: bool,
    /// Whether `mass_kg` was pinned explicitly rather than computed from `volume * density`.
    pub(super) explicit_mass: bool,
}

impl Body3D {
    pub fn static_box(center: [f32; 3], half_extents: [f32; 3]) -> Self {
        let material = Material3D::CONCRETE;
        let aabb = Aabb3::centered(center, half_extents);
        Self {
            half_extents,
            dynamic: false,
            position: center,
            aabb,
            authored_position: center,
            authored: aabb,
            asset: None,
            velocity: [0.0; 3],
            angular_velocity: [0.0; 3],
            grounded: false,
            friction: material.kinetic_friction,
            restitution: material.restitution,
            material,
            mass_kg: 0.0,
            inv_mass: 0.0,
            inv_inertia_local: [0.0; 3],
            angular_locked: false,
            drag_coefficient: None,
            sleeping: false,
            sleep_timer: 0.0,
            rotation: Quat::IDENTITY,
            authored_rotation: Quat::IDENTITY,
            scale: [1.0, 1.0, 1.0],
            shape: ColliderShape3D::Box,
            active: true,
            collision_filter: CollisionFilter::ALL,
            authored_active: true,
            explicit_mass: false,
        }
    }

    pub fn with_collision_filter(mut self, filter: CollisionFilter) -> Self {
        self.collision_filter = filter;
        self
    }

    pub fn dynamic_box(center: [f32; 3], half_extents: [f32; 3]) -> Self {
        let material = Material3D::WOOD;
        let mut body = Self::static_box(center, half_extents);
        body.dynamic = true;
        body.material = material;
        body.friction = material.kinetic_friction;
        body.restitution = material.restitution;
        body.recompute_mass_properties();
        body
    }

    #[inline]
    pub fn effective_half_extents(&self) -> [f32; 3] {
        [
            self.half_extents[0] * self.scale[0],
            self.half_extents[1] * self.scale[1],
            self.half_extents[2] * self.scale[2],
        ]
    }

    #[inline]
    pub fn has_oriented_or_curved_collider(&self) -> bool {
        self.shape != ColliderShape3D::Box || !obb::is_identity_quat(self.rotation)
    }

    /// Recomputes broadphase `aabb` from canonical `(position, rotation, scale, shape)`.
    #[inline]
    pub fn sync_aabb(&mut self) {
        self.aabb = obb::rotated_aabb(
            self.position,
            self.effective_half_extents(),
            self.rotation,
            self.shape,
        );
    }

    #[inline]
    pub fn set_position_vec(&mut self, pos: Vec3) {
        self.position = pos.to_array();
        self.sync_aabb();
    }

    #[inline]
    pub fn set_pose(&mut self, pos: Vec3, rot: Quat) {
        self.position = pos.to_array();
        self.rotation = if rot.is_finite() && rot.length_squared() > 0.0 {
            rot.normalize()
        } else {
            Quat::IDENTITY
        };
        self.sync_aabb();
    }

    #[inline]
    pub fn wake(&mut self) {
        self.sleeping = false;
        self.sleep_timer = 0.0;
    }

    /// Computes world-space inverse inertia tensor $R \, \text{diag}(I^{-1}_{\text{local}}) \, R^T$.
    #[inline]
    pub fn inv_inertia_world(&self) -> Mat3 {
        if !self.dynamic || self.inv_mass <= 0.0 || self.angular_locked {
            return Mat3::ZERO;
        }
        let rot = Mat3::from_quat(self.rotation);
        let diag = Mat3::from_diagonal(Vec3::from(self.inv_inertia_local));
        rot * diag * rot.transpose()
    }

    /// Computes mass (unless pinned explicitly) and analytical solid local inertia tensor.
    pub fn recompute_mass_properties(&mut self) {
        if !self.dynamic {
            self.mass_kg = 0.0;
            self.inv_mass = 0.0;
            self.inv_inertia_local = [0.0; 3];
            return;
        }
        let eff = self.effective_half_extents();
        if !self.explicit_mass {
            let vol = collider_volume_m3(eff, self.shape);
            self.mass_kg = (vol * self.material.density_kg_m3).max(MIN_BODY_MASS_KG);
        }
        let m = self.mass_kg.max(MIN_BODY_MASS_KG);
        self.mass_kg = m;
        self.inv_mass = 1.0 / m;

        if self.angular_locked {
            self.inv_inertia_local = [0.0; 3];
            return;
        }

        let hx = eff[0].max(1e-4);
        let hy = eff[1].max(1e-4);
        let hz = eff[2].max(1e-4);
        let (ix, iy, iz) = match self.shape {
            ColliderShape3D::Box => {
                // Solid cuboid about COM: I_x = (1/3) * m * (hy^2 + hz^2)
                let c = m / 3.0;
                (
                    c * (hy * hy + hz * hz),
                    c * (hx * hx + hz * hz),
                    c * (hx * hx + hy * hy),
                )
            }
            ColliderShape3D::Sphere => {
                let r = hx.max(hy).max(hz);
                let i = 0.4 * m * r * r;
                (i, i, i)
            }
            ColliderShape3D::Capsule => {
                let r = hx.max(hz);
                let seg_h = (hy - r).max(0.0);
                let seg_len = 2.0 * seg_h;
                let v_cyl = std::f32::consts::PI * r * r * seg_len;
                let v_sph = (4.0 / 3.0) * std::f32::consts::PI * r * r * r;
                let v_tot = (v_cyl + v_sph).max(1e-9);
                let m_cyl = m * (v_cyl / v_tot);
                let m_sph = m * (v_sph / v_tot);
                let iy = 0.5 * m_cyl * r * r + 0.4 * m_sph * r * r;
                let ix_cyl = m_cyl * ((1.0 / 12.0) * seg_len * seg_len + 0.25 * r * r);
                let ix_caps =
                    m_sph * (0.4 * r * r + 0.25 * seg_len * seg_len + 0.375 * seg_len * r);
                let i_perp = ix_cyl + ix_caps;
                (i_perp, iy, i_perp)
            }
        };
        self.inv_inertia_local = [
            if ix > 1e-9 { 1.0 / ix } else { 0.0 },
            if iy > 1e-9 { 1.0 / iy } else { 0.0 },
            if iz > 1e-9 { 1.0 / iz } else { 0.0 },
        ];
    }

    fn recompute_bounds(&mut self) {
        self.sync_aabb();
        self.authored = self.aabb;
        self.authored_position = self.position;
        self.recompute_mass_properties();
    }

    pub fn with_asset(mut self, asset: Option<AssetBinding>) -> Self {
        self.asset = asset;
        self
    }

    pub fn with_rotation(mut self, rotation: Quat) -> Self {
        let q = if rotation.is_finite() && rotation.length_squared() > 0.0 {
            rotation.normalize()
        } else {
            Quat::IDENTITY
        };
        self.rotation = q;
        self.authored_rotation = q;
        self.recompute_bounds();
        self
    }

    pub fn with_scale(mut self, scale: [f32; 3]) -> Self {
        if scale.iter().all(|v| v.is_finite() && *v > 0.0) {
            self.scale = scale;
            self.recompute_bounds();
        }
        self
    }

    pub fn with_shape(mut self, shape: ColliderShape3D) -> Self {
        self.shape = shape;
        self.recompute_bounds();
        self
    }

    /// Sets surface material, recomputing mass (unless explicitly pinned) and inertia.
    pub fn with_material(mut self, material: Material3D) -> Self {
        let mat = material.sanitized();
        self.material = mat;
        self.friction = mat.kinetic_friction;
        self.restitution = mat.restitution;
        self.recompute_mass_properties();
        self
    }

    /// Overrides the body's mass in kilograms (for dynamic bodies) and updates inertia.
    pub fn with_mass_kg(mut self, mass_kg: f32) -> Self {
        if self.dynamic && mass_kg.is_finite() && mass_kg > 0.0 {
            self.mass_kg = mass_kg.max(MIN_BODY_MASS_KG);
            self.explicit_mass = true;
            self.recompute_mass_properties();
        }
        self
    }

    /// Sets kinetic friction $\mu_k$ and scales static friction $\mu_s = \max(\mu_k, 1.25\,\mu_k)$.
    pub fn with_friction(mut self, friction: f32) -> Self {
        if friction.is_finite() {
            let mu_k = friction.max(0.0);
            self.material.kinetic_friction = mu_k;
            self.material.static_friction = (mu_k * 1.25).max(mu_k);
            self.friction = mu_k;
        }
        self
    }

    /// Sets explicit Coulomb static ($\mu_s$) and kinetic ($\mu_k$) friction coefficients.
    pub fn with_friction_coefficients(mut self, static_mu: f32, kinetic_mu: f32) -> Self {
        let mu_k = if kinetic_mu.is_finite() {
            kinetic_mu.max(0.0)
        } else {
            0.0
        };
        let mu_s = if static_mu.is_finite() {
            static_mu.max(mu_k)
        } else {
            mu_k
        };
        self.material.kinetic_friction = mu_k;
        self.material.static_friction = mu_s;
        self.friction = mu_k;
        self
    }

    pub fn with_restitution(mut self, restitution: f32) -> Self {
        if restitution.is_finite() {
            let e = restitution.clamp(0.0, 1.0);
            self.material.restitution = e;
            self.restitution = e;
        }
        self
    }

    pub fn with_restitution_threshold(mut self, threshold_mps: f32) -> Self {
        if threshold_mps.is_finite() && threshold_mps >= 0.0 {
            self.material.restitution_threshold = threshold_mps;
        }
        self
    }

    pub fn with_drag_coefficient(mut self, cd: f32) -> Self {
        if cd.is_finite() && cd >= 0.0 {
            self.drag_coefficient = Some(cd);
        }
        self
    }

    pub fn with_angular_locked(mut self, locked: bool) -> Self {
        self.angular_locked = locked;
        self.recompute_mass_properties();
        self
    }

    pub fn with_active(mut self, active: bool) -> Self {
        self.active = active;
        self.authored_active = active;
        self
    }
}
