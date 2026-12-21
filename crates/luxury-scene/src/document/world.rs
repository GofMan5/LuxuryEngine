//! Open-World Schema 11 DTOs (`world_origin`, `terrain`, `waters`) and strict bounds checks.

use super::{Uuid, invalid, validate_id, validate_name};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io;

pub const DEFAULT_ORIGIN_SHIFT_THRESHOLD_M: f64 = 512.0;
pub const MAX_TERRAIN_GRID_DIM: u32 = 513;
pub const MAX_TERRAIN_LAYERS: usize = 8;
pub const MAX_WATER_VOLUMES: usize = 32;

fn default_origin_threshold() -> f64 {
    DEFAULT_ORIGIN_SHIFT_THRESHOLD_M
}

fn default_uv_scale() -> f32 {
    0.25
}

fn default_height_contrast() -> f32 {
    2.5
}

/// Double-precision base origin and auto-recentering threshold (scene schema 11).
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub struct WorldOrigin3DDocument {
    pub world_offset_m: [f64; 3],
    #[serde(default = "default_origin_threshold")]
    pub shift_threshold_m: f64,
}

impl Default for WorldOrigin3DDocument {
    fn default() -> Self {
        Self {
            world_offset_m: [0.0; 3],
            shift_threshold_m: DEFAULT_ORIGIN_SHIFT_THRESHOLD_M,
        }
    }
}

/// PBR layer surface descriptor for height-blend terrain splatting (scene schema 11).
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct TerrainLayerMaterial {
    pub name: String,
    pub albedo: [f32; 3],
    pub roughness: f32,
    #[serde(default)]
    pub metallic: f32,
    #[serde(default = "default_uv_scale")]
    pub uv_scale: f32,
    #[serde(default = "default_height_contrast")]
    pub height_contrast: f32,
    #[serde(default)]
    pub slope_rock_weight: f32,
}

/// Heightfield terrain mesh + 8-layer splatting + cave hole cut mask (scene schema 11).
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct TerrainDocument {
    pub id: Uuid,
    pub name: String,
    pub origin: [f32; 3],
    pub grid_width: u32,
    pub grid_depth: u32,
    pub cell_size_m: f32,
    pub height_scale_m: f32,
    pub heights_u16: Vec<u16>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub splat_weights: Vec<[u8; 8]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hole_mask: Vec<u8>,
    pub layers: Vec<TerrainLayerMaterial>,
}

/// AAA Gerstner water volume (global ocean or bounded lake/river, scene schema 11).
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct WaterVolumeDocument {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub is_ocean: bool,
    pub level_y: f32,
    #[serde(default)]
    pub center_xz: [f32; 2],
    pub half_extents_xz: [f32; 2],
    pub absorption: [f32; 3],
    pub deep_color: [f32; 3],
    pub shallow_color: [f32; 3],
    pub wave_amplitude: f32,
    pub wave_wavelength: f32,
    pub wave_speed: f32,
    pub foam_depth_m: f32,
}

pub(crate) fn validate_world_origin(origin: &WorldOrigin3DDocument) -> io::Result<()> {
    if origin
        .world_offset_m
        .iter()
        .any(|v| !v.is_finite() || v.abs() > 1e12)
    {
        return Err(invalid("scene3d world_origin offset out of bounds"));
    }
    if !origin.shift_threshold_m.is_finite() || !(64.0..=8192.0).contains(&origin.shift_threshold_m)
    {
        return Err(invalid(
            "scene3d world_origin shift_threshold_m must be in [64, 8192]",
        ));
    }
    Ok(())
}

