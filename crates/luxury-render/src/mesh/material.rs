//! PBR material descriptors, atmosphere parameters, render quality presets,
//! and camera/directional-light uniform packing.

use std::{io, sync::Arc};

use crate::shadow::{compute_view_frame_bounds, invert_4x4};
use crate::sprite::SpriteTexture;

use super::invalid;

pub(crate) const LIGHTING_UNIFORM_BYTES: u64 = 68 * 4;

/// Optional PBR texture set and scalar modifiers bound alongside `base_color`.
#[derive(Debug, Clone, PartialEq)]
pub struct PbrMaterialTextures {
    pub normal_id: u64,
    pub normal: Option<Arc<SpriteTexture>>,
    pub normal_scale: f32,
    pub metallic_roughness_id: u64,
    pub metallic_roughness: Option<Arc<SpriteTexture>>,
    pub occlusion_id: u64,
    pub occlusion: Option<Arc<SpriteTexture>>,
    pub occlusion_strength: f32,
    pub emissive_id: u64,
    pub emissive: Option<Arc<SpriteTexture>>,
    pub emissive_factor: [f32; 3],
}

impl PbrMaterialTextures {
    pub(crate) fn validate(&self) -> io::Result<()> {
        for tex in [
            self.normal.as_deref(),
            self.metallic_roughness.as_deref(),
            self.occlusion.as_deref(),
            self.emissive.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            if !(1..=2048).contains(&tex.width)
                || !(1..=2048).contains(&tex.height)
                || (tex.width * tex.height * 4) as usize != tex.rgba.len()
            {
                return Err(invalid("PBR material texture has invalid RGBA dimensions"));
            }
        }
        if !self.normal_scale.is_finite()
            || !self.occlusion_strength.is_finite()
            || !(0.0..=1.0).contains(&self.occlusion_strength)
            || !self
                .emissive_factor
                .iter()
                .all(|v| v.is_finite() && *v >= 0.0)
        {
            return Err(invalid("PBR material factor is out of range or non-finite"));
        }
        Ok(())
    }

    pub(crate) fn params_bytes(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        let vals = [
            if self.normal.is_some() {
                self.normal_scale
            } else {
                0.0
            },
            if self.occlusion.is_some() {
                self.occlusion_strength
            } else {
                0.0
            },
            0.0,
            0.0,
            self.emissive_factor[0],
            self.emissive_factor[1],
            self.emissive_factor[2],
            0.0,
        ];
        for (i, v) in vals.into_iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_ne_bytes());
        }
        out
    }

    pub(crate) fn cache_key(&self, base_tex_id: u64) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mix = |h: &mut u64, bytes: &[u8]| {
            for &b in bytes {
                *h ^= u64::from(b);
                *h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        mix(&mut h, &base_tex_id.to_le_bytes());
        mix(&mut h, &self.normal_id.to_le_bytes());
        mix(&mut h, &self.metallic_roughness_id.to_le_bytes());
        mix(&mut h, &self.occlusion_id.to_le_bytes());
        mix(&mut h, &self.emissive_id.to_le_bytes());
        mix(&mut h, &self.params_bytes());
        h
    }
}

/// Sky gradient and exponential height fog parameters (scene schema 9).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtmosphereParams {
    pub sky_zenith: [f32; 3],
    pub sky_horizon: [f32; 3],
    pub sky_ground: [f32; 3],
    pub fog_color: [f32; 3],
    pub fog_density: f32,
    pub fog_start: f32,
    pub fog_height_falloff: f32,
}

impl AtmosphereParams {
    pub const fn default_clear() -> Self {
        Self {
            sky_zenith: [0.11, 0.27, 0.62],
            sky_horizon: [0.55, 0.71, 0.90],
            sky_ground: [0.10, 0.11, 0.13],
            fog_color: [0.52, 0.66, 0.84],
            fog_density: 0.0,
            fog_start: 0.0,
            fog_height_falloff: 0.0,
        }
    }
}

impl Default for AtmosphereParams {
    fn default() -> Self {
        Self::default_clear()
    }
}

