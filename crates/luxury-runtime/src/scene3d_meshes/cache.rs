use super::*;
use pose::{node_bounds, subtree};

#[derive(Debug, Clone)]
pub(super) struct CachedTextureEntry {
    texture_id: u64,
    texture: Arc<SpriteTexture>,
    texture_mips: Arc<Vec<MipLevel>>,
}

/// Resident CPU cache of local-space primitives, textures, and rest-pose
/// node bounds for [`ModelAsset`]s, avoiding per-frame cloning and CPU vertex
/// rebuilds for rigid meshes.
#[derive(Debug)]
pub struct ModelRenderCache {
    node_bounds: HashMap<(Uuid, usize), Option<[Vec3; 2]>>,
    subtrees: HashMap<(Uuid, usize), Vec<usize>>,
    primitives: HashMap<(Uuid, usize, usize), CachedPrimitive>,
    textures: HashMap<(Uuid, usize), CachedTextureEntry>,
    white_texture: Arc<SpriteTexture>,
}

#[derive(Debug, Clone)]
pub(super) struct CachedPrimitive {
    pub(super) geometry_id: u64,
    pub(super) texture_id: u64,
    pub(super) local_mesh: Arc<MeshDraw>,
    pub(super) local_bounds: [[f32; 3]; 2],
    pub(super) texture: Arc<SpriteTexture>,
    pub(super) texture_mips: Option<Arc<Vec<MipLevel>>>,
    pub(super) skin_vertices: Option<Arc<Vec<SkinVertex>>>,
    pub(super) material: Option<Arc<PbrMaterialTextures>>,
}

