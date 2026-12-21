use super::*;

/// Lower rank draws earlier in `SceneMain` to maximize hardware early-Z rejection
/// while keeping equal-tier groups sorted by `(geometry_id, mat_key)`.
pub(super) fn occluder_sort_rank(local_bounds: [[f32; 3]; 2], model: &[[f32; 4]; 4]) -> u8 {
    let (wmin, wmax) = transform_local_aabb(local_bounds, model);
    let ex = (wmax[0] - wmin[0]).max(0.0);
    let ey = (wmax[1] - wmin[1]).max(0.0);
    let ez = (wmax[2] - wmin[2]).max(0.0);
    let max_face = (ex * ey).max(ey * ez).max(ez * ex);
    let vol = ex * ey * ez;
    if max_face >= 16.0 || vol >= 20.0 {
        0
    } else if max_face >= 4.0 || vol >= 10.0 {
        1
    } else {
        2
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn encode_occluder_depth_pass(
    encoder: &mut wgpu::CommandEncoder,
    depth_view: &wgpu::TextureView,
    rigid_pipeline: &wgpu::RenderPipeline,
    rigid_group: &wgpu::BindGroup,
    instance_buffer: &wgpu::Buffer,
    meshes: &PreparedMeshPass,
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Hi-Z occluder prepass"),
        color_attachments: &[],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth_view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes,
        ..Default::default()
    });
    pass.set_pipeline(rigid_pipeline);
    pass.set_bind_group(0, rigid_group, &[]);
    let mut last_group: Option<usize> = None;
    for &(group_idx, inst_offset_bytes) in &meshes.occluders {
        let group = &meshes.static_groups[group_idx];
        if last_group != Some(group_idx) {
            pass.set_vertex_buffer(0, group.geometry.vertices.slice());
            pass.set_index_buffer(group.geometry.indices.slice(), wgpu::IndexFormat::Uint32);
            last_group = Some(group_idx);
        }
        pass.set_vertex_buffer(1, instance_buffer.slice(inst_offset_bytes..));
        pass.draw_indexed(0..group.geometry.index_count, 0, 0..1);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn encode_depth_only_pass(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    depth_view: &wgpu::TextureView,
    rigid_pipeline: &wgpu::RenderPipeline,
    skinned_pipeline: &wgpu::RenderPipeline,
    rigid_group: &wgpu::BindGroup,
    skinned_group: &wgpu::BindGroup,
    instance_buffer: &wgpu::Buffer,
    skinned_instance_buffer: &wgpu::Buffer,
    indirect_static: Option<(&wgpu::Buffer, &wgpu::Buffer)>,
    dynamic_vertex_buffer: &wgpu::Buffer,
    meshes: &PreparedMeshPass,
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth_view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes,
        ..Default::default()
    });
    if !meshes.static_groups.is_empty() || !meshes.dynamic_draws.is_empty() {
        pass.set_pipeline(rigid_pipeline);
        pass.set_bind_group(0, rigid_group, &[]);
        let mut last_geom: Option<u64> = None;
        for group in &meshes.static_groups {
            let bind_geom = group.geometry_id == u64::MAX || last_geom != Some(group.geometry_id);
            if bind_geom {
                pass.set_vertex_buffer(0, group.geometry.vertices.slice());
                pass.set_index_buffer(group.geometry.indices.slice(), wgpu::IndexFormat::Uint32);
                last_geom = Some(group.geometry_id);
            }
            if let Some((culled_buf, indirect_buf)) = indirect_static {
                pass.set_vertex_buffer(1, culled_buf.slice(group.culled_instance_offset_bytes..));
                pass.draw_indexed_indirect(indirect_buf, group.indirect_offset_bytes);
            } else {
                pass.set_vertex_buffer(1, instance_buffer.slice(group.in_instance_offset_bytes..));
                pass.draw_indexed(
                    0..group.geometry.index_count,
                    0,
                    0..group.total_instance_count,
                );
            }
        }
        for draw in &meshes.dynamic_draws {
            pass.set_vertex_buffer(
                0,
                dynamic_vertex_buffer.slice(
                    draw.vertex_offset_bytes..draw.vertex_offset_bytes + draw.vertex_size_bytes,
                ),
            );
            pass.set_vertex_buffer(1, instance_buffer.slice(draw.instance_offset_bytes..));
            pass.set_index_buffer(draw.indices.indices.slice(), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..draw.indices.index_count, 0, 0..1);
        }
    }
    if !meshes.skinned_batches.is_empty() {
        pass.set_pipeline(skinned_pipeline);
        pass.set_bind_group(0, skinned_group, &[]);
        pass.set_vertex_buffer(1, skinned_instance_buffer.slice(..));
        let mut last_geom: Option<u64> = None;
        for batch in &meshes.skinned_batches {
            if last_geom != Some(batch.sort_key.1) {
                pass.set_vertex_buffer(0, batch.geometry.vertices.slice());
                pass.set_vertex_buffer(2, batch.skin_vertices.slice());
                pass.set_index_buffer(batch.geometry.indices.slice(), wgpu::IndexFormat::Uint32);
                last_geom = Some(batch.sort_key.1);
            }
            pass.draw_indexed(
                0..batch.geometry.index_count,
                0,
                batch.first_instance..batch.first_instance + batch.total_count,
            );
        }
    }
}

