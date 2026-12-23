//! `egui-wgpu` overlay renderer for the native editor (`luxury-editor`).
//!
//! Renders `egui::FullOutput` onto an existing `wgpu::TextureView` using the
//! same `Device` and `Queue` as `luxury_render::Renderer`.

use egui::{Context, FullOutput, TexturesDelta};
use egui_wgpu::{Renderer, RendererOptions, ScreenDescriptor};
use luxury_render::SurfaceOverlay;

/// Owns the `egui_wgpu::Renderer` state (font atlas, user textures, pipeline)
/// plus any texture deltas produced on frames where presentation was skipped.
pub struct EguiOverlayRenderer {
    renderer: Renderer,
    pending_textures: TexturesDelta,
}

impl EguiOverlayRenderer {
    pub fn new(device: &wgpu::Device, output_format: wgpu::TextureFormat) -> Self {
        Self {
            renderer: Renderer::new(device, output_format, RendererOptions::default()),
            pending_textures: TexturesDelta::default(),
        }
    }

    pub fn queue_textures(&mut self, delta: TexturesDelta) {
        self.pending_textures.append(delta);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_to_view(
        &mut self,
        ctx: &Context,
        mut full_output: FullOutput,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        size: (u32, u32),
    ) {
        let frame_textures = std::mem::take(&mut full_output.textures_delta);
        self.pending_textures.append(frame_textures);
        if size.0 == 0 || size.1 == 0 {
            return;
        }
        let mut textures = std::mem::take(&mut self.pending_textures);
        for (id, deltas) in &textures.set {
            for delta in deltas {
                self.renderer.update_texture(device, queue, *id, delta);
            }
        }
        let screen_descriptor = ScreenDescriptor {
            size_in_pixels: [size.0, size.1],
            pixels_per_point: full_output.pixels_per_point,
        };
        let paint_jobs = ctx.tessellate(full_output.shapes, full_output.pixels_per_point);
        let extra =
            self.renderer
                .update_buffers(device, queue, encoder, &paint_jobs, &screen_descriptor);
        if !extra.is_empty() {
            queue.submit(extra);
        }
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("luxury egui overlay pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: color_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            self.renderer
                .render(&mut pass, &paint_jobs, &screen_descriptor);
        }
        for id in &textures.free {
            self.renderer.free_texture(id);
        }
        textures.clear();
    }

    #[cfg_attr(test, allow(dead_code))]
    pub fn paint_surface_overlay(
        &mut self,
        ctx: &Context,
        full_output: FullOutput,
        overlay: SurfaceOverlay<'_>,
    ) {
        self.paint_to_view(
            ctx,
            full_output,
            overlay.device,
            overlay.queue,
            overlay.encoder,
            overlay.color_view,
            overlay.size,
        );
    }
}

impl Drop for EguiOverlayRenderer {
    fn drop(&mut self) {
        self.pending_textures.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::UiModel;
    use crate::ui::harness::{SCREEN, base_input, click, text_center};
    use luxury_scene::ProjectOwner;
    use std::path::Path;
    use uuid::Uuid;

    fn test_backends() -> wgpu::Backends {
        match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => wgpu::Backends::DX12,
            Ok("vulkan") => wgpu::Backends::VULKAN,
            _ => wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        }
    }

    fn create_device() -> (wgpu::Device, wgpu::Queue) {
        let (_adapter, device, queue) =
            pollster::block_on(luxury_render::create_offscreen_device(test_backends()))
                .expect("GPU device available for offscreen egui test");
        (device, queue)
    }

