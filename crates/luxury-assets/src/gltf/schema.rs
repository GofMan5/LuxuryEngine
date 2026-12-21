//! glTF 2.0 JSON index DTOs and subset diagnostics.
use super::{GltfError, MAX_ANIMATIONS, MAX_SKINS};
use serde::Deserialize;

// ---------------------------------------------------------------- JSON index

#[derive(Deserialize)]
pub(super) struct JsonIndex {
    pub(super) asset: Asset,
    #[serde(default, rename = "extensionsUsed")]
    pub(super) extensions_used: Vec<String>,
    #[serde(default, rename = "extensionsRequired")]
    pub(super) extensions_required: Vec<String>,
    #[serde(default)]
    pub(super) scenes: Vec<Scene>,
    pub(super) scene: Option<usize>,
    #[serde(default)]
    pub(super) nodes: Vec<JsonNode>,
    #[serde(default)]
    pub(super) meshes: Vec<JsonMesh>,
    #[serde(default)]
    pub(super) materials: Vec<JsonMaterial>,
    #[serde(default)]
    pub(super) textures: Vec<JsonTexture>,
    #[serde(default)]
    pub(super) images: Vec<JsonImage>,
    #[serde(default)]
    pub(super) buffers: Vec<JsonBuffer>,
    #[serde(default, rename = "bufferViews")]
    pub(super) buffer_views: Vec<JsonBufferView>,
    #[serde(default)]
    pub(super) accessors: Vec<JsonAccessor>,
    #[serde(default)]
    pub(super) skins: Vec<JsonSkin>,
    #[serde(default)]
    pub(super) animations: Vec<JsonAnimation>,
    // Known-but-unsupported top-level tables: their presence is diagnosed.
    #[serde(default)]
    cameras: Vec<serde_json::Value>,
}

/// `animations[]`: channels over node properties, each with a sampler.
#[derive(Deserialize)]
pub(super) struct JsonAnimation {
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) channels: Vec<JsonChannel>,
    #[serde(default)]
    pub(super) samplers: Vec<JsonSampler>,
}

#[derive(Deserialize)]
pub(super) struct JsonChannel {
    pub(super) sampler: usize,
    pub(super) target: JsonChannelTarget,
}

#[derive(Deserialize)]
pub(super) struct JsonChannelTarget {
    pub(super) node: usize,
    pub(super) path: String,
}

#[derive(Deserialize)]
pub(super) struct JsonSampler {
    pub(super) input: usize,
    pub(super) output: usize,
    pub(super) interpolation: Option<String>,
}

/// `skins[]`: joint nodes and (optionally) their inverse bind matrices.
/// `skeleton` (a common root) is ignored: the bind pose needs only the
/// joints; unknown fields are not diagnosed on this table.
#[derive(Deserialize)]
pub(super) struct JsonSkin {
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) joints: Vec<usize>,
    #[serde(rename = "inverseBindMatrices")]
    pub(super) inverse_bind_matrices: Option<usize>,
}

#[derive(Deserialize)]
pub(super) struct Asset {
    pub(super) version: String,
}

#[derive(Deserialize)]
pub(super) struct Scene {
    #[serde(default)]
    pub(super) nodes: Vec<usize>,
}

#[derive(Deserialize)]
pub(super) struct JsonNode {
    pub(super) name: Option<String>,
    pub(super) mesh: Option<usize>,
    #[serde(default)]
    pub(super) children: Vec<usize>,
    pub(super) translation: Option<[f32; 3]>,
    pub(super) rotation: Option<[f32; 4]>,
    pub(super) scale: Option<[f32; 3]>,
    pub(super) matrix: Option<[f32; 16]>,
    pub(super) skin: Option<usize>,
    #[serde(default)]
    pub(super) extensions: serde_json::Map<String, serde_json::Value>,
}

#[derive(Deserialize)]
pub(super) struct JsonMesh {
    pub(super) name: Option<String>,
    pub(super) primitives: Vec<JsonPrimitive>,
    #[serde(default)]
    pub(super) weights: Vec<f32>,
}

#[derive(Deserialize)]
pub(super) struct JsonPrimitive {
    pub(super) mode: Option<u32>,
    pub(super) attributes: std::collections::BTreeMap<String, usize>,
    pub(super) indices: Option<usize>,
    pub(super) material: Option<usize>,
    #[serde(default)]
    pub(super) targets: Vec<serde_json::Value>,
    #[serde(default)]
    pub(super) extensions: serde_json::Map<String, serde_json::Value>,
}