pub(super) fn encode_fullscreen_pass(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    target_view: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target_view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes,
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind_group, &[]);
    pass.draw(0..3, 0..1);
}

pub(super) fn draw_grouped_quads<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    draws: &[usize],
    textures: &'a [wgpu::BindGroup],
) {
    let mut start = 0usize;
    while start < draws.len() {
        let texture = draws[start];
        let mut end = start + 1;
        while end < draws.len() && draws[end] == texture {
            end += 1;
        }
        pass.set_bind_group(1, &textures[texture], &[]);
        pass.draw(start as u32 * 6..end as u32 * 6, 0..1);
        start = end;
    }
}

impl GpuRenderCache {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode_hdr_volumetric_and_taa(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        size: FrameSize,
        msaa_active: bool,
        has_shadow: bool,
        quality: crate::mesh::RenderQuality,
        active_lighting: Option<&crate::mesh::MeshLighting>,
        unjittered_lighting: Option<&crate::mesh::MeshLighting>,
    ) {
        let Some(lighting) = active_lighting else {
            return;
        };
        if !quality.volumetric_fog && !quality.taa {
            return;
        }
        let owned_depth_copy: Option<wgpu::TextureView> =
            if !msaa_active && let Some((_, _, _, dtex_view)) = self.depth_target.as_ref() {
                let (copy_tex, copy_view) =
                    self.volumetric_fog_gpu
                        .ensure_depth_copy(device, size.width, size.height);
                encoder.copy_texture_to_texture(
                    dtex_view.texture().as_image_copy(),
                    copy_tex.as_image_copy(),
                    wgpu::Extent3d {
                        width: size.width,
                        height: size.height,
                        depth_or_array_layers: 1,
                    },
                );
                Some(copy_view.clone())
            } else if self.ssao_target.is_some() {
                None
            } else {
                Some(
                    self.volumetric_fog_gpu
                        .ensure_depth_copy(device, size.width, size.height)
                        .1
                        .clone(),
                )
            };
        let depth_for_post: &wgpu::TextureView = match owned_depth_copy.as_ref() {
            Some(view) => view,
            None => match self.ssao_target.as_ref() {
                Some(ssao) => &ssao.camera_depth_view,
                None => return,
            },
        };
        let Some(hdr_targets) = self.hdr_targets.as_ref() else {
            return;
        };
        let hdr_view_ref = &hdr_targets.hdr_view;
        if quality.volumetric_fog {
            let shadow_res = if has_shadow {
                self.shadow_map
                    .as_ref()
                    .map(|sm| (&self.shadow_sample_buffer, &sm.array_view))
            } else {
                None
            };
            self.volumetric_fog_gpu.encode_pass(
                device,
                queue,
                encoder,
                lighting,
                quality,
                &self.local_lights_buffer,
                shadow_res,
                &self.shadow_sampler,
                depth_for_post,
                hdr_view_ref,
            );
            if self.metrics_enabled {
                self.frame_metrics.add_write_buffer_call(1);
            }
        }
        if quality.taa
            && let Some(unjittered) = unjittered_lighting
        {
            self.taa_gpu.encode_resolve_and_copy(
                device,
                queue,
                encoder,
                size.width,
                size.height,
                unjittered.view_projection,
                hdr_view_ref,
                depth_for_post,
                &self.linear_clamp_sampler,
            );
            if self.metrics_enabled {
                self.frame_metrics.add_write_buffer_call(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::occluder_sort_rank;
    use crate::mesh::IDENTITY_MODEL_MATRIX;

    #[test]
    fn occluder_sort_rank_orders_walls_before_small_boxes() {
        let wall = [[-4.5, -2.5, -0.4], [4.5, 2.5, 0.4]];
        let thin_wall = [[-5.0, -1.5, -0.1], [5.0, 1.5, 0.1]];
        let medium_crate = [[-1.2, -1.2, -0.8], [1.2, 1.2, 0.8]];
        let small_box = [[-0.9, -1.1, -0.9], [0.9, 1.1, 0.9]];
        assert_eq!(occluder_sort_rank(wall, &IDENTITY_MODEL_MATRIX), 0);
        assert_eq!(occluder_sort_rank(thin_wall, &IDENTITY_MODEL_MATRIX), 0);
        assert_eq!(occluder_sort_rank(medium_crate, &IDENTITY_MODEL_MATRIX), 1);
        assert_eq!(occluder_sort_rank(small_box, &IDENTITY_MODEL_MATRIX), 2);
    }
}