    fn render_offscreen(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        overlay: &mut EguiOverlayRenderer,
        ctx: &Context,
        full_output: FullOutput,
        width: u32,
        height: u32,
    ) -> Vec<u8> {
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("egui offscreen target"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let bytes_per_row = (width * 4).div_ceil(256) * 256;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("egui offscreen readback"),
            size: u64::from(bytes_per_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let _clear_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui offscreen clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.05,
                            g: 0.08,
                            b: 0.14,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        overlay.paint_to_view(
            ctx,
            full_output,
            device,
            queue,
            &mut encoder,
            &view,
            (width, height),
        );
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            extent,
        );
        queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(5)),
            })
            .expect("offscreen device poll");
        rx.recv_timeout(std::time::Duration::from_secs(1))
            .expect("readback signal")
            .expect("readback map");
        let mapped = buffer
            .slice(..)
            .get_mapped_range()
            .expect("readback mapped range");
        let row = (width * 4) as usize;
        let mut out = Vec::with_capacity(row * height as usize);
        for y in 0..height as usize {
            let start = y * bytes_per_row as usize;
            out.extend_from_slice(&mapped[start..start + row]);
        }
        drop(mapped);
        buffer.unmap();
        out
    }

    #[test]
    #[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
    fn egui_wgpu_renders_editor_panels_over_clear_viewport_offscreen() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/sprite-project");
        let root = std::env::temp_dir().join(format!("luxury-egui-gpu-{}", Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        for file in ["luxury.project.json", "main.scene.json", "checker.png"] {
            std::fs::copy(source.join(file), root.join(file)).unwrap();
        }
        let session = Uuid::from_u128(1);
        let gateway = ProjectOwner::try_acquire(&root)
            .unwrap()
            .into_gateway(session)
            .unwrap();
        let first_id = gateway.scene().entities[0].id;

        let (device, queue) = create_device();
        let mut overlay = EguiOverlayRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb);
        let ctx = Context::default();
        ctx.set_fonts(egui::FontDefinitions::default());
        let mut ui = UiModel::new();
        ui.load_entity(&gateway, first_id);

        let (width, height) = (SCREEN.0 as u32, SCREEN.1 as u32);
        let (_, warmup) = ui.frame(&ctx, base_input(), &gateway);
        overlay.queue_textures(warmup.textures_delta);
        let (_, output_1x) = ui.frame(&ctx, base_input(), &gateway);
        let pixels_1x = render_offscreen(
            &device,
            &queue,
            &mut overlay,
            &ctx,
            output_1x,
            width,
            height,
        );

        let pixel = |buf: &[u8], x: u32, y: u32| -> [u8; 4] {
            let idx = (y as usize * width as usize + x as usize) * 4;
            [buf[idx], buf[idx + 1], buf[idx + 2], buf[idx + 3]]
        };
        let center_px = pixel(&pixels_1x, 340, 200);
        let left_non_clear = (10..150)
            .flat_map(|x| (20..200).map(move |y| (x, y)))
            .filter(|&(x, y)| pixel(&pixels_1x, x, y) != center_px)
            .count();
        let right_non_clear = (520..780)
            .flat_map(|x| (20..300).map(move |y| (x, y)))
            .filter(|&(x, y)| pixel(&pixels_1x, x, y) != center_px)
            .count();
        assert!(
            left_non_clear > 100,
            "left hierarchy panel must render pixels over clear color: {left_non_clear}"
        );
        assert!(
            right_non_clear > 100,
            "right inspector panel must render pixels over clear color: {right_non_clear}"
        );
        for x in (280..420).step_by(20) {
            for y in (100..300).step_by(20) {
                assert_eq!(
                    pixel(&pixels_1x, x, y),
                    center_px,
                    "center viewport at ({x},{y}) must remain unobstructed"
                );
            }
        }

        let (_, shapes) = ui.frame(&ctx, base_input(), &gateway);
        overlay.queue_textures(shapes.textures_delta);
        let zoom_in = text_center(&shapes.shapes, "Zoom +").unwrap();
        let (_, click_out) = ui.frame(&ctx, click(zoom_in), &gateway);
        overlay.queue_textures(click_out.textures_delta);
        let (_, output_zoom) = ui.frame(&ctx, base_input(), &gateway);
        let pixels_zoom = render_offscreen(
            &device,
            &queue,
            &mut overlay,
            &ctx,
            output_zoom,
            width,
            height,
        );
        assert_ne!(
            pixels_1x, pixels_zoom,
            "zoomed editor frame must update GPU pixels"
        );
    }

    fn render_3d_sample_and_panels_offscreen(
        sample_name: &str,
        extra_assets: &[&str],
    ) -> (crate::window::EditorFrame3D, Vec<u8>, u32, u32) {
        use crate::window::build_3d_editor_frame;
        use luxury_render::{
            Depth, FrameRequest, FrameSize, NDC_CAMERA, render_to_buffer_with_overlay,
        };
        use luxury_runtime::{World3D, scene3d_meshes::ModelRenderCache};

        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(sample_name);
        let root = std::env::temp_dir().join(format!("luxury-egui-3d-gpu-{}", Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        for file in ["luxury.project.json", "main.scene.json"] {
            std::fs::copy(source.join(file), root.join(file)).unwrap();
        }
        if !extra_assets.is_empty() {
            std::fs::create_dir(root.join("assets")).unwrap();
            for asset in extra_assets {
                std::fs::copy(
                    source.join("assets").join(asset),
                    root.join("assets").join(asset),
                )
                .unwrap();
            }
        }
        let session = Uuid::from_u128(1);
        let gateway = ProjectOwner::try_acquire(&root)
            .unwrap()
            .into_gateway(session)
            .unwrap();
        let scene3d = gateway.scene().scene3d.as_ref().unwrap();
        let world = World3D::from_scene(scene3d).unwrap();
        let first_body = scene3d.bodies[0].id;

        let (width, height) = (SCREEN.0 as u32, SCREEN.1 as u32);
        let mut cache = ModelRenderCache::new();
        let frame_3d = build_3d_editor_frame(
            &mut cache,
            &world,
            gateway.models(),
            width as f32 / height as f32,
            Some(first_body),
            None,
        )
        .unwrap();

        let (device, queue) = create_device();
        let mut overlay = EguiOverlayRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb);
        let ctx = Context::default();
        ctx.set_fonts(egui::FontDefinitions::default());
        let mut ui = UiModel::new();
        ui.load_body3d(&gateway, first_body);

        let (_, warmup) = ui.frame(&ctx, base_input(), &gateway);
        overlay.queue_textures(warmup.textures_delta);
        let (_, output) = ui.frame(&ctx, base_input(), &gateway);

        let mut request = FrameRequest::new(
            &frame_3d.boxes,
            NDC_CAMERA,
            FrameSize::new(width, height).unwrap(),
        )
        .with_depth(Depth::Test);
        if !frame_3d.meshes.is_empty() {
            request = request.with_mesh_instances(&frame_3d.meshes);
        }
        if let Some(lighting) = frame_3d.lighting {
            request = request.with_mesh_lighting(lighting);
        }
        let pixels =
            render_to_buffer_with_overlay(&device, &queue, request, frame_3d.shadow, |surface| {
                overlay.paint_surface_overlay(&ctx, output, surface);
                Ok(())
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        (frame_3d, pixels, width, height)
    }

    fn assert_editor_3d_regions_non_empty(pixels: &[u8], width: u32) {
        let pixel = |x: u32, y: u32| -> [u8; 4] {
            let idx = (y as usize * width as usize + x as usize) * 4;
            [
                pixels[idx],
                pixels[idx + 1],
                pixels[idx + 2],
                pixels[idx + 3],
            ]
        };
        let bg = [0, 0, 0, 255];
        let left_non_bg = (10..150)
            .flat_map(|x| (20..200).map(move |y| (x, y)))
            .filter(|&(x, y)| pixel(x, y) != bg)
            .count();
        let center_non_bg = (240..460)
            .flat_map(|x| (40..360).map(move |y| (x, y)))
            .filter(|&(x, y)| pixel(x, y) != bg)
            .count();
        let right_non_bg = (520..780)
            .flat_map(|x| (20..300).map(move |y| (x, y)))
            .filter(|&(x, y)| pixel(x, y) != bg)
            .count();
        assert!(left_non_bg > 100, "left panel must draw: {left_non_bg}");
        assert!(
            center_non_bg > 100,
            "3D viewport center must draw 3D scene: {center_non_bg}"
        );
        assert!(right_non_bg > 100, "right panel must draw: {right_non_bg}");
    }

    #[test]
    #[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
    fn egui_wgpu_renders_3d_scene_and_editor_panels_offscreen() {
        let (frame_3d, pixels, width, _) =
            render_3d_sample_and_panels_offscreen("samples/cube3d-project", &[]);
        assert!(frame_3d.meshes.is_empty());
        assert!(frame_3d.shadow.is_none());
        assert_editor_3d_regions_non_empty(&pixels, width);
    }

    #[test]
    #[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
    fn egui_wgpu_renders_3d_gltf_and_shadow_with_editor_panels_offscreen() {
        let (frame_3d, pixels, width, _) = render_3d_sample_and_panels_offscreen(
            "samples/gltf-walk-project",
            &[
                "color.png",
                "triangle.bin",
                "triangle.gltf",
                "walk.bin",
                "walk.gltf",
            ],
        );
        assert!(
            !frame_3d.meshes.is_empty(),
            "gltf-walk-project must build 3D mesh draws for the editor"
        );
        assert!(frame_3d.lighting.is_some());
        assert!(frame_3d.shadow.is_some());
        assert_editor_3d_regions_non_empty(&pixels, width);
    }

    #[test]
    #[ignore = "requires GPU device; dumps temp PPM screenshots when LUXURY_DUMP_UI_SHOTS is set"]
    fn egui_wgpu_renders_hd_and_dpi_editor_layouts_offscreen() {
        use crate::window::build_3d_editor_frame;
        use luxury_render::{
            Depth, FrameRequest, FrameSize, NDC_CAMERA, render_to_buffer_with_overlay,
        };
        use luxury_runtime::{World3D, scene3d_meshes::ModelRenderCache};

        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-walk-project");
        let root = std::env::temp_dir().join(format!("luxury-egui-hd-gpu-{}", Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        for file in ["luxury.project.json", "main.scene.json"] {
            std::fs::copy(source.join(file), root.join(file)).unwrap();
        }
        std::fs::create_dir(root.join("assets")).unwrap();
        for asset in [
            "color.png",
            "triangle.bin",
            "triangle.gltf",
            "walk.bin",
            "walk.gltf",
        ] {
            std::fs::copy(
                source.join("assets").join(asset),
                root.join("assets").join(asset),
            )
            .unwrap();
        }
        let session = Uuid::from_u128(1);
        let gateway = ProjectOwner::try_acquire(&root)
            .unwrap()
            .into_gateway(session)
            .unwrap();
        let scene3d = gateway.scene().scene3d.as_ref().unwrap();
        let world = World3D::from_scene(scene3d).unwrap();
        let first_body = scene3d.bodies[0].id;
        let (device, queue) = create_device();
        let dump_dir = std::env::var_os("LUXURY_DUMP_UI_SHOTS").map(std::path::PathBuf::from);
        if let Some(dir) = &dump_dir {
            std::fs::create_dir_all(dir).unwrap();
        }

        for (tag, width, height, scale) in [
            ("1280x720_dpi100", 1280_u32, 720_u32, 1.0_f32),
            ("1280x720_dpi125", 1280_u32, 720_u32, 1.25_f32),
            ("1280x720_dpi150", 1280_u32, 720_u32, 1.5_f32),
            ("1920x1080_dpi100", 1920_u32, 1080_u32, 1.0_f32),
        ] {
            let mut cache = ModelRenderCache::new();
            let frame_3d = build_3d_editor_frame(
                &mut cache,
                &world,
                gateway.models(),
                width as f32 / height as f32,
                Some(first_body),
                None,
            )
            .unwrap();
            let mut overlay =
                EguiOverlayRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb);
            let ctx = Context::default();
            ctx.set_fonts(egui::FontDefinitions::default());
            let mut ui = UiModel::new();
            ui.ui_scale = scale;
            ui.telemetry.backend_label = "Vulkan";
            ui.telemetry.fps = 144.0;
            ui.telemetry.frame_ms = 6.9;
            ui.telemetry.mesh_instances = frame_3d.meshes.len();
            ui.telemetry.total_bodies = scene3d.bodies.len();
            ui.telemetry.dynamic_bodies = scene3d.bodies.iter().filter(|b| b.dynamic).count();
            ui.console.info("Editor initialized");
            ui.console.warn("Sample warning entry");
            ui.load_body3d(&gateway, first_body);

            let logical_w = width as f32 / scale;
            let logical_h = height as f32 / scale;
            let make_input = || egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(logical_w, logical_h),
                )),
                ..Default::default()
            };
            let (_, warmup) = ui.frame(&ctx, make_input(), &gateway);
            overlay.queue_textures(warmup.textures_delta);
            let (_, output) = ui.frame(&ctx, make_input(), &gateway);
            let mut request = FrameRequest::new(
                &frame_3d.boxes,
                NDC_CAMERA,
                FrameSize::new(width, height).unwrap(),
            )
            .with_depth(Depth::Test);
            if !frame_3d.meshes.is_empty() {
                request = request.with_mesh_instances(&frame_3d.meshes);
            }
            if let Some(lighting) = frame_3d.lighting {
                request = request.with_mesh_lighting(lighting);
            }
            let pixels =
                render_to_buffer_with_overlay(&device, &queue, request, frame_3d.shadow, |s| {
                    overlay.paint_surface_overlay(&ctx, output, s);
                    Ok(())
                })
                .unwrap();
            assert_eq!(pixels.len(), (width * height * 4) as usize);
            if let Some(dir) = &dump_dir {
                let mut ppm = Vec::with_capacity(32 + (width * height * 3) as usize);
                let header = format!("P6\n{width} {height}\n255\n");
                ppm.extend_from_slice(header.as_bytes());
                for chunk in pixels.as_chunks::<4>().0 {
                    ppm.extend_from_slice(&chunk[..3]);
                }
                std::fs::write(dir.join(format!("{tag}.ppm")), ppm).unwrap();
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
