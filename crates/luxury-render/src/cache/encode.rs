use super::*;

impl GpuRenderCache {
    pub(crate) fn encode_scene(
        &mut self,
        target: EncodeTarget<'_>,
        request: FrameRequest<'_>,
        shadow: Option<DirectionalShadow>,
    ) -> io::Result<()> {
        let EncodeTarget {
            device,
            queue,
            format,
            encoder,
            view,
        } = target;
        if !format.is_srgb() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Scene rendering requires an sRGB surface",
            ));
        }
        if let Some(cascade) = request.shadow_cascade.as_ref() {
            cascade.validate()?;
        }
        self.frame_index = self.frame_index.saturating_add(1);
        let t_prepare = self.metrics_enabled.then(std::time::Instant::now);
        self.geometry_arena.reclaim(self.frame_index);
        self.gpu_profiler.begin_frame(queue);
        self.ephemeral_keepalive.clear();
        request.scene.validate()?;
        if let Some(overlay) = request.overlay {
            overlay.validate()?;
        }

        let depth_tested = request.depth == Depth::Test;
        let sample_count = if depth_tested {
            request.msaa.count()
        } else {
            1
        };
        let msaa_active = sample_count > 1;
        let hdr_active = depth_tested && request.quality.hdr_aces;
        let scene_format = if hdr_active {
            wgpu::TextureFormat::Rgba16Float
        } else {
            format
        };
        let skybox_active =
            request.quality.skybox && depth_tested && request.mesh_lighting.is_some();
        let size = request.size;

        // Prepare 3D sprite quads.
        write_vertex_bytes(&request.scene.quads, &mut self.sprite_vertex_scratch);
        if self.sprite_vertex_scratch.len() > self.sprite_vertex_capacity {
            let new_cap = self.sprite_vertex_scratch.len().next_power_of_two();
            self.sprite_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Sprite 3D vertices (resized)"),
                size: new_cap as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.sprite_vertex_capacity = new_cap;
        }
        if !self.sprite_vertex_scratch.is_empty() {
            queue.write_buffer(&self.sprite_vertex_buffer, 0, &self.sprite_vertex_scratch);
            queue.write_buffer(
                &self.sprite_camera_buffer,
                0,
                &camera_bytes(size.width, size.height, request.camera),
            );
            if self.metrics_enabled {
                self.frame_metrics
                    .add_upload(self.sprite_vertex_scratch.len() as u64);
                self.frame_metrics.add_upload(16);
            }
        }
        self.sprite_draws_scratch.clear();
        self.sprite_draws_scratch
            .extend(request.scene.quads.iter().map(|q| q.texture_index));
        let mut sprite_tex_groups = Vec::with_capacity(request.scene.textures.len());
        for tex in &request.scene.textures {
            sprite_tex_groups.push(self.get_or_upload_sprite_texture(device, queue, tex));
        }

        // Prepare overlay quads.
        let overlay_tex_groups = if let Some(overlay) = request.overlay {
            write_overlay_vertex_bytes(&overlay.quads, &mut self.overlay_vertex_scratch);
            if self.overlay_vertex_scratch.len() > self.overlay_vertex_capacity {
                let new_cap = self.overlay_vertex_scratch.len().next_power_of_two();
                self.overlay_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Overlay vertices (resized)"),
                    size: new_cap as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.overlay_vertex_capacity = new_cap;
            }
            if !self.overlay_vertex_scratch.is_empty() {
                queue.write_buffer(&self.overlay_vertex_buffer, 0, &self.overlay_vertex_scratch);
            }
            queue.write_buffer(
                &self.overlay_camera_buffer,
                0,
                &overlay_camera_bytes(size.width, size.height),
            );
            self.overlay_draws_scratch.clear();
            self.overlay_draws_scratch
                .extend(overlay.quads.iter().map(|q| q.texture_index));
            let mut groups = Vec::with_capacity(overlay.textures.len());
            for tex in &overlay.textures {
                groups.push(self.get_or_upload_sprite_texture(device, queue, tex));
            }
            Some(groups)
        } else {
            self.overlay_draws_scratch.clear();
            None
        };

        // Prepare meshes, lighting & local lights (apply Halton jitter when TAA is active).
        let prepared_meshes = self.prepare_meshes(device, queue, &request)?;
        if let Some(t0) = t_prepare {
            self.frame_metrics.prepare_ms = t0.elapsed().as_secs_f64() * 1000.0;
        }
        let t_encode = self.metrics_enabled.then(std::time::Instant::now);
        if self.metrics_enabled {
            let cs = self.culling.last_stats();
            self.frame_metrics.submitted_instances = cs.submitted_instances;
            self.frame_metrics.culled_instances = cs.culled_instances;
            if !self.overlay_vertex_scratch.is_empty() {
                self.frame_metrics
                    .add_upload(self.overlay_vertex_scratch.len() as u64);
                self.frame_metrics.add_upload(16);
            }
        }
        let active_lighting = request.mesh_lighting.map(|base| {
            if hdr_active && request.quality.taa {
                let jitter = halton_jitter_ndc(self.frame_index, size.width, size.height);
                let mut jittered = base;
                jittered.view_projection = apply_projection_jitter(base.view_projection, jitter);
                jittered
            } else {
                base
            }
        });
        if let Some(lighting) = active_lighting.as_ref() {
            let lighting_bytes =
                lighting.bytes_with_viewport(request.quality, size.width, size.height);
            queue.write_buffer(&self.lighting_buffer, 0, &lighting_bytes);
            if self.metrics_enabled {
                self.frame_metrics.add_upload(lighting_bytes.len() as u64);
            }
            write_local_lights_bytes_into(request.local_lights, &mut self.local_lights_scratch)?;
            queue.write_buffer(&self.local_lights_buffer, 0, &self.local_lights_scratch);
            if self.metrics_enabled {
                self.frame_metrics
                    .add_upload(self.local_lights_scratch.len() as u64);
            }
            let cluster_ts = self
                .gpu_profiler
                .reserve_pass("ClusterCull")
                .map(|(qs, b, e)| wgpu::ComputePassTimestampWrites {
                    query_set: qs,
                    beginning_of_pass_write_index: Some(b),
                    end_of_pass_write_index: Some(e),
                });
            self.clustered
                .dispatch_cluster_cull(queue, encoder, lighting, cluster_ts);
            if self.metrics_enabled {
                self.frame_metrics.add_write_buffer_call(1);
            }
        } else if !request.local_lights.is_empty() {
            write_local_lights_bytes_into(request.local_lights, &mut self.local_lights_scratch)?;
            queue.write_buffer(&self.local_lights_buffer, 0, &self.local_lights_scratch);
            if self.metrics_enabled {
                self.frame_metrics
                    .add_upload(self.local_lights_scratch.len() as u64);
            }
        }

        let ssao_active = request.quality.ssao
            && depth_tested
            && request.mesh_lighting.is_some()
            && prepared_meshes.is_some();

        let has_terrain = if let (Some(terrain_data), Some(lighting)) =
            (request.terrain, request.mesh_lighting.as_ref())
        {
            self.terrain_gpu
                .prepare(device, queue, terrain_data, lighting.camera_position);
            self.terrain_gpu.active_node_count > 0
        } else {
            false
        };
        if has_terrain {
            self.terrain_gpu
                .ensure_pipeline(device, scene_format, sample_count, shadow.is_some());
        }
        let has_foliage = if let (Some(foliage_data), Some(lighting)) =
            (request.foliage, request.mesh_lighting.as_ref())
        {
            self.foliage_gpu
                .ensure_pipeline(device, scene_format, sample_count);
            self.foliage_gpu.prepare_and_dispatch(
                device,
                queue,
                encoder,
                foliage_data,
                lighting.view_projection,
                request.terrain,
                has_terrain.then(|| self.terrain_gpu.height_and_hole_buffers()),
            );
            true
        } else {
            false
        };
        let has_water = if let (Some(water_data), Some(lighting)) =
            (request.water, request.mesh_lighting.as_ref())
        {
            self.water_gpu.prepare_targets_and_uniform(
                device,
                queue,
                [size.width, size.height],
                scene_format,
                water_data,
                lighting,
            );
            if !hdr_active {
                let _ = self.water_gpu.ensure_scene_target(
                    device,
                    size.width,
                    size.height,
                    scene_format,
                );
            }
            true
        } else {
            false
        };
        // Prepare pipelines & targets.
        self.ensure_sprite_pipeline(
            device,
            scene_format,
            sample_count,
            if depth_tested {
                DepthMode::Test
            } else {
                DepthMode::None
            },
        );
        if overlay_tex_groups.is_some() {
            // When MSAA or HDR is active, the overlay renders in a separate post-resolve/post-tonemap
            // single-sample sRGB pass without depth; when 1x SDR, it shares the depth pass.
            let overlay_depth_mode = if depth_tested && !msaa_active && !hdr_active {
                DepthMode::Overlay
            } else {
                DepthMode::None
            };
            self.ensure_sprite_pipeline(device, format, 1, overlay_depth_mode);
        }
        if let Some(meshes) = prepared_meshes.as_ref() {
            if !meshes.static_groups.is_empty() && meshes.bindless_active {
                self.ensure_bindless_mesh_pipeline(
                    device,
                    scene_format,
                    sample_count,
                    shadow.is_some(),
                );
            }
            if (!meshes.static_groups.is_empty() && !meshes.bindless_active)
                || !meshes.dynamic_draws.is_empty()
            {
                self.ensure_mesh_pipeline(
                    device,
                    scene_format,
                    sample_count,
                    shadow.is_some(),
                    false,
                );
            }
            if !meshes.skinned_batches.is_empty() {
                self.ensure_mesh_pipeline(
                    device,
                    scene_format,
                    sample_count,
                    shadow.is_some(),
                    true,
                );
            }
        }
        if skybox_active {
            self.ensure_skybox_pipeline(device, scene_format, sample_count);
        }
        if hdr_active {
            self.ensure_tonemap_pipeline(device, format);
            self.ensure_hdr_targets(device, size.width, size.height);
        }

        let particle_count = if !request.particles.is_empty() && request.mesh_lighting.is_some() {
            write_particle_bytes(request.particles, &mut self.particle_scratch)?;
            if request.particles.len() > self.particle_capacity {
                let new_cap = request.particles.len().next_power_of_two();
                self.particle_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Billboard particle instances (resized)"),
                    size: (new_cap * PARTICLE_INSTANCE_BYTES) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.particle_capacity = new_cap;
            }
            queue.write_buffer(&self.particle_buffer, 0, &self.particle_scratch);
            self.ensure_particle_pipeline(device, scene_format, sample_count, depth_tested);
            request.particles.len() as u32
        } else {
            0
        };

        let gpu_culled = self.encode_shadows_and_prepasses(
            device,
            queue,
            encoder,
            &request,
            shadow.as_ref(),
            prepared_meshes.as_ref(),
            size,
            ssao_active,
            has_terrain,
        )?;

        // Depth and optional MSAA color buffer for the main scene pass.
        if depth_tested {
            let _ = self.ensure_depth_target(device, size.width, size.height, sample_count);
        }
        if msaa_active {
            let _ = self.ensure_msaa_color_target(
                device,
                size.width,
                size.height,
                scene_format,
                sample_count,
            );
        }

        let sprite_pipeline = self
            .sprite_pipelines
            .get(&(
                scene_format,
                sample_count,
                if depth_tested {
                    DepthModeKey::Test
                } else {
                    DepthModeKey::None
                },
            ))
            .ok_or_else(|| io::Error::other("Sprite pipeline not prepared"))?;
        let overlay_depth_key = if depth_tested && !msaa_active && !hdr_active {
            DepthModeKey::Overlay
        } else {
            DepthModeKey::None
        };
        let mesh_pipeline = if prepared_meshes.as_ref().is_some_and(|m| {
            (!m.static_groups.is_empty() && !m.bindless_active) || !m.dynamic_draws.is_empty()
        }) {
            Some(
                self.mesh_pipelines
                    .get(&(scene_format, sample_count, shadow.is_some(), false))
                    .ok_or_else(|| io::Error::other("Mesh pipeline not prepared"))?,
            )
        } else {
            None
        };
        let bindless_mesh_pipeline = if prepared_meshes
            .as_ref()
            .is_some_and(|m| !m.static_groups.is_empty() && m.bindless_active)
        {
            self.bindless_pipelines
                .get(&(scene_format, sample_count, shadow.is_some()))
        } else {
            None
        };
        let skinned_mesh_pipeline = if prepared_meshes
            .as_ref()
            .is_some_and(|m| !m.skinned_batches.is_empty())
        {
            Some(
                self.mesh_pipelines
                    .get(&(scene_format, sample_count, shadow.is_some(), true))
                    .ok_or_else(|| io::Error::other("Skinned mesh pipeline not prepared"))?,
            )
        } else {
            None
        };
        let skybox_pipeline = if skybox_active {
            Some(
                self.skybox_pipelines
                    .get(&(scene_format, sample_count))
                    .ok_or_else(|| io::Error::other("Skybox pipeline not prepared"))?,
            )
        } else {
            None
        };
        let terrain_shadowed = shadow.is_some() && self.shadow_map.is_some();
        let terrain_pipeline = if has_terrain {
            Some(
                self.terrain_gpu
                    .pipelines
                    .get(&(scene_format, sample_count, terrain_shadowed))
                    .ok_or_else(|| io::Error::other("Terrain pipeline not prepared"))?,
            )
        } else {
            None
        };
        let particle_pipeline = if particle_count > 0 {
            Some(
                self.particle_pipelines
                    .get(&(scene_format, sample_count))
                    .ok_or_else(|| io::Error::other("Particle pipeline not prepared"))?,
            )
        } else {
            None
        };
        let depth_view = if depth_tested {
            Some(
                &self
                    .depth_target
                    .as_ref()
                    .ok_or_else(|| io::Error::other("Depth target not initialized"))?
                    .3,
            )
        } else {
            None
        };
        let msaa_view = if msaa_active {
            Some(
                &self
                    .msaa_color_target
                    .as_ref()
                    .ok_or_else(|| io::Error::other("MSAA color target not initialized"))?
                    .4,
            )
        } else {
            None
        };
        let shadow_sample_group = shadow
            .as_ref()
            .and_then(|_| self.shadow_map.as_ref().map(|sm| &sm.sample_group));
        let active_lighting_group = if ssao_active {
            self.lighting_group_ssao
                .as_ref()
                .ok_or_else(|| io::Error::other("SSAO lighting group not initialized"))?
        } else {
            &self.lighting_group_flat
        };
        let active_skinned_lighting_group = if ssao_active {
            self.skinned_lighting_group_ssao
                .as_ref()
                .ok_or_else(|| io::Error::other("Skinned SSAO lighting group not initialized"))?
        } else {
            &self.skinned_lighting_group_flat
        };
        let scene_resolve_view = if hdr_active {
            &self
                .hdr_targets
                .as_ref()
                .ok_or_else(|| io::Error::other("HDR targets not initialized"))?
                .hdr_view
        } else if has_water {
            self.water_gpu
                .scene_target_pair()
                .ok_or_else(|| io::Error::other("Water scene target not initialized"))?
                .1
        } else {
            view
        };

        let scene_ts = self
            .gpu_profiler
            .reserve_pass("SceneMain")
            .map(|(qs, b, e)| wgpu::RenderPassTimestampWrites {
                query_set: qs,
                beginning_of_pass_write_index: Some(b),
                end_of_pass_write_index: Some(e),
            });
        {
            let (pass_view, resolve_target, color_store) = match msaa_view {
                Some(msaa) => (msaa, Some(scene_resolve_view), wgpu::StoreOp::Discard),
                None => (scene_resolve_view, None, wgpu::StoreOp::Store),
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Luxury scene pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: pass_view,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(request.clear),
                        store: color_store,
                    },
                })],
                depth_stencil_attachment: depth_view.map(|dv| {
                    wgpu::RenderPassDepthStencilAttachment {
                        view: dv,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: if msaa_active {
                                wgpu::StoreOp::Discard
                            } else {
                                wgpu::StoreOp::Store
                            },
                        }),
                        stencil_ops: None,
                    }
                }),
                timestamp_writes: scene_ts,
                ..Default::default()
            });

            if let (Some(meshes), Some(bl_pipeline), Some(bl_group)) = (
                &prepared_meshes,
                bindless_mesh_pipeline,
                self.bindless.bind_group(),
            ) {
                pass.set_pipeline(bl_pipeline);
                pass.set_bind_group(0, active_lighting_group, &[]);
                pass.set_bind_group(1, bl_group, &[]);
                if let Some(shadow_group) = shadow_sample_group {
                    pass.set_bind_group(2, shadow_group, &[]);
                }
                if self.metrics_enabled {
                    self.frame_metrics.add_pipeline();
                    self.frame_metrics.add_bind_group();
                    self.frame_metrics.add_bind_group();
                    if shadow_sample_group.is_some() {
                        self.frame_metrics.add_bind_group();
                    }
                }
                let mut last_static_geom: Option<u64> = None;
                for group in &meshes.static_groups {
                    let changed_geom = group.geometry_id == u64::MAX
                        || last_static_geom != Some(group.geometry_id);
                    if changed_geom {
                        pass.set_vertex_buffer(0, group.geometry.vertices.slice());
                        pass.set_index_buffer(
                            group.geometry.indices.slice(),
                            wgpu::IndexFormat::Uint32,
                        );
                        last_static_geom = Some(group.geometry_id);
                    }
                    if gpu_culled {
                        pass.set_vertex_buffer(
                            1,
                            self.culling
                                .culled_instance_buffer
                                .slice(group.culled_instance_offset_bytes..),
                        );
                        pass.set_vertex_buffer(
                            2,
                            self.culling
                                .culled_mat_indices_buffer
                                .slice(group.mat_idx_offset_bytes..),
                        );
                        pass.draw_indexed_indirect(
                            &self.culling.indirect_args_buffer,
                            group.indirect_offset_bytes,
                        );
                    } else {
                        pass.set_vertex_buffer(
                            1,
                            self.instance_buffer.slice(group.in_instance_offset_bytes..),
                        );
                        if let Some(in_mat_buf) = self.bindless.in_mat_index_buffer() {
                            pass.set_vertex_buffer(
                                2,
                                in_mat_buf.slice(group.mat_idx_offset_bytes..),
                            );
                        }
                        pass.draw_indexed(
                            0..group.geometry.index_count,
                            0,
                            0..group.total_instance_count,
                        );
                    }
                    if self.metrics_enabled {
                        self.frame_metrics.add_draw(gpu_culled);
                    }
                }
            }
            if let (Some(meshes), Some(pipeline)) = (&prepared_meshes, mesh_pipeline) {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, active_lighting_group, &[]);
                if let Some(shadow_group) = shadow_sample_group {
                    pass.set_bind_group(2, shadow_group, &[]);
                }
                if self.metrics_enabled {
                    self.frame_metrics.add_pipeline();
                    self.frame_metrics.add_bind_group();
                    if shadow_sample_group.is_some() {
                        self.frame_metrics.add_bind_group();
                    }
                }
                let mut last_static_mat: Option<u64> = None;
                let mut last_static_geom: Option<u64> = None;
                if !meshes.bindless_active {
                    for group in &meshes.static_groups {
                        let changed_mat =
                            group.mat_key == u64::MAX || last_static_mat != Some(group.mat_key);
                        if changed_mat {
                            pass.set_bind_group(1, &group.texture.bind_group, &[]);
                            last_static_mat = Some(group.mat_key);
                        }
                        let changed_geom = group.geometry_id == u64::MAX
                            || last_static_geom != Some(group.geometry_id);
                        if changed_geom {
                            pass.set_vertex_buffer(0, group.geometry.vertices.slice());
                            pass.set_index_buffer(
                                group.geometry.indices.slice(),
                                wgpu::IndexFormat::Uint32,
                            );
                            last_static_geom = Some(group.geometry_id);
                        }
                        if gpu_culled {
                            pass.set_vertex_buffer(
                                1,
                                self.culling
                                    .culled_instance_buffer
                                    .slice(group.culled_instance_offset_bytes..),
                            );
                            pass.draw_indexed_indirect(
                                &self.culling.indirect_args_buffer,
                                group.indirect_offset_bytes,
                            );
                        } else {
                            pass.set_vertex_buffer(
                                1,
                                self.instance_buffer.slice(group.in_instance_offset_bytes..),
                            );
                            pass.draw_indexed(
                                0..group.geometry.index_count,
                                0,
                                0..group.total_instance_count,
                            );
                        }
                        if self.metrics_enabled {
                            if changed_mat {
                                self.frame_metrics.add_bind_group();
                            }
                            self.frame_metrics.add_draw(gpu_culled);
                        }
                    }
                }
                let mut last_dyn_mat: Option<u64> = None;
                for draw in &meshes.dynamic_draws {
                    if !draw.visible_in_camera {
                        continue;
                    }
                    let changed_mat = last_dyn_mat != Some(draw.sort_key.0);
                    if changed_mat {
                        pass.set_bind_group(1, &draw.texture.bind_group, &[]);
                        last_dyn_mat = Some(draw.sort_key.0);
                    }
                    pass.set_vertex_buffer(
                        0,
                        self.dynamic_vertex_buffer.slice(
                            draw.vertex_offset_bytes
                                ..draw.vertex_offset_bytes + draw.vertex_size_bytes,
                        ),
                    );
                    pass.set_vertex_buffer(
                        1,
                        self.instance_buffer.slice(draw.instance_offset_bytes..),
                    );
                    pass.set_index_buffer(draw.indices.indices.slice(), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..draw.indices.index_count, 0, 0..1);
                    if self.metrics_enabled {
                        if changed_mat {
                            self.frame_metrics.add_bind_group();
                        }
                        self.frame_metrics.add_draw(false);
                    }
                }
            }
            if let (Some(meshes), Some(pipeline)) = (&prepared_meshes, skinned_mesh_pipeline) {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, active_skinned_lighting_group, &[]);
                pass.set_vertex_buffer(1, self.skinned_instance_buffer.slice(..));
                if let Some(shadow_group) = shadow_sample_group {
                    pass.set_bind_group(2, shadow_group, &[]);
                }
                if self.metrics_enabled {
                    self.frame_metrics.add_pipeline();
                    self.frame_metrics.add_bind_group();
                    if shadow_sample_group.is_some() {
                        self.frame_metrics.add_bind_group();
                    }
                }
                let mut last_skin_mat: Option<u64> = None;
                let mut last_skin_geom: Option<u64> = None;
                for batch in &meshes.skinned_batches {
                    if batch.visible_count == 0 {
                        continue;
                    }
                    let changed_mat = last_skin_mat != Some(batch.sort_key.0);
                    if changed_mat {
                        pass.set_bind_group(1, &batch.texture.bind_group, &[]);
                        last_skin_mat = Some(batch.sort_key.0);
                    }
                    if last_skin_geom != Some(batch.sort_key.1) {
                        pass.set_vertex_buffer(0, batch.geometry.vertices.slice());
                        pass.set_vertex_buffer(2, batch.skin_vertices.slice());
                        pass.set_index_buffer(
                            batch.geometry.indices.slice(),
                            wgpu::IndexFormat::Uint32,
                        );
                        last_skin_geom = Some(batch.sort_key.1);
                    }
                    pass.draw_indexed(
                        0..batch.geometry.index_count,
                        0,
                        batch.first_instance..batch.first_instance + batch.visible_count,
                    );
                    if self.metrics_enabled {
                        if changed_mat {
                            self.frame_metrics.add_bind_group();
                        }
                        self.frame_metrics.add_draw(false);
                    }
                }
            }

            if let Some(terrain_pipe) = terrain_pipeline
                && let Some(terrain_group) = self.terrain_gpu.bind_group()
            {
                pass.set_pipeline(terrain_pipe);
                pass.set_bind_group(0, active_lighting_group, &[]);
                pass.set_bind_group(1, terrain_group, &[]);
                if terrain_shadowed && let Some(shadow_group) = shadow_sample_group {
                    pass.set_bind_group(2, shadow_group, &[]);
                }
                pass.set_vertex_buffer(0, self.terrain_gpu.patch_vertices.slice(..));
                pass.set_index_buffer(
                    self.terrain_gpu.patch_indices.slice(..),
                    wgpu::IndexFormat::Uint32,
                );
                pass.draw_indexed(
                    0..TERRAIN_PATCH_INDEX_COUNT,
                    0,
                    0..self.terrain_gpu.active_node_count,
                );
            }

            if has_foliage {
                self.foliage_gpu
                    .draw(&mut pass, scene_format, sample_count, active_lighting_group);
            }

            if let Some(sky_pipe) = skybox_pipeline {
                pass.set_pipeline(sky_pipe);
                pass.set_bind_group(0, &self.skybox_group, &[]);
                pass.draw(0..3, 0..1);
            }

            if let Some(part_pipe) = particle_pipeline {
                pass.set_pipeline(part_pipe);
                pass.set_bind_group(0, &self.skybox_group, &[]);
                pass.set_vertex_buffer(0, self.particle_buffer.slice(..));
                pass.draw(0..6, 0..particle_count);
            }

            if !self.sprite_draws_scratch.is_empty() {
                pass.set_pipeline(sprite_pipeline);
                pass.set_bind_group(0, &self.sprite_camera_group, &[]);
                pass.set_vertex_buffer(0, self.sprite_vertex_buffer.slice(..));
                draw_grouped_quads(&mut pass, &self.sprite_draws_scratch, &sprite_tex_groups);
            }

            if !msaa_active
                && !hdr_active
                && !has_water
                && let Some(tex_groups) = &overlay_tex_groups
                && !self.overlay_draws_scratch.is_empty()
            {
                let pipeline = self
                    .sprite_pipelines
                    .get(&(format, 1, overlay_depth_key))
                    .ok_or_else(|| io::Error::other("Overlay pipeline not prepared"))?;
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &self.overlay_camera_group, &[]);
                pass.set_vertex_buffer(0, self.overlay_vertex_buffer.slice(..));
                draw_grouped_quads(&mut pass, &self.overlay_draws_scratch, tex_groups);
            }
        }

        self.encode_water_and_hdr_post(
            device,
            queue,
            encoder,
            view,
            format,
            scene_format,
            size,
            msaa_active,
            hdr_active,
            has_water,
            shadow.is_some(),
            request.quality,
            active_lighting.as_ref(),
            request.mesh_lighting.as_ref(),
        )?;

        if (msaa_active || hdr_active || has_water)
            && let Some(tex_groups) = &overlay_tex_groups
            && !self.overlay_draws_scratch.is_empty()
        {
            let pipeline = self
                .sprite_pipelines
                .get(&(format, 1, overlay_depth_key))
                .ok_or_else(|| io::Error::other("Overlay pipeline not prepared"))?;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Luxury post-resolve overlay pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.overlay_camera_group, &[]);
            pass.set_vertex_buffer(0, self.overlay_vertex_buffer.slice(..));
            draw_grouped_quads(&mut pass, &self.overlay_draws_scratch, tex_groups);
        }

        self.gpu_profiler.end_frame_and_resolve(encoder);
        if let Some(t0) = t_encode {
            self.frame_metrics.encode_ms = t0.elapsed().as_secs_f64() * 1000.0;
        }
        if let Some(mut meshes) = prepared_meshes {
            std::mem::swap(&mut self.ephemeral_keepalive, &mut meshes.ephemeral_buffers);
            meshes.clear();
            self.prepared_mesh_scratch = meshes;
        }
        Ok(())
    }
}
