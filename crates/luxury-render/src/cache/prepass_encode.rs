use super::*;

impl GpuRenderCache {
    /// Encodes 4-cascade CSM shadows, GPU frustum + Hi-Z occlusion culling,
    /// and the optional 1x camera depth prepass + SSAO pass.
    ///
    /// Returns `true` when GPU culling produced valid `culled_instance_buffer`
    /// and `indirect_args_buffer` results for static groups in this frame.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode_shadows_and_prepasses(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        request: &FrameRequest<'_>,
        shadow: Option<&DirectionalShadow>,
        prepared_meshes: Option<&PreparedMeshPass>,
        size: FrameSize,
        ssao_active: bool,
        has_terrain: bool,
    ) -> io::Result<bool> {
        // 4-Cascade CSM with world-space texel snapping and amortized far cascades.
        if let (Some(shadow_cfg), Some(meshes)) = (shadow, prepared_meshes) {
            self.ensure_shadow_map(device, shadow_cfg.resolution);
            queue.write_buffer(
                &self.shadow_sample_buffer,
                0,
                &shadow_cfg.pass_uniform_bytes(request.shadow_cascade.as_ref()),
            );
            let (cascade_mats, active_count) = match request.shadow_cascade.as_ref() {
                Some(c) => (
                    [
                        shadow_cfg.light_view_projection,
                        c.light_view_projection,
                        c.extra_transforms[0],
                        c.extra_transforms[1],
                    ],
                    c.active_count(),
                ),
                None => (
                    [
                        shadow_cfg.light_view_projection,
                        IDENTITY_MODEL_MATRIX,
                        IDENTITY_MODEL_MATRIX,
                        IDENTITY_MODEL_MATRIX,
                    ],
                    1,
                ),
            };
            const CASCADE_LABELS: [&str; 4] = [
                "Directional shadow cascade 0 (near)",
                "Directional shadow cascade 1 (mid)",
                "Directional shadow cascade 2 (far)",
                "Directional shadow cascade 3 (horizon)",
            ];
            const CASCADE_TS_NAMES: [&str; 4] = ["ShadowC0", "ShadowC1", "ShadowC2", "ShadowC3"];
            for (layer, &mat) in cascade_mats.iter().enumerate().take(active_count) {
                let (initialized, last_vp, last_frame) = {
                    let sm = self
                        .shadow_map
                        .as_ref()
                        .ok_or_else(|| io::Error::other("Shadow map not initialized"))?;
                    (
                        sm.cascade_initialized[layer],
                        sm.last_cascade_vp[layer],
                        sm.last_rendered_frame[layer],
                    )
                };
                let interval = match layer {
                    0 | 1 => 1,
                    2 => 4,
                    _ => 8,
                };
                let shifted_far = layer >= 2
                    && (0..4).any(|c| (0..4).any(|r| (last_vp[c][r] - mat[c][r]).abs() > 0.05));
                let due = !initialized
                    || shifted_far
                    || self.frame_index.saturating_sub(last_frame) >= interval;
                if !due {
                    continue;
                }
                queue.write_buffer(
                    &self.shadow_caster_buffers[layer],
                    0,
                    &caster_uniform_bytes(&mat),
                );
                if self.metrics_enabled {
                    self.frame_metrics.add_upload(80);
                }
                let ts =
                    self.gpu_profiler
                        .reserve_pass(CASCADE_TS_NAMES[layer])
                        .map(|(qs, b, e)| wgpu::RenderPassTimestampWrites {
                            query_set: qs,
                            beginning_of_pass_write_index: Some(b),
                            end_of_pass_write_index: Some(e),
                        });
                let sm = self
                    .shadow_map
                    .as_mut()
                    .ok_or_else(|| io::Error::other("Shadow map not initialized"))?;
                encode_depth_only_pass(
                    encoder,
                    CASCADE_LABELS[layer],
                    &sm.cascade_views[layer],
                    &self.shadow_pipeline,
                    &self.skinned_shadow_pipeline,
                    &self.shadow_caster_groups[layer],
                    &self.skinned_shadow_caster_groups[layer],
                    &self.instance_buffer,
                    &self.skinned_instance_buffer,
                    None,
                    &self.dynamic_vertex_buffer,
                    meshes,
                    ts,
                );
                sm.cascade_initialized[layer] = true;
                sm.last_cascade_vp[layer] = mat;
                sm.last_rendered_frame[layer] = self.frame_index;
            }
        }

        // GPU Frustum + Hi-Z Occlusion Culling for static meshes.
        let gpu_culled = if let (Some(lighting), Some(meshes)) =
            (request.mesh_lighting.as_ref(), prepared_meshes)
            && !meshes.static_groups.is_empty()
        {
            let hiz_depth_view = self
                .culling
                .ensure_hiz_target(device, size.width, size.height);
            let hiz_enabled = !meshes.occluders.is_empty();
            if hiz_enabled {
                let occ_ts = self
                    .gpu_profiler
                    .reserve_pass("OccluderPreZ")
                    .map(|(qs, b, e)| wgpu::RenderPassTimestampWrites {
                        query_set: qs,
                        beginning_of_pass_write_index: Some(b),
                        end_of_pass_write_index: Some(e),
                    });
                encode_occluder_depth_pass(
                    encoder,
                    hiz_depth_view,
                    &self.shadow_pipeline,
                    &self.camera_depth_caster_group,
                    &self.instance_buffer,
                    meshes,
                    occ_ts,
                );
                let hiz_ts = self
                    .gpu_profiler
                    .reserve_pass("HiZDownsample")
                    .map(|(qs, b, e)| wgpu::ComputePassTimestampWrites {
                        query_set: qs,
                        beginning_of_pass_write_index: Some(b),
                        end_of_pass_write_index: Some(e),
                    });
                self.culling.encode_hiz_pyramid(encoder, hiz_ts);
            }
            let cull_ts = self.gpu_profiler.reserve_pass("GpuCull").map(|(qs, b, e)| {
                wgpu::ComputePassTimestampWrites {
                    query_set: qs,
                    beginning_of_pass_write_index: Some(b),
                    end_of_pass_write_index: Some(e),
                }
            });
            let (cull_calls, cull_bytes) = self.culling.encode_gpu_cull(
                device,
                queue,
                encoder,
                &self.instance_buffer,
                lighting,
                &meshes.cull_items,
                &meshes.indirect_groups,
                meshes.occluders.len() as u32,
                hiz_enabled,
                cull_ts,
            );
            if self.metrics_enabled {
                self.frame_metrics.cpu_to_gpu_bytes = self
                    .frame_metrics
                    .cpu_to_gpu_bytes
                    .saturating_add(cull_bytes);
                self.frame_metrics.add_write_buffer_call(cull_calls);
            }
            true
        } else {
            self.culling.clear_stats();
            false
        };

        // 1x Camera depth prepass + SSAO pass (when enabled).
        if ssao_active {
            self.ensure_ssao_target(
                device,
                size.width,
                size.height,
                request.quality.half_res_ssao,
            );
            let pre_depth_ts = self
                .gpu_profiler
                .reserve_pass("DepthPrepass")
                .map(|(qs, b, e)| wgpu::RenderPassTimestampWrites {
                    query_set: qs,
                    beginning_of_pass_write_index: Some(b),
                    end_of_pass_write_index: Some(e),
                });
            let meshes =
                prepared_meshes.ok_or_else(|| io::Error::other("SSAO requires prepared meshes"))?;
            let ssao = self
                .ssao_target
                .as_ref()
                .ok_or_else(|| io::Error::other("SSAO target not initialized"))?;
            encode_depth_only_pass(
                encoder,
                "Camera 1x depth prepass (SSAO)",
                &ssao.camera_depth_view,
                &self.shadow_pipeline,
                &self.skinned_shadow_pipeline,
                &self.camera_depth_caster_group,
                &self.skinned_camera_depth_caster_group,
                &self.instance_buffer,
                &self.skinned_instance_buffer,
                gpu_culled.then_some((
                    &self.culling.culled_instance_buffer,
                    &self.culling.indirect_args_buffer,
                )),
                &self.dynamic_vertex_buffer,
                meshes,
                pre_depth_ts,
            );
            if has_terrain {
                let mut tpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Terrain 1x depth prepass (SSAO/Water)"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &ssao.camera_depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                self.terrain_gpu
                    .draw_depth_only(&mut tpass, &self.lighting_group_flat);
            }
            let ssao_ts = self.gpu_profiler.reserve_pass("SSAO").map(|(qs, b, e)| {
                wgpu::RenderPassTimestampWrites {
                    query_set: qs,
                    beginning_of_pass_write_index: Some(b),
                    end_of_pass_write_index: Some(e),
                }
            });
            let ssao = self
                .ssao_target
                .as_ref()
                .ok_or_else(|| io::Error::other("SSAO target not initialized"))?;
            encode_fullscreen_pass(
                encoder,
                "SSAO screen-space occlusion pass",
                &ssao.ssao_view,
                &self.ssao_pipeline,
                &ssao.sample_depth_group,
                ssao_ts,
            );
            if let (Some(resolved_view), Some(up_group)) = (
                ssao.ssao_resolved_view.as_ref(),
                ssao.upsample_group.as_ref(),
            ) {
                let up_ts = self
                    .gpu_profiler
                    .reserve_pass("SSAOUpsample")
                    .map(|(qs, b, e)| wgpu::RenderPassTimestampWrites {
                        query_set: qs,
                        beginning_of_pass_write_index: Some(b),
                        end_of_pass_write_index: Some(e),
                    });
                encode_fullscreen_pass(
                    encoder,
                    "SSAO bilateral depth-aware upsample",
                    resolved_view,
                    &self.ssao_upsample_pipeline,
                    up_group,
                    up_ts,
                );
            }
        }

        Ok(gpu_culled)
    }
}