/// Visual quality configuration for 3D rendering passes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderQuality {
    /// Render 3D world to `Rgba16Float` and apply ACES Filmic Tone Mapping.
    pub hdr_aces: bool,
    /// Soft HDR bloom on pixels above luminance `1.0` (requires `hdr_aces`).
    pub bloom: bool,
    /// Procedural atmospheric skybox + solar disc behind geometry.
    pub skybox: bool,
    /// Analytical sky/ground hemisphere diffuse + GGX specular IBL environment.
    pub ibl: bool,
    /// Screen-space ambient occlusion from a 1x depth pre-pass.
    pub ssao: bool,
    /// Linear HDR exposure multiplier (`1.0` default).
    pub exposure: f32,
    /// Procedural sky gradient and exponential height fog configuration.
    pub atmosphere: AtmosphereParams,
    /// 2.5D animated FBM cloud coverage `[0.0, 1.0]` rendered on the sky dome (`0.0` disabled).
    pub cloud_coverage: f32,
    /// Elapsed simulation time (seconds) driving procedural cloud wind animation.
    pub sky_time_secs: f32,
    /// Froxel 80x45x32 volumetric fog with CSM shadow rays and local light shafts.
    pub volumetric_fog: bool,
    /// Volumetric fog base scattering density (`0.0` disables/minimizes fog).
    pub volumetric_density: f32,
    /// Temporal Anti-Aliasing with 16-sample Halton jitter and depth motion reprojection.
    pub taa: bool,
    /// AMD-style RCAS contrast-adaptive sharpening strength `[0.0, 1.0]` (`0.0` disabled).
    pub rcas_sharpness: f32,
    /// Temporal luminance auto-exposure adaptation.
    pub auto_exposure: bool,
    /// Dynamic internal render scale `[0.5, 1.0]`.
    pub render_scale: f32,
    /// Opt-in half-resolution SSAO pass (`false` by default; preserves full-res quality).
    pub half_res_ssao: bool,
}

impl RenderQuality {
    /// Returns a copy with opt-in half-resolution SSAO enabled/disabled.
    pub const fn with_half_res_ssao(mut self, enabled: bool) -> Self {
        self.half_res_ssao = enabled;
        self
    }

    /// Direct linear->sRGB lighting preserving `request.clear` background
    /// (default for legacy offscreen pixel tests).
    pub const fn standard() -> Self {
        Self {
            hdr_aces: false,
            bloom: false,
            skybox: false,
            ibl: false,
            ssao: false,
            exposure: 1.0,
            atmosphere: AtmosphereParams::default_clear(),
            cloud_coverage: 0.0,
            sky_time_secs: 0.0,
            volumetric_fog: false,
            volumetric_density: 0.0,
            taa: false,
            rcas_sharpness: 0.0,
            auto_exposure: false,
            render_scale: 1.0,
            half_res_ssao: false,
        }
    }

    /// Full Stage 2 visual pipeline: HDR `Rgba16Float`, ACES Filmic tone mapping,
    /// soft specular/emissive Bloom, Skybox, IBL, and crisp screen-space AO.
    pub const fn cinematic() -> Self {
        Self {
            hdr_aces: true,
            bloom: true,
            skybox: true,
            ibl: true,
            ssao: true,
            exposure: 1.0,
            atmosphere: AtmosphereParams::default_clear(),
            cloud_coverage: 0.0,
            sky_time_secs: 0.0,
            volumetric_fog: false,
            volumetric_density: 0.0,
            taa: false,
            rcas_sharpness: 0.0,
            auto_exposure: false,
            render_scale: 1.0,
            half_res_ssao: false,
        }
    }

    /// Phase 4 AAA visual pipeline: adds 2.5D animated clouds, froxel volumetric fog
    /// with CSM light shafts, motion-reprojected TAA, RCAS sharpening, and auto-exposure.
    pub const fn ultra() -> Self {
        Self {
            hdr_aces: true,
            bloom: true,
            skybox: true,
            ibl: true,
            ssao: true,
            exposure: 1.0,
            atmosphere: AtmosphereParams::default_clear(),
            cloud_coverage: 0.45,
            sky_time_secs: 0.0,
            volumetric_fog: true,
            volumetric_density: 0.025,
            taa: true,
            rcas_sharpness: 0.35,
            auto_exposure: true,
            render_scale: 1.0,
            half_res_ssao: false,
        }
    }
}

