//! Water refraction/foam and HDR post-processing (Bloom, Auto-Exposure, ACES + RCAS tonemap).

use super::*;

impl GpuRenderCache {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode_water_and_hdr_post(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        scene_format: wgpu::TextureFormat,
        size: FrameSize,
        msaa_active: bool,
        hdr_active: bool,
        has_water: bool,
        has_shadow: bool,
        quality: crate::mesh::RenderQuality,
        active_lighting: Option<&crate::mesh::MeshLighting>,
        unjittered_lighting: Option<&crate::mesh::MeshLighting>,
    ) -> io::Result<()> {
        if has_water {
            let color_src = if hdr_active {
                self.hdr_targets
                    .as_ref()
                    .ok_or_else(|| io::Error::other("HDR targets not initialized"))?
                    .hdr_view
                    .texture()
            } else {
                self.water_gpu
                    .scene_target_pair()
                    .ok_or_else(|| io::Error::other("Water scene target not initialized"))?
                    .0
            };
            let color_dst_view = if hdr_active {
                &self
                    .hdr_targets
                    .as_ref()
                    .ok_or_else(|| io::Error::other("HDR targets not initialized"))?
                    .hdr_view
            } else {
                view
            };
            let depth_src = if !msaa_active {
                self.depth_target.as_ref().map(|d| d.3.texture())
            } else {
                self.ssao_target
                    .as_ref()
                    .map(|s| s.camera_depth_view.texture())
            };
            self.water_gpu.encode_water_pass(
                encoder,
                color_src,
                color_dst_view,
                depth_src,
                scene_format,
                [size.width, size.height],
            );
        }

        if !hdr_active {
            return Ok(());
        }

        self.encode_hdr_volumetric_and_taa(
            device,
            queue,
            encoder,
            size,
            msaa_active,
            has_shadow,
            quality,
            active_lighting,
            unjittered_lighting,
        );
        let bloom_enabled = quality.bloom;
        let (bloom_w, bloom_h) = {
            let hdr = self
                .hdr_targets
                .as_ref()
                .ok_or_else(|| io::Error::other("HDR targets not initialized"))?;
            (hdr.bloom_width, hdr.bloom_height)
        };
        let effective_exposure = if quality.auto_exposure
            && let Some(l) = unjittered_lighting
        {
            let luma_est =
                (l.light_color[0] * 0.2126 + l.light_color[1] * 0.7152 + l.light_color[2] * 0.0722)
                    * (0.16 + l.ambient * 0.45);
            quality.exposure * self.auto_exposure.update(luma_est, 1.0 / 60.0)
        } else {
            quality.exposure
        };
        let bloom_intensity = if bloom_enabled { 0.42f32 } else { 0.0f32 };
        let params = [
            effective_exposure,
            bloom_intensity,
            1.0 / (bloom_w as f32),
            1.0 / (bloom_h as f32),
        ];
        let fx_params = [
            quality.rcas_sharpness.clamp(0.0, 1.0),
            1.0 / (size.width.max(1) as f32),
            1.0 / (size.height.max(1) as f32),
            0.0f32,
        ];
        let mut post_bytes = [0u8; 32];
        for (i, v) in params.into_iter().chain(fx_params).enumerate() {
            post_bytes[i * 4..i * 4 + 4].copy_from_slice(&v.to_ne_bytes());
        }
        queue.write_buffer(&self.post_uniform_buffer, 0, &post_bytes);
        self.record_cpu_to_gpu_bytes(post_bytes.len() as u64);
        let tonemap_ts = self
            .gpu_profiler
            .reserve_pass("PostTonemap")
            .map(|(qs, b, e)| wgpu::RenderPassTimestampWrites {
                query_set: qs,
                beginning_of_pass_write_index: Some(b),
                end_of_pass_write_index: Some(e),
            });
        let hdr = self
            .hdr_targets
            .as_ref()
            .ok_or_else(|| io::Error::other("HDR targets not initialized"))?;
        let mut post_draws = 1u32;
        if bloom_enabled {
            encode_fullscreen_pass(
                encoder,
                "HDR bloom bright extract",
                &hdr.bloom_a_view,
                &self.post_bright_pipeline,
                &hdr.bright_group,
                None,
            );
            encode_fullscreen_pass(
                encoder,
                "HDR bloom blur horizontal",
                &hdr.bloom_b_view,
                &self.post_blur_h_pipeline,
                &hdr.blur_h_group,
                None,
            );
            encode_fullscreen_pass(
                encoder,
                "HDR bloom blur vertical",
                &hdr.bloom_a_view,
                &self.post_blur_v_pipeline,
                &hdr.blur_v_group,
                None,
            );
            post_draws += 3;
        }
        let tonemap_pipe = self
            .post_tonemap_pipelines
            .get(&format)
            .ok_or_else(|| io::Error::other("Tonemap pipeline not prepared"))?;
        let tonemap_group = if bloom_enabled {
            &hdr.tonemap_bloom_group
        } else {
            &hdr.tonemap_flat_group
        };
        encode_fullscreen_pass(
            encoder,
            "HDR ACES Filmic tone mapping",
            view,
            tonemap_pipe,
            tonemap_group,
            tonemap_ts,
        );
        self.record_post_draws(post_draws);
        Ok(())
    }

    #[inline]
    fn record_cpu_to_gpu_bytes(&mut self, bytes: u64) {
        if self.metrics_enabled {
            self.frame_metrics.cpu_to_gpu_bytes =
                self.frame_metrics.cpu_to_gpu_bytes.saturating_add(bytes);
        }
    }

    #[inline]
    fn record_post_draws(&mut self, count: u32) {
        if self.metrics_enabled {
            self.frame_metrics.draw_calls = self.frame_metrics.draw_calls.saturating_add(count);
            self.frame_metrics.pipeline_switches =
                self.frame_metrics.pipeline_switches.saturating_add(count);
            self.frame_metrics.bind_group_switches =
                self.frame_metrics.bind_group_switches.saturating_add(count);
        }
    }
}
