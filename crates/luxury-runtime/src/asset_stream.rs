//! Asynchronous background 3D asset decoding and mipmap pre-generation
//! backed by [`luxury_core::JobPool`]. Workers decode and precompute off the
//! main thread; completed assets commit deterministically on frame boundaries.
use crate::scene3d_meshes::ModelRenderCache;
use luxury_core::{JobPool, TaskHandle};
use luxury_render::{MipLevel, SpriteTexture, generate_srgb_mipmaps};
use luxury_scene::{GltfError, ModelAsset, Uuid, load_gltf_with};
use std::{collections::HashMap, sync::Arc};

/// Lifecycle state of an asynchronously streamed 3D model asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetLoadState {
    Unloaded,
    Loading,
    Ready,
    Failed(String),
}

/// One pre-decoded texture and its pre-generated linear-light sRGB mipmap chain.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamedTexture {
    pub image_index: usize,
    pub texture_id: u64,
    pub texture: Arc<SpriteTexture>,
    pub mips: Arc<Vec<MipLevel>>,
}

/// Completed background decode + mipmap payload ready for main-thread commit.
#[derive(Debug)]
pub struct StreamedModel {
    pub asset: ModelAsset,
    pub textures: Vec<StreamedTexture>,
}

/// Manages background 3D asset loading/prewarming jobs and preserves the last
/// known-good [`StreamedModel`] whenever a reload fails.
#[derive(Default)]
pub struct AssetStreamQueue {
    states: HashMap<Uuid, AssetLoadState>,
    ready: HashMap<Uuid, Arc<StreamedModel>>,
    pending: HashMap<Uuid, TaskHandle<Result<StreamedModel, String>>>,
}

impl AssetStreamQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self, id: Uuid) -> &AssetLoadState {
        self.states.get(&id).unwrap_or(&AssetLoadState::Unloaded)
    }

    pub fn ready_model(&self, id: Uuid) -> Option<Arc<StreamedModel>> {
        self.ready.get(&id).cloned()
    }

    /// Prewarms an already-loaded [`ModelAsset`]'s textures and sRGB mipmaps
    /// asynchronously on [`JobPool::global`].
    pub fn request_model_prewarm(&mut self, asset: ModelAsset) {
        let id = asset.id;
        self.states.insert(id, AssetLoadState::Loading);
        let handle = JobPool::global().spawn(move || Ok(prewarm_model_textures(asset)));
        self.pending.insert(id, handle);
    }

    /// Parses, validates, and precomputes mipmaps for glTF JSON/GLB bytes and
    /// referenced external buffers asynchronously on [`JobPool::global`].
    pub fn request_gltf_bytes(
        &mut self,
        id: Uuid,
        path: String,
        gltf_bytes: Vec<u8>,
        external_buffers: HashMap<String, Vec<u8>>,
    ) {
        self.states.insert(id, AssetLoadState::Loading);
        let handle = JobPool::global().spawn(move || {
            let model = load_gltf_with(&gltf_bytes, |uri| {
                external_buffers
                    .get(uri)
                    .cloned()
                    .ok_or_else(|| GltfError::Io(format!("missing external buffer: {uri}")))
            })
            .map_err(|e| format!("{e}"))?;
            Ok(prewarm_model_textures(ModelAsset { id, path, model }))
        });
        self.pending.insert(id, handle);
    }

    /// Polls finished background asset jobs non-blockingly at a frame boundary,
    /// committing newly ready models and mipmaps into `cache`. On reload
    /// failure, any previously ready model remains preserved.
    pub fn poll_ready(&mut self, cache: &mut ModelRenderCache) -> Vec<Uuid> {
        let finished_ids: Vec<Uuid> = self
            .pending
            .iter()
            .filter_map(|(id, h)| h.is_ready().then_some(*id))
            .collect();
        let mut updated = Vec::new();
        for id in finished_ids {
            let Some(handle) = self.pending.remove(&id) else {
                continue;
            };
            match handle.join() {
                Ok(streamed) => {
                    for tex in &streamed.textures {
                        cache.install_streamed_texture(
                            id,
                            tex.image_index,
                            tex.texture_id,
                            Arc::clone(&tex.texture),
                            Arc::clone(&tex.mips),
                        );
                    }
                    self.ready.insert(id, Arc::new(streamed));
                    self.states.insert(id, AssetLoadState::Ready);
                    updated.push(id);
                }
                Err(error) => {
                    self.states.insert(id, AssetLoadState::Failed(error));
                }
            }
        }
        updated
    }
}