impl Default for ModelRenderCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ModelRenderCache {
    pub fn new() -> Self {
        Self {
            node_bounds: HashMap::new(),
            subtrees: HashMap::new(),
            primitives: HashMap::new(),
            textures: HashMap::new(),
            white_texture: Arc::new(SpriteTexture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            }),
        }
    }

    /// Installs an already-decoded and mipmapped texture from a background
    /// asset stream job without recomputing mipmaps on the main thread.
    pub fn install_streamed_texture(
        &mut self,
        asset_id: Uuid,
        image_index: usize,
        texture_id: u64,
        texture: Arc<SpriteTexture>,
        texture_mips: Arc<Vec<MipLevel>>,
    ) {
        self.textures.insert(
            (asset_id, image_index),
            CachedTextureEntry {
                texture_id,
                texture,
                texture_mips,
            },
        );
    }

    /// Evicts all cached primitives, textures, node bounds, and subtrees belonging
    /// to `asset_id` and returns the invalidated GPU `(geometry_ids, texture_ids)`.
    /// Callers pass those IDs to `Renderer::invalidate_cached_assets` after hot-reload.
    pub fn invalidate_asset(&mut self, asset_id: Uuid) -> (Vec<u64>, Vec<u64>) {
        let mut geom_ids = Vec::new();
        let mut tex_ids = Vec::new();
        self.node_bounds.retain(|(id, _), _| *id != asset_id);
        self.subtrees.retain(|(id, _), _| *id != asset_id);
        self.primitives.retain(|(id, _, _), prim| {
            if *id == asset_id {
                geom_ids.push(prim.geometry_id);
                tex_ids.push(prim.texture_id);
                false
            } else {
                true
            }
        });
        self.textures.retain(|(id, _), tex| {
            if *id == asset_id {
                tex_ids.push(tex.texture_id);
                false
            } else {
                true
            }
        });
        geom_ids.sort_unstable();
        geom_ids.dedup();
        tex_ids.sort_unstable();
        tex_ids.dedup();
        (geom_ids, tex_ids)
    }

    /// Pre-computes sRGB mipmap chains for all uncached textures in `models`
    /// in parallel across all logical CPU cores via [`parallel_scope_map`].
    pub fn prewarm(&mut self, models: &[ModelAsset]) {
        let mut pending: Vec<(Uuid, usize, u64, &luxury_scene::StaticModel)> = Vec::new();
        for asset in models {
            for idx in 0..asset.model.images.len() {
                let key = (asset.id, idx);
                if !self.textures.contains_key(&key)
                    && !pending
                        .iter()
                        .any(|(a, i, _, _)| *a == asset.id && *i == idx)
                {
                    let tid = stable_key(asset.id, idx as u64, 0x7465_7874);
                    pending.push((asset.id, idx, tid, &asset.model));
                }
            }
        }
        if pending.is_empty() {
            return;
        }
        let prepared = parallel_scope_map(&pending, 1, |_, &(asset_id, idx, tid, model)| {
            let image = &model.images[idx];
            let tex = Arc::new(SpriteTexture {
                width: image.width,
                height: image.height,
                rgba: image.rgba.clone(),
            });
            let mips = Arc::new(generate_srgb_mipmaps(
                image.width,
                image.height,
                &image.rgba,
            ));
            (asset_id, idx, tid, tex, mips)
        });
        for (asset_id, idx, tid, tex, mips) in prepared {
            self.textures.insert(
                (asset_id, idx),
                CachedTextureEntry {
                    texture_id: tid,
                    texture: tex,
                    texture_mips: mips,
                },
            );
        }
    }

    pub(super) fn cached_bounds(
        &mut self,
        asset_id: Uuid,
        model: &luxury_scene::StaticModel,
        node: usize,
    ) -> Option<[Vec3; 2]> {
        if let Some(&bounds) = self.node_bounds.get(&(asset_id, node)) {
            return bounds;
        }
        let bounds = node_bounds(model, node);
        self.node_bounds.insert((asset_id, node), bounds);
        bounds
    }

    pub(super) fn cached_subtree(
        &mut self,
        asset_id: Uuid,
        model: &luxury_scene::StaticModel,
        node: usize,
    ) -> Vec<usize> {
        if let Some(order) = self.subtrees.get(&(asset_id, node)) {
            return order.clone();
        }
        let order = subtree(model, node);
        self.subtrees.insert((asset_id, node), order.clone());
        order
    }

    fn resolve_cached_image(
        &mut self,
        asset_id: Uuid,
        model: &luxury_scene::StaticModel,
        index: usize,
    ) -> Result<CachedTextureEntry, MeshBindError> {
        if let Some(entry) = self.textures.get(&(asset_id, index)) {
            return Ok(entry.clone());
        }
        let image = model.images.get(index).ok_or(MeshBindError::MissingImage {
            asset: asset_id,
            image: index,
        })?;
        let tid = stable_key(asset_id, index as u64, 0x7465_7874);
        let tex = Arc::new(SpriteTexture {
            width: image.width,
            height: image.height,
            rgba: image.rgba.clone(),
        });
        let mips = Arc::new(generate_srgb_mipmaps(
            image.width,
            image.height,
            &image.rgba,
        ));
        let entry = CachedTextureEntry {
            texture_id: tid,
            texture: tex,
            texture_mips: mips,
        };
        self.textures.insert((asset_id, index), entry.clone());
        Ok(entry)
    }

    pub(super) fn cached_primitive(
        &mut self,
        asset_id: Uuid,
        model: &luxury_scene::StaticModel,
        current: usize,
        mesh_index: usize,
        prim_index: usize,
    ) -> Result<CachedPrimitive, MeshBindError> {
        let key = (asset_id, current, prim_index);
        if let Some(cached) = self.primitives.get(&key) {
            return Ok(cached.clone());
        }
        let primitive = &model.meshes[mesh_index].primitives[prim_index];
        let (texture_id, texture, texture_mips) = match primitive.base_color {
            Some(index) => {
                let entry = self.resolve_cached_image(asset_id, model, index)?;
                (entry.texture_id, entry.texture, Some(entry.texture_mips))
            }
            None => (1u64, Arc::clone(&self.white_texture), None),
        };

        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        let vertices: Vec<MeshVertex> = primitive
            .positions
            .iter()
            .zip(&primitive.normals)
            .zip(&primitive.tangents)
            .zip(&primitive.uvs)
            .map(|(((position, normal), tangent), uv)| {
                min = min.min(*position);
                max = max.max(*position);
                MeshVertex {
                    world: position.to_array(),
                    normal: normal.to_array(),
                    tangent: *tangent,
                    uv: *uv,
                    base_color: primitive.base_color_factor,
                    metallic: primitive.metallic,
                    roughness: primitive.roughness,
                }
            })
            .collect();
        let draw = MeshDraw {
            vertices,
            indices: primitive.indices.clone(),
        };
        draw.validate()
            .map_err(|_| MeshBindError::NodeWithoutMesh {
                asset: asset_id,
                node: current,
            })?;
        let skin_vertices = primitive.skin.as_ref().map(|sw| {
            Arc::new(
                sw.joints
                    .iter()
                    .zip(&sw.weights)
                    .map(|(&joints, &weights)| SkinVertex { joints, weights })
                    .collect::<Vec<_>>(),
            )
        });
        let has_pbr = primitive.normal_texture.is_some()
            || primitive.metallic_roughness_texture.is_some()
            || primitive.occlusion_texture.is_some()
            || primitive.emissive_texture.is_some()
            || primitive.emissive_factor != [0.0; 3];
        let material = if has_pbr {
            let (normal_id, normal) = match primitive.normal_texture {
                Some(idx) => {
                    let e = self.resolve_cached_image(asset_id, model, idx)?;
                    (e.texture_id, Some(e.texture))
                }
                None => (0, None),
            };
            let (metallic_roughness_id, metallic_roughness) =
                match primitive.metallic_roughness_texture {
                    Some(idx) => {
                        let e = self.resolve_cached_image(asset_id, model, idx)?;
                        (e.texture_id, Some(e.texture))
                    }
                    None => (0, None),
                };
            let (occlusion_id, occlusion) = match primitive.occlusion_texture {
                Some(idx) => {
                    let e = self.resolve_cached_image(asset_id, model, idx)?;
                    (e.texture_id, Some(e.texture))
                }
                None => (0, None),
            };
            let (emissive_id, emissive) = match primitive.emissive_texture {
                Some(idx) => {
                    let e = self.resolve_cached_image(asset_id, model, idx)?;
                    (e.texture_id, Some(e.texture))
                }
                None => (0, None),
            };
            Some(Arc::new(PbrMaterialTextures {
                normal_id,
                normal,
                normal_scale: primitive.normal_scale,
                metallic_roughness_id,
                metallic_roughness,
                occlusion_id,
                occlusion,
                occlusion_strength: primitive.occlusion_strength,
                emissive_id,
                emissive,
                emissive_factor: primitive.emissive_factor,
            }))
        } else {
            None
        };
        let geometry_id = stable_key(asset_id, current as u64, prim_index as u64);
        let cached = CachedPrimitive {
            geometry_id,
            texture_id,
            local_mesh: Arc::new(draw),
            local_bounds: [min.to_array(), max.to_array()],
            texture,
            texture_mips,
            skin_vertices,
            material,
        };
        self.primitives.insert(key, cached.clone());
        Ok(cached)
    }
}

pub(super) fn stable_key(asset_id: Uuid, a: u64, b: u64) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in asset_id
        .as_u128()
        .to_le_bytes()
        .into_iter()
        .chain(a.to_le_bytes())
        .chain(b.to_le_bytes())
    {
        h ^= u64::from(byte);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    if h <= 1 { h + 2 } else { h }
}