#[derive(Deserialize)]
pub(super) struct JsonMaterial {
    #[serde(rename = "pbrMetallicRoughness")]
    pub(super) pbr_metallic_roughness: Option<PbrMetallicRoughness>,
    #[serde(rename = "normalTexture")]
    pub(super) normal_texture: Option<NormalTextureInfo>,
    #[serde(rename = "occlusionTexture")]
    pub(super) occlusion_texture: Option<OcclusionTextureInfo>,
    #[serde(rename = "emissiveTexture")]
    pub(super) emissive_texture: Option<TextureInfo>,
    #[serde(rename = "emissiveFactor")]
    pub(super) emissive_factor: Option<[f32; 3]>,
}

#[derive(Deserialize)]
pub(super) struct PbrMetallicRoughness {
    #[serde(rename = "baseColorTexture")]
    pub(super) base_color_texture: Option<TextureInfo>,
    #[serde(rename = "baseColorFactor")]
    pub(super) base_color_factor: Option<[f32; 4]>,
    #[serde(rename = "metallicFactor")]
    pub(super) metallic_factor: Option<f32>,
    #[serde(rename = "roughnessFactor")]
    pub(super) roughness_factor: Option<f32>,
    #[serde(rename = "metallicRoughnessTexture")]
    pub(super) metallic_roughness_texture: Option<TextureInfo>,
}

#[derive(Deserialize)]
pub(super) struct NormalTextureInfo {
    pub(super) index: usize,
    pub(super) scale: Option<f32>,
}

#[derive(Deserialize)]
pub(super) struct OcclusionTextureInfo {
    pub(super) index: usize,
    pub(super) strength: Option<f32>,
}

#[derive(Deserialize)]
pub(super) struct TextureInfo {
    pub(super) index: usize,
}

#[derive(Deserialize)]
pub(super) struct JsonTexture {
    pub(super) source: Option<usize>,
    #[serde(default)]
    pub(super) extensions: serde_json::Map<String, serde_json::Value>,
}

#[derive(Deserialize)]
pub(super) struct JsonImage {
    pub(super) uri: Option<String>,
    #[serde(rename = "bufferView")]
    pub(super) buffer_view: Option<usize>,
    #[serde(rename = "mimeType")]
    pub(super) mime_type: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct JsonBuffer {
    pub(super) uri: Option<String>,
    #[serde(rename = "byteLength")]
    pub(super) byte_length: usize,
}

#[derive(Deserialize)]
pub(super) struct JsonBufferView {
    pub(super) buffer: usize,
    #[serde(default, rename = "byteOffset")]
    pub(super) byte_offset: usize,
    #[serde(rename = "byteLength")]
    pub(super) byte_length: usize,
}

#[derive(Deserialize)]
pub(super) struct JsonAccessor {
    #[serde(rename = "bufferView")]
    pub(super) buffer_view: Option<usize>,
    #[serde(default, rename = "byteOffset")]
    pub(super) byte_offset: usize,
    #[serde(rename = "componentType")]
    pub(super) component_type: u32,
    pub(super) count: usize,
    #[serde(rename = "type")]
    pub(super) kind: String,
    #[serde(default)]
    pub(super) sparse: Option<serde_json::Value>,
}

pub(super) const FLOAT: u32 = 5126;
pub(super) const UNSIGNED_BYTE: u32 = 5121;
pub(super) const UNSIGNED_SHORT: u32 = 5123;
pub(super) const UNSIGNED_INT: u32 = 5125;

pub(super) fn malformed(what: &'static str) -> GltfError {
    GltfError::Malformed(what)
}

/// Rejects everything the static subset does not import, naming the field.
pub(super) fn diagnose(index: &JsonIndex) -> Result<(), GltfError> {
    for ext in &index.extensions_used {
        if ext.eq_ignore_ascii_case("KHR_draco_mesh_compression") {
            return Err(GltfError::Unsupported("KHR_draco_mesh_compression"));
        }
    }
    if let Some(required) = index.extensions_required.first() {
        return Err(GltfError::Unsupported(match required.as_str() {
            "KHR_materials_unlit" => "extensionsRequired KHR_materials_unlit",
            "KHR_texture_transform" => "extensionsRequired KHR_texture_transform",
            "KHR_mesh_quantization" => "extensionsRequired KHR_mesh_quantization",
            _ => "extensionsRequired (no extension is imported)",
        }));
    }
    if index.skins.len() > MAX_SKINS {
        return Err(GltfError::TooLarge("skins"));
    }
    if index.animations.len() > MAX_ANIMATIONS {
        return Err(GltfError::TooLarge("animations"));
    }
    if !index.cameras.is_empty() {
        return Err(GltfError::Unsupported("cameras"));
    }
    Ok(())
}