fn prewarm_model_textures(asset: ModelAsset) -> StreamedModel {
    let textures = asset
        .model
        .images
        .iter()
        .enumerate()
        .map(|(image_index, image)| {
            let texture_id = stable_texture_key(asset.id, image_index as u64);
            let texture = Arc::new(SpriteTexture {
                width: image.width,
                height: image.height,
                rgba: image.rgba.clone(),
            });
            let mips = Arc::new(generate_srgb_mipmaps(
                image.width,
                image.height,
                &image.rgba,
            ));
            StreamedTexture {
                image_index,
                texture_id,
                texture,
                mips,
            }
        })
        .collect();
    StreamedModel { asset, textures }
}

fn stable_texture_key(asset_id: Uuid, index: u64) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in asset_id
        .as_u128()
        .to_le_bytes()
        .into_iter()
        .chain(index.to_le_bytes())
        .chain(0x7465_7874u64.to_le_bytes())
    {
        h ^= u64::from(byte);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    if h <= 1 { h + 2 } else { h }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{thread, time::Duration};

    fn minimal_gltf_and_bin() -> (Vec<u8>, HashMap<String, Vec<u8>>) {
        let mut bin = Vec::new();
        for v in [
            0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, // positions
            0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, // normals
            0.0, 0.0, 1.0, 0.0, 0.0, 1.0, // uvs
        ] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        for i in [0u16, 1, 2] {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        let doc = serde_json::json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "mesh": 0 }],
            "meshes": [{
                "primitives": [{
                    "mode": 4,
                    "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
                    "indices": 3
                }]
            }],
            "buffers": [{ "uri": "tri.bin", "byteLength": bin.len() }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 36, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 72, "byteLength": 24 },
                { "buffer": 0, "byteOffset": 96, "byteLength": 6 }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
                { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" },
                { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" },
                { "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" }
            ]
        });
        let mut buffers = HashMap::new();
        buffers.insert("tri.bin".to_owned(), bin);
        (serde_json::to_vec(&doc).unwrap(), buffers)
    }

    #[test]
    fn streams_gltf_on_background_workers_and_preserves_last_good_on_reload_error() {
        let mut queue = AssetStreamQueue::new();
        let mut cache = ModelRenderCache::new();
        let id = Uuid::from_u128(42);
        assert_eq!(queue.state(id), &AssetLoadState::Unloaded);

        let (gltf_bytes, buffers) = minimal_gltf_and_bin();
        queue.request_gltf_bytes(id, "assets/tri.gltf".into(), gltf_bytes, buffers);
        for _ in 0..200 {
            if !queue.poll_ready(&mut cache).is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(queue.state(id), &AssetLoadState::Ready);
        assert!(queue.ready_model(id).is_some());

        // Broken reload must record Failed(_) while preserving the working ready asset.
        queue.request_gltf_bytes(
            id,
            "assets/tri.gltf".into(),
            b"{bad".to_vec(),
            HashMap::new(),
        );
        for _ in 0..200 {
            if matches!(queue.state(id), AssetLoadState::Failed(_)) {
                break;
            }
            let _ = queue.poll_ready(&mut cache);
            thread::sleep(Duration::from_millis(2));
        }
        assert!(matches!(queue.state(id), AssetLoadState::Failed(_)));
        assert!(
            queue.ready_model(id).is_some(),
            "last valid streamed model must be preserved when reload fails"
        );
    }
}
