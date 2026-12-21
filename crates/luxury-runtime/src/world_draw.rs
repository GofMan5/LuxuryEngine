//! Pure frame-data builders converting authored Schema 11 terrain and water
//! volumes into GPU payloads (`TerrainDrawData`, `WaterDrawData`) with runtime CDLOD selection.

use crate::terrain::select_cdlod_nodes;
use crate::world3d::heightfield::HeightfieldCollider;
use luxury_render::{
    FoliageDrawData, MAX_FOLIAGE_BENDERS, TerrainDrawData, TerrainLayerGpu, TerrainNodeGpu,
    WaterDrawData,
};
use luxury_scene::{TerrainDocument, WaterVolumeDocument};

const DEFAULT_WATER_GRID_SUBDIV: u32 = 48;
const MAX_CDLOD_LOD_LEVEL: u32 = 5;
const MAX_CDLOD_NODES: usize = 4096;

/// Converts an authored [`TerrainDocument`] and optional [`HeightfieldCollider`]
/// into a [`TerrainDrawData`] payload with CDLOD quadtree nodes around `camera_pos`.
pub fn build_terrain_draw_data(
    doc: &TerrainDocument,
    hf: Option<&HeightfieldCollider>,
    camera_pos: [f32; 3],
) -> TerrainDrawData {
    let layers = doc
        .layers
        .iter()
        .map(|l| TerrainLayerGpu {
            albedo: l.albedo,
            roughness: l.roughness,
            metallic: l.metallic,
            uv_scale: l.uv_scale,
            height_contrast: l.height_contrast,
            slope_rock_weight: l.slope_rock_weight,
        })
        .collect();

    let nodes = hf.map_or_else(Vec::new, |collider| {
        select_cdlod_nodes(collider, camera_pos, MAX_CDLOD_LOD_LEVEL, MAX_CDLOD_NODES)
            .into_iter()
            .map(|n| TerrainNodeGpu {
                origin_x: n.origin_x,
                origin_z: n.origin_z,
                size_m: n.size_m,
                lod_level: n.lod_level,
                morph_start_m: n.morph_start_m,
                morph_end_m: n.morph_end_m,
            })
            .collect()
    });

    TerrainDrawData {
        origin: doc.origin,
        grid_width: doc.grid_width,
        grid_depth: doc.grid_depth,
        cell_size_m: doc.cell_size_m,
        height_scale_m: doc.height_scale_m,
        heights_u16: doc.heights_u16.clone(),
        splat_weights: doc.splat_weights.clone(),
        hole_mask: doc.hole_mask.clone(),
        layers,
        nodes,
    }
}

/// Converts an authored [`WaterVolumeDocument`] and simulation water clock
/// (`time_secs`) into a [`WaterDrawData`] GPU frame payload.
pub fn build_water_draw_data(doc: &WaterVolumeDocument, time_secs: f32) -> WaterDrawData {
    WaterDrawData {
        is_ocean: doc.is_ocean,
        level_y: doc.level_y,
        center_xz: doc.center_xz,
        half_extents_xz: doc.half_extents_xz,
        time_secs,
        wave_amplitude: doc.wave_amplitude,
        wave_wavelength: doc.wave_wavelength,
        wave_speed: doc.wave_speed,
        deep_color: doc.deep_color,
        shallow_color: doc.shallow_color,
        absorption: doc.absorption,
        foam_depth_m: doc.foam_depth_m,
        grid_subdiv: DEFAULT_WATER_GRID_SUBDIV,
    }
}

/// Builds GPU compute grass/foliage scatter parameters around `focus_xz` (`0..120m`)
/// with dynamic `[x, y, z, radius]` bending spheres capped to [`MAX_FOLIAGE_BENDERS`].
pub fn build_foliage_draw_data(
    terrain: &TerrainDocument,
    focus_xz: [f32; 2],
    time_secs: f32,
    mut benders: Vec<[f32; 4]>,
) -> FoliageDrawData {
    benders.truncate(MAX_FOLIAGE_BENDERS);
    FoliageDrawData {
        center_xz: focus_xz,
        ground_y: terrain.origin[1],
        time_secs,
        benders,
        ..FoliageDrawData::default()
    }
}
