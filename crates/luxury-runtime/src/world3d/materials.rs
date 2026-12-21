//! Physical surface materials (SI densities, Coulomb friction, restitution)
//! and pairwise contact material combining rules.

use super::earth::DEFAULT_RESTITUTION_THRESHOLD;

/// Physical material defining bulk density and Coulomb surface contact behavior.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material3D {
    /// Material bulk density in kg/m³ used to compute rigid-body mass from collider volume.
    pub density_kg_m3: f32,
    /// Coulomb static friction coefficient $\mu_s \ge \mu_k$.
    pub static_friction: f32,
    /// Coulomb kinetic (sliding) friction coefficient $\mu_k \ge 0$.
    pub kinetic_friction: f32,
    /// Normal coefficient of restitution $e \in [0.0, 1.0]$.
    pub restitution: f32,
    /// Closing speed (m/s) below which restitution is suppressed.
    pub restitution_threshold: f32,
}

impl Material3D {
    /// Structural concrete / stone: ~2400 kg/m³, high grip, low bounce.
    pub const CONCRETE: Self = Self {
        density_kg_m3: 2400.0,
        static_friction: 0.75,
        kinetic_friction: 0.60,
        restitution: 0.15,
        restitution_threshold: DEFAULT_RESTITUTION_THRESHOLD,
    };

    /// Dry timber / wooden crate: ~650 kg/m³, medium grip, modest bounce.
    pub const WOOD: Self = Self {
        density_kg_m3: 650.0,
        static_friction: 0.55,
        kinetic_friction: 0.40,
        restitution: 0.25,
        restitution_threshold: DEFAULT_RESTITUTION_THRESHOLD,
    };

    /// Structural carbon steel: ~7850 kg/m³, moderate dry grip, crisp elastic bounce.
    pub const STEEL: Self = Self {
        density_kg_m3: 7850.0,
        static_friction: 0.45,
        kinetic_friction: 0.35,
        restitution: 0.45,
        restitution_threshold: DEFAULT_RESTITUTION_THRESHOLD,
    };

    /// Vulcanized rubber: ~1150 kg/m³, very high traction, high elasticity.
    pub const RUBBER: Self = Self {
        density_kg_m3: 1150.0,
        static_friction: 0.95,
        kinetic_friction: 0.80,
        restitution: 0.78,
        restitution_threshold: DEFAULT_RESTITUTION_THRESHOLD,
    };

    /// Wet/smooth ice: ~917 kg/m³, very low static and kinetic friction.
    pub const ICE: Self = Self {
        density_kg_m3: 917.0,
        static_friction: 0.05,
        kinetic_friction: 0.025,
        restitution: 0.10,
        restitution_threshold: DEFAULT_RESTITUTION_THRESHOLD,
    };

    /// Packed soil / turf: ~1600 kg/m³, good traction, damped impact.
    pub const SOIL: Self = Self {
        density_kg_m3: 1600.0,
        static_friction: 0.70,
        kinetic_friction: 0.55,
        restitution: 0.05,
        restitution_threshold: DEFAULT_RESTITUTION_THRESHOLD,
    };

    /// Humanoid character proxy: ~985 kg/m³, strong shoe traction, zero bounce.
    pub const CHARACTER: Self = Self {
        density_kg_m3: 985.0,
        static_friction: 0.85,
        kinetic_friction: 0.70,
        restitution: 0.0,
        restitution_threshold: DEFAULT_RESTITUTION_THRESHOLD,
    };

    /// Resolves a preset from optional authored `material:*` tags in `Scene3D`,
    /// returning `None` if no recognized material tag is present.
    pub fn from_tags(tags: &[String]) -> Option<Self> {
        for tag in tags {
            match tag.as_str() {
                "material:concrete" | "material:stone" => return Some(Self::CONCRETE),
                "material:wood" => return Some(Self::WOOD),
                "material:steel" | "material:metal" => return Some(Self::STEEL),
                "material:rubber" => return Some(Self::RUBBER),
                "material:ice" => return Some(Self::ICE),
                "material:soil" | "material:grass" | "material:dirt" => return Some(Self::SOIL),
                "material:character" => return Some(Self::CHARACTER),
                _ => {}
            }
        }
        None
    }

    /// Sanitizes material parameters, clamping restitution to `[0, 1]` and
    /// guaranteeing $\mu_s \ge \mu_k \ge 0$.
    pub fn sanitized(mut self) -> Self {
        self.density_kg_m3 = if self.density_kg_m3.is_finite() && self.density_kg_m3 > 0.0 {
            self.density_kg_m3
        } else {
            Self::WOOD.density_kg_m3
        };
        self.kinetic_friction = if self.kinetic_friction.is_finite() {
            self.kinetic_friction.max(0.0)
        } else {
            0.0
        };
        self.static_friction = if self.static_friction.is_finite() {
            self.static_friction.max(self.kinetic_friction)
        } else {
            self.kinetic_friction
        };
        self.restitution = if self.restitution.is_finite() {
            self.restitution.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.restitution_threshold =
            if self.restitution_threshold.is_finite() && self.restitution_threshold >= 0.0 {
                self.restitution_threshold
            } else {
                DEFAULT_RESTITUTION_THRESHOLD
            };
        self
    }
}

/// Combined surface parameters for an interacting contact pair `(a, b)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PairMaterial {
    pub static_friction: f32,
    pub kinetic_friction: f32,
    pub restitution: f32,
    pub restitution_threshold: f32,
}

impl PairMaterial {
    /// Combines two body materials cleanly:
    /// - Slip occurs at the weaker friction interface: $\mu_s = \min(\mu_{s,a}, \mu_{s,b})$,
    ///   $\mu_k = \min(\mu_{k,a}, \mu_{k,b})$.
    /// - Elastic rebound uses `max(e_a, e_b)` unless either material is purely inelastic (`0.0`).
    #[inline]
    pub fn combine(a: Material3D, b: Material3D) -> Self {
        let kinetic_friction = a.kinetic_friction.min(b.kinetic_friction).max(0.0);
        let static_friction = a
            .static_friction
            .min(b.static_friction)
            .max(kinetic_friction);
        let restitution = if a.restitution <= 0.0 || b.restitution <= 0.0 {
            0.0
        } else {
            a.restitution.max(b.restitution).clamp(0.0, 1.0)
        };
        let restitution_threshold = a.restitution_threshold.min(b.restitution_threshold);
        Self {
            static_friction,
            kinetic_friction,
            restitution,
            restitution_threshold,
        }
    }
}