impl Default for RenderQuality {
    fn default() -> Self {
        Self::standard()
    }
}

/// What the mesh pass needs to project and light a frame: the camera and
/// one directional light. Colours are linear; `ambient` is the fraction of
/// the base colour that shows where the light does not reach.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshLighting {
    /// Column-major view-projection (`Mat4::to_cols_array`).
    pub view_projection: [[f32; 4]; 4],
    /// World-space camera position, for the view vector.
    pub camera_position: [f32; 3],
    /// Unit direction **towards** the light.
    pub light_direction: [f32; 3],
    /// The light's linear radiance.
    pub light_color: [f32; 3],
    /// Ambient fraction in `0..=1`.
    pub ambient: f32,
}

impl MeshLighting {
    /// Refuses a non-finite or zero-length light direction, so the shader
    /// never normalises zero.
    pub fn validate(&self) -> io::Result<()> {
        let l = self.light_direction;
        if !self
            .view_projection
            .iter()
            .flatten()
            .chain(&self.camera_position)
            .chain(&l)
            .chain(&self.light_color)
            .all(|f| f.is_finite())
            || !self.ambient.is_finite()
            || !(0.0..=1.0).contains(&self.ambient)
        {
            return Err(invalid(
                "Mesh lighting contains NaN or ambient outside 0..=1",
            ));
        }
        if l.iter().map(|v| v * v).sum::<f32>() <= 1e-12 {
            return Err(invalid("Mesh light direction is zero"));
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn bytes(&self) -> [u8; LIGHTING_UNIFORM_BYTES as usize] {
        self.bytes_with_viewport(RenderQuality::standard(), 1280, 720)
    }

    #[allow(dead_code)]
    pub(crate) fn bytes_with_quality(
        &self,
        quality: RenderQuality,
    ) -> [u8; LIGHTING_UNIFORM_BYTES as usize] {
        self.bytes_with_viewport(quality, 1280, 720)
    }

    pub(crate) fn bytes_with_viewport(
        &self,
        quality: RenderQuality,
        viewport_width: u32,
        viewport_height: u32,
    ) -> [u8; LIGHTING_UNIFORM_BYTES as usize] {
        let mut bytes = [0u8; LIGHTING_UNIFORM_BYTES as usize];
        let mut off = 0usize;
        let mut push_f32 = |v: f32| {
            bytes[off..off + 4].copy_from_slice(&v.to_ne_bytes());
            off += 4;
        };
        for column in &self.view_projection {
            for &v in column {
                push_f32(v);
            }
        }
        let inv_vp = invert_4x4(&self.view_projection);
        for column in &inv_vp {
            for &v in column {
                push_f32(v);
            }
        }
        let atmo = &quality.atmosphere;
        let (fwd, z_near, z_far) = compute_view_frame_bounds(&inv_vp, self.camera_position);
        for v in [
            self.camera_position[0],
            self.camera_position[1],
            self.camera_position[2],
            if quality.ibl { 1.0 } else { 0.0 },
            self.light_direction[0],
            self.light_direction[1],
            self.light_direction[2],
            self.ambient,
            self.light_color[0],
            self.light_color[1],
            self.light_color[2],
            quality.exposure,
            atmo.sky_zenith[0],
            atmo.sky_zenith[1],
            atmo.sky_zenith[2],
            atmo.fog_density.max(0.0),
            atmo.sky_horizon[0],
            atmo.sky_horizon[1],
            atmo.sky_horizon[2],
            atmo.fog_start.max(0.0),
            atmo.sky_ground[0],
            atmo.sky_ground[1],
            atmo.sky_ground[2],
            atmo.fog_height_falloff.max(0.0),
            atmo.fog_color[0],
            atmo.fog_color[1],
            atmo.fog_color[2],
            quality.cloud_coverage.clamp(0.0, 1.0),
            viewport_width.max(1) as f32,
            viewport_height.max(1) as f32,
            z_near,
            z_far,
            fwd[0],
            fwd[1],
            fwd[2],
            quality.sky_time_secs,
        ] {
            push_f32(v);
        }
        debug_assert_eq!(off, LIGHTING_UNIFORM_BYTES as usize);
        bytes
    }
}