pub(crate) fn validate_terrain(
    terrain: &TerrainDocument,
    ids: &mut HashSet<Uuid>,
) -> io::Result<()> {
    validate_id(terrain.id)?;
    validate_name(&terrain.name)?;
    if !ids.insert(terrain.id) {
        return Err(invalid("Duplicate UUID in scene3d"));
    }
    if terrain
        .origin
        .iter()
        .any(|v| !v.is_finite() || v.abs() > 1e7)
    {
        return Err(invalid("scene3d terrain origin out of bounds"));
    }
    if !(2..=MAX_TERRAIN_GRID_DIM).contains(&terrain.grid_width)
        || !(2..=MAX_TERRAIN_GRID_DIM).contains(&terrain.grid_depth)
    {
        return Err(invalid(
            "scene3d terrain grid dimensions must be in 2..=513",
        ));
    }
    if !terrain.cell_size_m.is_finite() || !(0.25..=64.0).contains(&terrain.cell_size_m) {
        return Err(invalid("scene3d terrain cell_size_m must be in [0.25, 64]"));
    }
    if !terrain.height_scale_m.is_finite() || !(0.1..=4000.0).contains(&terrain.height_scale_m) {
        return Err(invalid(
            "scene3d terrain height_scale_m must be in [0.1, 4000]",
        ));
    }
    let expected = (terrain.grid_width as usize) * (terrain.grid_depth as usize);
    if terrain.heights_u16.len() != expected {
        return Err(invalid(
            "scene3d terrain heights_u16 length must match grid_width * grid_depth",
        ));
    }
    if !terrain.splat_weights.is_empty() && terrain.splat_weights.len() != expected {
        return Err(invalid(
            "scene3d terrain splat_weights length must be empty or grid_width * grid_depth",
        ));
    }
    if !terrain.hole_mask.is_empty() && terrain.hole_mask.len() != expected {
        return Err(invalid(
            "scene3d terrain hole_mask length must be empty or grid_width * grid_depth",
        ));
    }
    if terrain.layers.is_empty() || terrain.layers.len() > MAX_TERRAIN_LAYERS {
        return Err(invalid(
            "scene3d terrain requires 1..=8 PBR material layers",
        ));
    }
    for layer in &terrain.layers {
        validate_name(&layer.name)?;
        if layer
            .albedo
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
            || !layer.roughness.is_finite()
            || !(0.04..=1.0).contains(&layer.roughness)
            || !layer.metallic.is_finite()
            || !(0.0..=1.0).contains(&layer.metallic)
            || !layer.uv_scale.is_finite()
            || !(0.01..=100.0).contains(&layer.uv_scale)
            || !layer.height_contrast.is_finite()
            || !(0.05..=20.0).contains(&layer.height_contrast)
            || !layer.slope_rock_weight.is_finite()
            || !(0.0..=1.0).contains(&layer.slope_rock_weight)
        {
            return Err(invalid("scene3d terrain layer material parameter invalid"));
        }
    }
    Ok(())
}

pub(crate) fn validate_waters(
    waters: &[WaterVolumeDocument],
    ids: &mut HashSet<Uuid>,
) -> io::Result<()> {
    if waters.len() > MAX_WATER_VOLUMES {
        return Err(invalid("scene3d exceeds MAX_WATER_VOLUMES (32)"));
    }
    for water in waters {
        validate_id(water.id)?;
        validate_name(&water.name)?;
        if !ids.insert(water.id) {
            return Err(invalid("Duplicate UUID in scene3d"));
        }
        if !water.level_y.is_finite() || water.level_y.abs() > 1e6 {
            return Err(invalid("scene3d water level_y out of bounds"));
        }
        if water
            .center_xz
            .iter()
            .any(|v| !v.is_finite() || v.abs() > 1e7)
            || water
                .half_extents_xz
                .iter()
                .any(|v| !v.is_finite() || !(0.5..=1e6).contains(v))
        {
            return Err(invalid("scene3d water center or half_extents_xz invalid"));
        }
        for c in water
            .absorption
            .iter()
            .chain(&water.deep_color)
            .chain(&water.shallow_color)
        {
            if !c.is_finite() || !(0.0..=10.0).contains(c) {
                return Err(invalid("scene3d water color/absorption invalid"));
            }
        }
        if !water.wave_amplitude.is_finite()
            || !(0.0..=6.0).contains(&water.wave_amplitude)
            || !water.wave_wavelength.is_finite()
            || !(1.0..=200.0).contains(&water.wave_wavelength)
            || !water.wave_speed.is_finite()
            || !(0.0..=30.0).contains(&water.wave_speed)
            || !water.foam_depth_m.is_finite()
            || !(0.05..=10.0).contains(&water.foam_depth_m)
        {
            return Err(invalid("scene3d water wave/foam parameters invalid"));
        }
    }
    Ok(())
}
