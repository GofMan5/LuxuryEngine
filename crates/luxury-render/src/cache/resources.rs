use super::*;

impl GpuRenderCache {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn get_or_upload_texture_view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: u64,
        texture: &SpriteTexture,
        is_srgb: bool,
        precomputed_mips: Option<&[MipLevel]>,
        remaining_budget: &mut Option<usize>,
        uploaded_any: &mut bool,
    ) -> (wgpu::TextureView, bool) {
        if let Some(view) = self.mesh_texture_views.get(&(key, is_srgb)) {
            self.vram_governor.touch((key, is_srgb), self.frame_index);
            return (view.clone(), true);
        }
        let cost = texture.rgba.len();
        if let Some(budget) = remaining_budget
            && *uploaded_any
            && cost > *budget
        {
            return (self.placeholder_view(device, queue), false);
        }
        let mip_count = texture.width.max(texture.height).ilog2() + 1;
        let vram_bytes = ((cost as u64) * 4) / 3;
        let evicted = self.vram_governor.collect_evictions(
            self.frame_index,
            vram_bytes,
            MAX_CACHED_TEXTURES * 2,
        );
        if !evicted.is_empty() {
            for ev_key in evicted {
                self.mesh_texture_views.remove(&ev_key);
            }
            self.mesh_textures.clear();
            self.bindless.clear_after_eviction();
        }
        if self.mesh_texture_views.len() >= MAX_CACHED_TEXTURES * 2 {
            self.mesh_texture_views.clear();
            self.mesh_textures.clear();
            self.bindless.clear_after_eviction();
        }
        let format = if is_srgb {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let gpu_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(if is_srgb {
                "Mesh sRGB RGBA8 mipmapped (cached)"
            } else {
                "Mesh linear RGBA8 mipmapped (cached)"
            }),
            size: wgpu::Extent3d {
                width: texture.width,
                height: texture.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: mip_count,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let valid_precomputed = precomputed_mips.filter(|levels| {
            levels.len() == mip_count as usize
                && levels
                    .first()
                    .is_some_and(|l| l.width == texture.width && l.height == texture.height)
        });
        let owned_mips;
        let mip_levels: &[MipLevel] = if let Some(levels) = valid_precomputed {
            levels
        } else {
            owned_mips = if is_srgb {
                generate_srgb_mipmaps(texture.width, texture.height, &texture.rgba)
            } else {
                generate_linear_mipmaps(texture.width, texture.height, &texture.rgba)
            };
            &owned_mips
        };
        for (level, mip) in mip_levels.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &gpu_texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &mip.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(mip.width * 4),
                    rows_per_image: Some(mip.height),
                },
                wgpu::Extent3d {
                    width: mip.width,
                    height: mip.height,
                    depth_or_array_layers: 1,
                },
            );
        }
        let view = gpu_texture.create_view(&Default::default());
        self.mesh_texture_views.insert((key, is_srgb), view.clone());
        self.vram_governor
            .register((key, is_srgb), vram_bytes, self.frame_index);
        *uploaded_any = true;
        if let Some(budget) = remaining_budget {
            *budget = budget.saturating_sub(cost);
        }
        (view, true)
    }

    fn placeholder_view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> wgpu::TextureView {
        if let Some(view) = &self.placeholder_view {
            return view.clone();
        }
        let view = create_solid_1x1_texture(
            device,
            queue,
            "Mesh placeholder 1x1",
            wgpu::TextureFormat::Rgba8UnormSrgb,
            &[200, 200, 200, 255],
        );
        self.placeholder_view = Some(view.clone());
        view
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn get_or_upload_pbr_material_budgeted(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        base_tex_id: u64,
        base_tex: &SpriteTexture,
        precomputed_mips: Option<&[MipLevel]>,
        material: Option<&PbrMaterialTextures>,
        remaining_budget: &mut Option<usize>,
        uploaded_any: &mut bool,
    ) -> CachedTexture {
        let cache_key = match material {
            Some(pbr) => pbr.cache_key(base_tex_id),
            None => base_tex_id.wrapping_mul(0x9e37_79b9_7f4a_7c15),
        };
        if let Some(cached) = self.mesh_textures.get(&cache_key) {
            return cached.clone();
        }

        let (base_view, base_ok) = self.get_or_upload_texture_view(
            device,
            queue,
            base_tex_id,
            base_tex,
            true,
            precomputed_mips,
            remaining_budget,
            uploaded_any,
        );

        let (normal_view, normal_ok) =
            match material.and_then(|m| m.normal.as_deref().map(|tex| (m.normal_id, tex))) {
                Some((id, tex)) => self.get_or_upload_texture_view(
                    device,
                    queue,
                    id,
                    tex,
                    false,
                    None,
                    remaining_budget,
                    uploaded_any,
                ),
                None => (self.default_normal_view.clone(), true),
            };

        let (mr_view, mr_ok) = match material.and_then(|m| {
            m.metallic_roughness
                .as_deref()
                .map(|tex| (m.metallic_roughness_id, tex))
        }) {
            Some((id, tex)) => self.get_or_upload_texture_view(
                device,
                queue,
                id,
                tex,
                false,
                None,
                remaining_budget,
                uploaded_any,
            ),
            None => (self.default_white_linear_view.clone(), true),
        };

        let (ao_view, ao_ok) =
            match material.and_then(|m| m.occlusion.as_deref().map(|tex| (m.occlusion_id, tex))) {
                Some((id, tex)) => self.get_or_upload_texture_view(
                    device,
                    queue,
                    id,
                    tex,
                    false,
                    None,
                    remaining_budget,
                    uploaded_any,
                ),
                None => (self.default_white_linear_view.clone(), true),
            };

        let (emissive_view, emissive_ok) =
            match material.and_then(|m| m.emissive.as_deref().map(|tex| (m.emissive_id, tex))) {
                Some((id, tex)) => self.get_or_upload_texture_view(
                    device,
                    queue,
                    id,
                    tex,
                    true,
                    None,
                    remaining_budget,
                    uploaded_any,
                ),
                None => (self.default_emissive_view.clone(), true),
            };

        let params_buf = match material {
            Some(pbr) => device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Mesh PBR material params"),
                contents: &pbr.params_bytes(),
                usage: wgpu::BufferUsages::UNIFORM,
            }),
            None => self.default_material_params_buffer.clone(),
        };

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Mesh PBR material bind group"),
            layout: &self.mesh_texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&base_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.mesh_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&normal_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&mr_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&ao_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&emissive_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: params_buf.as_entire_binding(),
                },
            ],
        });
        let entry = CachedTexture { bind_group };
        let fully_uploaded = base_ok && normal_ok && mr_ok && ao_ok && emissive_ok;
        if fully_uploaded {
            if self.mesh_textures.len() >= MAX_CACHED_TEXTURES {
                self.mesh_textures.clear();
            }
            self.mesh_textures.insert(cache_key, entry.clone());
        }
        entry
    }

    fn upload_ephemeral_mesh_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &SpriteTexture,
    ) -> CachedTexture {
        let key = hash_texture_content(texture);
        let mut no_budget = None;
        let mut uploaded = false;
        self.get_or_upload_pbr_material_budgeted(
            device,
            queue,
            key,
            texture,
            None,
            None,
            &mut no_budget,
            &mut uploaded,
        )
    }

    pub(super) fn get_or_upload_static_geometry(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        geometry_id: u64,
        draw: &MeshDraw,
    ) -> CachedGeometry {
        if let Some(cached) = self.mesh_geometries.get(&geometry_id) {
            return cached.clone();
        }
        while self.mesh_geometries.len() >= MAX_CACHED_GEOMETRIES {
            if let Some(evicted_id) = self.geometry_lru.pop_front() {
                if let Some(old) = self.mesh_geometries.remove(&evicted_id) {
                    self.geometry_arena
                        .free_deferred(&old.vertices, self.frame_index);
                    self.geometry_arena
                        .free_deferred(&old.indices, self.frame_index);
                }
            } else {
                self.mesh_geometries.clear();
                break;
            }
        }
        self.vertex_scratch.clear();
        draw.write_vertex_bytes(&mut self.vertex_scratch);
        let vertices =
            self.geometry_arena
                .allocate_and_upload(device, queue, &self.vertex_scratch, 16);
        self.index_scratch.clear();
        draw.write_index_bytes(&mut self.index_scratch);
        let indices =
            self.geometry_arena
                .allocate_and_upload(device, queue, &self.index_scratch, 4);
        let mut bmin = [f32::INFINITY; 3];
        let mut bmax = [f32::NEG_INFINITY; 3];
        for v in &draw.vertices {
            for k in 0..3 {
                bmin[k] = bmin[k].min(v.world[k]);
                bmax[k] = bmax[k].max(v.world[k]);
            }
        }
        let local_bounds = if bmin[0].is_finite() && bmax[0].is_finite() {
            [bmin, bmax]
        } else {
            [[0.0; 3]; 2]
        };
        let entry = CachedGeometry {
            vertices,
            indices,
            index_count: draw.indices.len() as u32,
            local_bounds,
        };
        self.geometry_lru.push_back(geometry_id);
        self.mesh_geometries.insert(geometry_id, entry.clone());
        entry
    }

    fn get_or_upload_skin_vertices(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        geometry_id: u64,
        skin_verts: &[SkinVertex],
    ) -> BufferSlice {
        if let Some(cached) = self.skin_vertex_buffers.get(&geometry_id) {
            return cached.clone();
        }
        if self.skin_vertex_buffers.len() >= MAX_CACHED_GEOMETRIES {
            for (_, old) in self.skin_vertex_buffers.drain() {
                self.geometry_arena.free_deferred(&old, self.frame_index);
            }
        }
        write_skin_vertex_bytes(skin_verts, &mut self.skin_vertex_scratch);
        let slice =
            self.geometry_arena
                .allocate_and_upload(device, queue, &self.skin_vertex_scratch, 16);
        self.skin_vertex_buffers.insert(geometry_id, slice.clone());
        slice
    }

    fn get_or_upload_dynamic_indices(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        geometry_id: u64,
        draw: &MeshDraw,
    ) -> CachedIndices {
        if let Some(cached) = self.dynamic_indices.get(&geometry_id) {
            return cached.clone();
        }
        if self.dynamic_indices.len() >= MAX_CACHED_GEOMETRIES {
            for (_, old) in self.dynamic_indices.drain() {
                self.geometry_arena
                    .free_deferred(&old.indices, self.frame_index);
            }
        }
        self.index_scratch.clear();
        draw.write_index_bytes(&mut self.index_scratch);
        let indices =
            self.geometry_arena
                .allocate_and_upload(device, queue, &self.index_scratch, 4);
        let entry = CachedIndices {
            indices,
            index_count: draw.indices.len() as u32,
        };
        self.dynamic_indices.insert(geometry_id, entry.clone());
        entry
    }

    pub(super) fn get_or_upload_sprite_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &SpriteTexture,
    ) -> wgpu::BindGroup {
        let key = hash_texture_content(texture);
        if let Some(group) = self.sprite_textures.get(&key) {
            return group.clone();
        }
        if self.sprite_textures.len() >= MAX_CACHED_TEXTURES {
            self.sprite_textures.clear();
        }
        let size = wgpu::Extent3d {
            width: texture.width,
            height: texture.height,
            depth_or_array_layers: 1,
        };
        let gpu_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Sprite sRGB RGBA8 (cached)"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            gpu_tex.as_image_copy(),
            &texture.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(texture.width * 4),
                rows_per_image: Some(texture.height),
            },
            size,
        );
        let view = gpu_tex.create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Sprite texture (cached)"),
            layout: &self.sprite_texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sprite_sampler),
                },
            ],
        });
        self.sprite_textures.insert(key, group.clone());
        group
    }

    pub(super) fn prepare_meshes(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        request: &FrameRequest<'_>,
    ) -> io::Result<Option<PreparedMeshPass>> {
        if request.meshes.is_empty() && request.mesh_instances.is_empty() {
            return Ok(None);
        }

        self.instance_scratch.clear();
        self.instance_scratch
            .reserve(request.mesh_instances.len() * MESH_INSTANCE_BYTES);
        self.dynamic_vertex_scratch.clear();
        self.skin_palette_scratch.clear();
        self.skinned_instance_scratch.clear();
        self.skinned_sort_scratch.clear();
        let mut prepared = std::mem::take(&mut self.prepared_mesh_scratch);
        prepared.clear();
        let mut occluder_candidates = std::mem::take(&mut self.occluder_candidates_scratch);
        occluder_candidates.clear();
        let mut out_instance_cursor = 0u32;
        let mut remaining_budget = request.texture_upload_budget;
        let mut uploaded_any = false;
        let PreparedMeshPass {
            static_groups,
            dynamic_draws,
            skinned_batches,
            cull_items,
            indirect_groups,
            occluders,
            ephemeral_buffers,
            bindless_active,
        } = &mut prepared;
        let use_bindless = self.bindless.is_supported() && request.meshes.is_empty();
        *bindless_active = use_bindless;

        if !request.mesh_instances.is_empty() {
            // Group static instances by geometry_id (bindless) or (geometry_id, material_key) (classic).
            self.group_lookup_scratch.clear();
            self.group_meta_scratch.clear();
            for bucket in &mut self.group_buckets_scratch {
                bucket.clear();
            }
            self.dynamic_idx_scratch.clear();
            self.skinned_idx_scratch.clear();

            for (idx, inst) in request.mesh_instances.iter().enumerate() {
                if !self.skip_instance_validation {
                    inst.validate()?;
                }
                if inst.skin_vertices.is_some() && inst.skin_matrices.is_some() {
                    self.skinned_idx_scratch.push(idx);
                } else if inst.dynamic_geometry {
                    self.dynamic_idx_scratch.push(idx);
                } else {
                    let key = if use_bindless {
                        (inst.geometry_id, 0)
                    } else {
                        let mat_key = match inst.material.as_deref() {
                            Some(pbr) => pbr.cache_key(inst.texture_id),
                            None => inst.texture_id.wrapping_mul(0x9e37_79b9_7f4a_7c15),
                        };
                        (inst.geometry_id, mat_key)
                    };
                    let slot = if let Some(&slot) = self.group_lookup_scratch.get(&key) {
                        slot
                    } else {
                        let slot = self.group_meta_scratch.len();
                        self.group_meta_scratch.push(key);
                        if slot >= self.group_buckets_scratch.len() {
                            self.group_buckets_scratch.push(Vec::new());
                        }
                        self.group_lookup_scratch.insert(key, slot);
                        slot
                    };
                    self.group_buckets_scratch[slot].push(idx);
                }
            }

            if use_bindless {
                self.prepare_static_groups_bindless(
                    device,
                    queue,
                    request,
                    &mut out_instance_cursor,
                    static_groups,
                    cull_items,
                    indirect_groups,
                    &mut occluder_candidates,
                    &mut remaining_budget,
                    &mut uploaded_any,
                );
            } else {
                let group_count = self.group_meta_scratch.len();
                self.group_order_scratch.clear();
                self.group_order_scratch.extend(0..group_count);
                if group_count > 1 {
                    let meta = &self.group_meta_scratch;
                    let buckets = &self.group_buckets_scratch;
                    let instances = request.mesh_instances;
                    // Keep occluder-sized groups FIRST to maximize hardware early-Z before
                    // shading small boxes/props, then sort by (geometry_id, mat_key) to
                    // minimize VB0/IB/BG1 switches across all passes.
                    self.group_order_scratch.sort_unstable_by_key(|&slot| {
                        let first_inst = &instances[buckets[slot][0]];
                        let bounds = first_inst.local_bounds.unwrap_or([[0.0; 3]; 2]);
                        let (wmin, wmax) = transform_local_aabb(bounds, &first_inst.model_matrix);
                        let ex = (wmax[0] - wmin[0]).max(0.0);
                        let ey = (wmax[1] - wmin[1]).max(0.0);
                        let ez = (wmax[2] - wmin[2]).max(0.0);
                        let is_occluder = ex * ey * ez >= 2.0 || ex.max(ey).max(ez) >= 3.0;
                        (!is_occluder, meta[slot])
                    });
                }
                for order_pos in 0..group_count {
                    let slot = self.group_order_scratch[order_pos];
                    let (geom_id, mat_key) = self.group_meta_scratch[slot];
                    let first_idx = self.group_buckets_scratch[slot][0];
                    let first = &request.mesh_instances[first_idx];
                    let geometry =
                        self.get_or_upload_static_geometry(device, queue, geom_id, &first.mesh);
                    let texture = self.get_or_upload_pbr_material_budgeted(
                        device,
                        queue,
                        first.texture_id,
                        &first.texture,
                        first.texture_mips.as_deref().map(Vec::as_slice),
                        first.material.as_deref(),
                        &mut remaining_budget,
                        &mut uploaded_any,
                    );
                    let in_offset_bytes = self.instance_scratch.len() as u64;
                    let group_id = static_groups.len() as u32;
                    let out_base_instance = out_instance_cursor;
                    let culled_offset_bytes =
                        (out_base_instance as usize * MESH_INSTANCE_BYTES) as u64;
                    let indirect_offset_bytes = (group_id as usize * 20) as u64;
                    let bucket = &self.group_buckets_scratch[slot];
                    for &idx in bucket {
                        let inst = &request.mesh_instances[idx];
                        let in_instance_idx =
                            (self.instance_scratch.len() / MESH_INSTANCE_BYTES) as u32;
                        let inst_offset_bytes = self.instance_scratch.len() as u64;
                        inst.write_instance_bytes(&mut self.instance_scratch);
                        let bounds = inst.local_bounds.unwrap_or(geometry.local_bounds);
                        cull_items.push(CullItemInput {
                            aabb_min: bounds[0],
                            has_bounds: true,
                            aabb_max: bounds[1],
                            group_id,
                            in_instance_idx,
                            out_base_instance,
                            material_idx: 0,
                        });
                        if inst.visible_in_camera {
                            let (wmin, wmax) = transform_local_aabb(bounds, &inst.model_matrix);
                            let ex = (wmax[0] - wmin[0]).max(0.0);
                            let ey = (wmax[1] - wmin[1]).max(0.0);
                            let ez = (wmax[2] - wmin[2]).max(0.0);
                            let vol = ex * ey * ez;
                            let max_dim = ex.max(ey).max(ez);
                            if vol >= 2.0 || max_dim >= 3.0 {
                                occluder_candidates.push((
                                    vol,
                                    group_id as usize,
                                    inst_offset_bytes,
                                ));
                            }
                        }
                    }
                    let bucket_len = bucket.len() as u32;
                    out_instance_cursor += bucket_len;
                    indirect_groups.push(IndirectGroupInit {
                        index_count: geometry.index_count,
                    });
                    static_groups.push(PreparedStaticGroup {
                        geometry_id: geom_id,
                        mat_key,
                        geometry,
                        texture,
                        in_instance_offset_bytes: in_offset_bytes,
                        culled_instance_offset_bytes: culled_offset_bytes,
                        mat_idx_offset_bytes: 0,
                        indirect_offset_bytes,
                        total_instance_count: bucket_len,
                    });
                }
            }

            let dyn_count = self.dynamic_idx_scratch.len();
            for pos in 0..dyn_count {
                let idx = self.dynamic_idx_scratch[pos];
                let inst = &request.mesh_instances[idx];
                let vertex_offset_bytes = self.dynamic_vertex_scratch.len() as u64;
                inst.mesh
                    .write_vertex_bytes(&mut self.dynamic_vertex_scratch);
                let vertex_size_bytes =
                    self.dynamic_vertex_scratch.len() as u64 - vertex_offset_bytes;
                let indices =
                    self.get_or_upload_dynamic_indices(device, queue, inst.geometry_id, &inst.mesh);
                let texture = self.get_or_upload_pbr_material_budgeted(
                    device,
                    queue,
                    inst.texture_id,
                    &inst.texture,
                    inst.texture_mips.as_deref().map(Vec::as_slice),
                    inst.material.as_deref(),
                    &mut remaining_budget,
                    &mut uploaded_any,
                );
                let mat_key = match inst.material.as_deref() {
                    Some(pbr) => pbr.cache_key(inst.texture_id),
                    None => inst.texture_id.wrapping_mul(0x9e37_79b9_7f4a_7c15),
                };
                let instance_offset_bytes = self.instance_scratch.len() as u64;
                inst.write_instance_bytes(&mut self.instance_scratch);
                dynamic_draws.push(PreparedDynamicDraw {
                    sort_key: (mat_key, inst.geometry_id),
                    vertex_offset_bytes,
                    vertex_size_bytes,
                    indices,
                    texture,
                    instance_offset_bytes,
                    visible_in_camera: inst.visible_in_camera,
                });
            }
            if dynamic_draws.len() > 1 {
                dynamic_draws.sort_unstable_by_key(|d| d.sort_key);
            }

            let skin_count = self.skinned_idx_scratch.len();
            if skin_count > self.max_skin_palettes_per_binding {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "Skinned instance count {skin_count} exceeds max_storage_buffer_binding_size limit ({})",
                        self.max_skin_palettes_per_binding
                    ),
                ));
            }
            if skin_count > 0 {
                self.skinned_sort_scratch.reserve(skin_count);
                for &idx in &self.skinned_idx_scratch {
                    let inst = &request.mesh_instances[idx];
                    let mat_key = match inst.material.as_deref() {
                        Some(pbr) => pbr.cache_key(inst.texture_id),
                        None => inst.texture_id.wrapping_mul(0x9e37_79b9_7f4a_7c15),
                    };
                    self.skinned_sort_scratch.push((
                        mat_key,
                        inst.geometry_id,
                        !inst.visible_in_camera,
                        idx,
                    ));
                }
                if self.skinned_sort_scratch.len() > 1 {
                    self.skinned_sort_scratch
                        .sort_unstable_by_key(|&(mk, gid, inv_vis, _)| (mk, gid, inv_vis));
                }
                self.skin_palette_scratch
                    .reserve(skin_count * SKIN_PALETTE_BYTES as usize);
                self.skinned_instance_scratch
                    .reserve(skin_count * MESH_INSTANCE_BYTES);
                let mut cursor = 0u32;
                let mut pos = 0usize;
                while pos < self.skinned_sort_scratch.len() {
                    let (mat_key, geom_id, _, first_idx) = self.skinned_sort_scratch[pos];
                    let first_inst = &request.mesh_instances[first_idx];
                    let Some(skin_verts) = first_inst.skin_vertices.as_ref() else {
                        pos += 1;
                        continue;
                    };
                    let geometry = self.get_or_upload_static_geometry(
                        device,
                        queue,
                        geom_id,
                        &first_inst.mesh,
                    );
                    let skin_vertices =
                        self.get_or_upload_skin_vertices(device, queue, geom_id, skin_verts);
                    let texture = self.get_or_upload_pbr_material_budgeted(
                        device,
                        queue,
                        first_inst.texture_id,
                        &first_inst.texture,
                        first_inst.texture_mips.as_deref().map(Vec::as_slice),
                        first_inst.material.as_deref(),
                        &mut remaining_budget,
                        &mut uploaded_any,
                    );
                    let first_instance = cursor;
                    let mut total_count = 0u32;
                    let mut visible_count = 0u32;
                    while pos < self.skinned_sort_scratch.len() {
                        let (mk, gid, inv_vis, idx) = self.skinned_sort_scratch[pos];
                        if mk != mat_key || gid != geom_id {
                            break;
                        }
                        let inst = &request.mesh_instances[idx];
                        if let Some(skin_mats) = inst.skin_matrices.as_deref() {
                            inst.write_instance_bytes(&mut self.skinned_instance_scratch);
                            write_skin_palette_bytes(skin_mats, &mut self.skin_palette_scratch);
                            total_count += 1;
                            if !inv_vis {
                                visible_count += 1;
                            }
                            cursor += 1;
                        }
                        pos += 1;
                    }
                    if total_count > 0 {
                        skinned_batches.push(PreparedSkinnedBatch {
                            sort_key: (mat_key, geom_id),
                            geometry,
                            skin_vertices,
                            texture,
                            first_instance,
                            total_count,
                            visible_count,
                        });
                    }
                }
            }
        }

        for frame in request.meshes {
            frame.mesh.validate()?;
            let texture = &frame.texture;
            if !(1..=2048).contains(&texture.width)
                || !(1..=2048).contains(&texture.height)
                || (texture.width * texture.height * 4) as usize != texture.rgba.len()
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Mesh frame texture has invalid RGBA dimensions",
                ));
            }
            self.vertex_scratch.clear();
            frame.mesh.write_vertex_bytes(&mut self.vertex_scratch);
            let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Mesh ephemeral vertices"),
                contents: &self.vertex_scratch,
                usage: wgpu::BufferUsages::VERTEX,
            });
            self.index_scratch.clear();
            frame.mesh.write_index_bytes(&mut self.index_scratch);
            let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Mesh ephemeral indices"),
                contents: &self.index_scratch,
                usage: wgpu::BufferUsages::INDEX,
            });
            let cached_tex = self.upload_ephemeral_mesh_texture(device, queue, texture);
            let in_instance_idx = (self.instance_scratch.len() / MESH_INSTANCE_BYTES) as u32;
            let in_offset_bytes = self.instance_scratch.len() as u64;
            let group_id = static_groups.len() as u32;
            let out_base_instance = out_instance_cursor;
            let culled_offset_bytes = (out_base_instance as usize * MESH_INSTANCE_BYTES) as u64;
            let indirect_offset_bytes = (group_id as usize * 20) as u64;
            write_transform_bytes(
                &IDENTITY_MODEL_MATRIX,
                &IDENTITY_NORMAL_MATRIX,
                &mut self.instance_scratch,
            );
            let geom = PreparedMeshPass::from_ephemeral(
                vertices.clone(),
                indices.clone(),
                frame.mesh.indices.len() as u32,
            );
            cull_items.push(CullItemInput {
                aabb_min: [0.0; 3],
                has_bounds: false,
                aabb_max: [0.0; 3],
                group_id,
                in_instance_idx,
                out_base_instance,
                material_idx: 0,
            });
            out_instance_cursor += 1;
            indirect_groups.push(IndirectGroupInit {
                index_count: geom.index_count,
            });
            ephemeral_buffers.push((vertices, indices));
            static_groups.push(PreparedStaticGroup {
                geometry_id: u64::MAX,
                mat_key: u64::MAX,
                geometry: geom,
                texture: cached_tex,
                in_instance_offset_bytes: in_offset_bytes,
                culled_instance_offset_bytes: culled_offset_bytes,
                mat_idx_offset_bytes: 0,
                indirect_offset_bytes,
                total_instance_count: 1,
            });
        }

        let total_instances = self.instance_scratch.len() / MESH_INSTANCE_BYTES;
        if total_instances > self.instance_capacity {
            let new_cap = total_instances.next_power_of_two();
            self.instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Mesh instance transforms (resized)"),
                size: (new_cap * MESH_INSTANCE_BYTES) as u64,
                usage: wgpu::BufferUsages::VERTEX
                    | wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.instance_capacity = new_cap;
        }
        if !self.instance_scratch.is_empty() {
            queue.write_buffer(&self.instance_buffer, 0, &self.instance_scratch);
            if self.metrics_enabled {
                self.frame_metrics
                    .add_upload(self.instance_scratch.len() as u64);
            }
        }

        if !self.dynamic_vertex_scratch.is_empty() {
            let needed_verts = self.dynamic_vertex_scratch.len() / MESH_VERTEX_BYTES;
            if needed_verts > self.dynamic_vertex_capacity {
                let new_cap = needed_verts.next_power_of_two();
                self.dynamic_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Mesh dynamic vertices (resized)"),
                    size: (new_cap * MESH_VERTEX_BYTES) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.dynamic_vertex_capacity = new_cap;
            }
            queue.write_buffer(&self.dynamic_vertex_buffer, 0, &self.dynamic_vertex_scratch);
            if self.metrics_enabled {
                self.frame_metrics
                    .add_upload(self.dynamic_vertex_scratch.len() as u64);
            }
        }

        if !self.skin_palette_scratch.is_empty() {
            let needed_palettes = self.skin_palette_scratch.len() / SKIN_PALETTE_BYTES as usize;
            if needed_palettes > self.skin_palette_capacity {
                let new_cap = needed_palettes
                    .next_power_of_two()
                    .min(self.max_skin_palettes_per_binding)
                    .max(needed_palettes);
                self.skin_palette_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Skin bone palettes (SSBO mat3x4, resized)"),
                    size: (new_cap as u64) * SKIN_PALETTE_BYTES,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.skin_palette_capacity = new_cap;
                self.skinned_lighting_group_flat = create_skinned_lighting_group(
                    device,
                    &self.skinned_lighting_layout,
                    &self.lighting_buffer,
                    &self.local_lights_buffer,
                    &self.default_white_linear_view,
                    &self.linear_clamp_sampler,
                    &self.clustered.cluster_grid_buffer,
                    &self.clustered.cluster_indices_buffer,
                    &self.skin_palette_buffer,
                );
                self.skinned_lighting_group_ssao = self.ssao_target.as_ref().map(|ssao| {
                    create_skinned_lighting_group(
                        device,
                        &self.skinned_lighting_layout,
                        &self.lighting_buffer,
                        &self.local_lights_buffer,
                        &ssao.ssao_view,
                        &self.linear_clamp_sampler,
                        &self.clustered.cluster_grid_buffer,
                        &self.clustered.cluster_indices_buffer,
                        &self.skin_palette_buffer,
                    )
                });
                self.skinned_shadow_caster_groups = std::array::from_fn(|layer| {
                    create_skinned_shadow_caster_group(
                        device,
                        &self.skinned_shadow_caster_layout,
                        wgpu::BufferBinding {
                            buffer: &self.shadow_caster_buffers[layer],
                            offset: 0,
                            size: std::num::NonZeroU64::new(80),
                        },
                        &self.skin_palette_buffer,
                    )
                });
                self.skinned_camera_depth_caster_group = create_skinned_shadow_caster_group(
                    device,
                    &self.skinned_shadow_caster_layout,
                    wgpu::BufferBinding {
                        buffer: &self.lighting_buffer,
                        offset: 0,
                        size: std::num::NonZeroU64::new(80),
                    },
                    &self.skin_palette_buffer,
                );
            }
            if needed_palettes > self.skinned_instance_capacity {
                let new_cap = needed_palettes.next_power_of_two();
                self.skinned_instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Skinned instance transforms (resized)"),
                    size: (new_cap * MESH_INSTANCE_BYTES) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.skinned_instance_capacity = new_cap;
            }
            queue.write_buffer(&self.skin_palette_buffer, 0, &self.skin_palette_scratch);
            queue.write_buffer(
                &self.skinned_instance_buffer,
                0,
                &self.skinned_instance_scratch,
            );
            if self.metrics_enabled {
                self.frame_metrics
                    .add_upload(self.skin_palette_scratch.len() as u64);
                self.frame_metrics
                    .add_upload(self.skinned_instance_scratch.len() as u64);
            }
        }

        if occluder_candidates.len() > MAX_OCCLUDER_PREZ_INSTANCES {
            occluder_candidates.select_nth_unstable_by(MAX_OCCLUDER_PREZ_INSTANCES - 1, |a, b| {
                b.0.total_cmp(&a.0)
            });
            occluder_candidates.truncate(MAX_OCCLUDER_PREZ_INSTANCES);
        }
        occluder_candidates.sort_by_key(|c| (c.1, c.2));
        occluders.extend(occluder_candidates.iter().map(|&(_, g, off)| (g, off)));
        self.occluder_candidates_scratch = occluder_candidates;

        Ok(Some(prepared))
    }
}
