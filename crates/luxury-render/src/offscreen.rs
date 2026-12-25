//! Windowless rendering of a sprite scene into a readable RGBA8 buffer.
//! Uses a real device and queue, but no surface and no window: this is the
//! GPU verification path for CI and tests, and the building block of any
//! future headless capture. Nothing here presents to a screen.
use crate::cache::{EncodeTarget, GpuRenderCache};
use crate::foliage::FoliageDrawData;
use crate::mesh::{
    DirectionalShadow, LocalLight, MAX_LOCAL_LIGHTS, MeshDraw, MeshInstance, MeshLighting,
    RenderQuality, ShadowCascade,
};
use crate::particles::ParticleInstance;
use crate::terrain::TerrainDrawData;
use crate::water::WaterDrawData;
use crate::{OverlayScene, SpriteCamera, SpriteScene, SpriteTexture};
use std::io;

/// Width and height of an offscreen frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameSize {
    pub width: u32,
    pub height: u32,
}

impl FrameSize {
    /// Frames are bounded like surfaces: non-zero, at most 16384 per axis.
    pub const MAX: u32 = 16384;

    pub fn new(width: u32, height: u32) -> io::Result<Self> {
        if width == 0 || height == 0 || width > Self::MAX || height > Self::MAX {
            return Err(invalid(
                "Offscreen frame size must be in 1..=16384 per axis",
            ));
        }
        Ok(Self { width, height })
    }

    /// Row pitch wgpu requires for `copy_texture_to_buffer`: 256-byte aligned.
    pub fn bytes_per_row(&self) -> u32 {
        (self.width * 4).div_ceil(256) * 256
    }
}

/// Whether the offscreen frame carries a depth buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// No depth attachment; quads paint in input order (2D).
    None,
    /// `Depth32Float` attachment, `Less` compare, depth taken from each
    /// corner's `z` (NDC `0..1`). Resolves intersecting and sloped faces per
    /// pixel instead of relying on painter order.
    Test,
}

/// MSAA sample count for the 3D depth-tested pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MsaaSamples {
    /// No multisampling (1x).
    #[default]
    X1,
    /// 4x multisampling with resolve before HUD/overlay and readback.
    X4,
}

impl MsaaSamples {
    pub const fn count(self) -> u32 {
        match self {
            Self::X1 => 1,
            Self::X4 => 4,
        }
    }
}

/// One frame to render without a window.
#[derive(Clone)]
pub struct FrameRequest<'a> {
    /// World-space sprites, projected through `camera`.
    pub scene: &'a SpriteScene,
    pub camera: SpriteCamera,
    pub size: FrameSize,
    pub clear: wgpu::Color,
    pub depth: Depth,
    /// MSAA sample count for the 3D world pass (ignored when `depth == Depth::None`).
    pub msaa: MsaaSamples,
    /// Screen-space overlay painted after the sprites, like the windowed
    /// renderer's HUD pass.
    pub overlay: Option<&'a OverlayScene>,
    /// World-space indexed meshes drawn after the sprites in the same
    /// depth-tested pass, so boxes and meshes occlude each other per pixel.
    /// Requires [`Depth::Test`] and [`FrameRequest::with_mesh_lighting`].
    pub meshes: &'a [MeshFrame],
    /// Resident-cached mesh instances with per-instance transforms.
    pub mesh_instances: &'a [MeshInstance],
    /// The camera and light the mesh pass projects and shades with; a frame
    /// with meshes and no lighting is refused by name.
    pub mesh_lighting: Option<MeshLighting>,
    /// Optional far cascade paired with [`DirectionalShadow`].
    pub shadow_cascade: Option<ShadowCascade>,
    /// Analytical local point and spot lights for the mesh pass.
    pub local_lights: &'a [LocalLight],
    /// Camera-facing 3D billboard particles rendered in the HDR/MSAA depth pass.
    pub particles: &'a [ParticleInstance],
    /// Open-world CDLOD heightfield terrain rendered alongside meshes.
    pub terrain: Option<&'a TerrainDrawData>,
    /// GPU compute scattered grass/foliage blades (`0..120m`) with wind and benders.
    pub foliage: Option<&'a FoliageDrawData>,
    /// AAA Gerstner ocean/lake surface with depth refraction and Beer-Lambert absorption.
    pub water: Option<&'a WaterDrawData>,
    /// Visual quality toggles (HDR/ACES, Bloom, Skybox, IBL, SSAO).
    pub quality: RenderQuality,
    /// Optional per-frame GPU texture upload budget in bytes (`None` = unlimited).
    /// When exceeded after at least one upload, remaining uncached textures use a
    /// 1×1 placeholder for this frame and resume uploading on subsequent frames.
    pub texture_upload_budget: Option<usize>,
}

impl<'a> FrameRequest<'a> {
    /// A depth-less black frame of `scene` through `camera`.
    pub fn new(scene: &'a SpriteScene, camera: SpriteCamera, size: FrameSize) -> Self {
        Self {
            scene,
            camera,
            size,
            clear: wgpu::Color::BLACK,
            depth: Depth::None,
            msaa: MsaaSamples::X1,
            overlay: None,
            meshes: &[],
            mesh_instances: &[],
            mesh_lighting: None,
            shadow_cascade: None,
            local_lights: &[],
            particles: &[],
            terrain: None,
            foliage: None,
            water: None,
            quality: RenderQuality::standard(),
            texture_upload_budget: None,
        }
    }

    pub fn with_particles(mut self, particles: &'a [ParticleInstance]) -> Self {
        self.particles = particles;
        self
    }

    pub fn with_terrain(mut self, terrain: Option<&'a TerrainDrawData>) -> Self {
        self.terrain = terrain;
        self
    }

    pub fn with_foliage(mut self, foliage: Option<&'a FoliageDrawData>) -> Self {
        self.foliage = foliage;
        self
    }

    pub fn with_water(mut self, water: Option<&'a WaterDrawData>) -> Self {
        self.water = water;
        self
    }

    pub fn with_shadow_cascade(mut self, cascade: Option<ShadowCascade>) -> Self {
        self.shadow_cascade = cascade;
        self
    }

    pub fn with_local_lights(mut self, lights: &'a [LocalLight]) -> Self {
        self.local_lights = lights;
        self
    }

    pub fn with_quality(mut self, quality: RenderQuality) -> Self {
        self.quality = quality;
        self
    }

    /// Limits per-frame uncached mesh texture uploads to `bytes` (`None` = unlimited).
    pub fn with_texture_upload_budget(mut self, bytes: Option<usize>) -> Self {
        self.texture_upload_budget = bytes;
        self
    }

    pub fn with_depth(mut self, depth: Depth) -> Self {
        self.depth = depth;
        self
    }

    pub fn with_msaa(mut self, msaa: MsaaSamples) -> Self {
        self.msaa = msaa;
        self
    }

    pub fn with_overlay(mut self, overlay: &'a OverlayScene) -> Self {
        self.overlay = Some(overlay);
        self
    }

    /// Adds indexed meshes to the frame; the pass must be [`Depth::Test`]
    /// and the lighting must be set, both checked when the frame is
    /// rendered.
    pub fn with_meshes(mut self, meshes: &'a [MeshFrame]) -> Self {
        self.meshes = meshes;
        self
    }

    /// Adds resident-cached mesh instances with per-instance transforms.
    pub fn with_mesh_instances(mut self, mesh_instances: &'a [MeshInstance]) -> Self {
        self.mesh_instances = mesh_instances;
        self
    }

    /// The camera projection and the light the mesh pass shades with.
    pub fn with_mesh_lighting(mut self, lighting: MeshLighting) -> Self {
        self.mesh_lighting = Some(lighting);
        self
    }
}

/// One indexed mesh of a frame: the world-space draw and its texture.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshFrame {
    pub mesh: MeshDraw,
    pub texture: SpriteTexture,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// Detailed timing breakdown (in nanoseconds) for an offscreen frame:
/// GPU command encoding + submission + execution vs texture readback.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OffscreenTimings {
    pub gpu_render_ns: u64,
    pub readback_ns: u64,
}

/// Renders [`FrameRequest`] into a tightly packed RGBA8 (sRGB, top row first)
/// buffer: sprites, then meshes, then the overlay. Blocks until GPU readback;
/// a device that cannot finish within five seconds is an error.
pub fn render_to_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    request: FrameRequest<'_>,
) -> io::Result<Vec<u8>> {
    render_frame(device, queue, request, None, |_| Ok(())).map(|(pixels, _)| pixels)
}

/// Like [`render_to_buffer`], invoking `paint` with a [`crate::SurfaceOverlay`]
/// on the same command encoder and target view before readback.
pub fn render_to_buffer_with_overlay(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    request: FrameRequest<'_>,
    shadow: Option<DirectionalShadow>,
    paint: impl FnOnce(crate::SurfaceOverlay<'_>) -> io::Result<()>,
) -> io::Result<Vec<u8>> {
    render_frame(device, queue, request, shadow, paint).map(|(pixels, _)| pixels)
}

/// Like [`render_to_buffer_with_overlay`], returning GPU render vs readback
/// timings alongside the RGBA8 pixel buffer.
pub fn render_to_buffer_with_overlay_timed(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    request: FrameRequest<'_>,
    shadow: Option<DirectionalShadow>,
    paint: impl FnOnce(crate::SurfaceOverlay<'_>) -> io::Result<()>,
) -> io::Result<(Vec<u8>, OffscreenTimings)> {
    render_frame(device, queue, request, shadow, paint)
}

/// Like [`render_to_buffer`], with one directional hard-shadow map. All
/// meshes cast and receive using the same world-space geometry; sprites
/// (including projected boxes) and the overlay neither cast nor receive.
/// Shadows attenuate only direct light. Requires at least one mesh, depth
/// testing, and mesh lighting. This is an offscreen path, not native presentation.
pub fn render_shadowed_to_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    request: FrameRequest<'_>,
    shadow: DirectionalShadow,
) -> io::Result<Vec<u8>> {
    render_frame(device, queue, request, Some(shadow), |_| Ok(())).map(|(pixels, _)| pixels)
}

/// Persistent offscreen renderer reusing GPU shaders, pipelines, textures,
/// static geometry buffers, and render targets across frames.
pub struct OffscreenRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    cache: GpuRenderCache,
    validated_cache: crate::metrics::ValidatedSurfaceCache,
}

impl OffscreenRenderer {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let cache = GpuRenderCache::new(&device, &queue);
        Self {
            device,
            queue,
            cache,
            validated_cache: crate::metrics::ValidatedSurfaceCache::default(),
        }
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub fn vram_stats(&self) -> crate::allocator::VramStats {
        self.cache.vram_stats()
    }

    pub fn gpu_profile(&self) -> crate::graph::GpuFrameProfile {
        self.cache.gpu_profile()
    }

    pub fn culling_stats(&self) -> crate::culling::CullingStats {
        self.cache.culling_stats()
    }

    pub fn set_metrics_enabled(&mut self, enabled: bool) {
        self.cache.metrics_enabled = enabled;
        if !enabled {
            self.cache.frame_metrics.reset();
        }
    }

    pub fn last_frame_metrics(&self) -> crate::metrics::RenderFrameMetrics {
        self.cache.frame_metrics
    }

    /// Atomically reloads a WGSL shader inside a `wgpu` validation error scope,
    /// preserving the Last-Known-Good pipeline on any syntax/type/layout failure.
    pub fn reload_shader(
        &mut self,
        shader: crate::ReloadableShader,
        wgsl: &str,
    ) -> Result<(), crate::ShaderReloadError> {
        self.cache.reload_shader(&self.device, shader, wgsl)
    }

    /// Evicts updated geometry/texture IDs so the next frame uploads fresh GPU buffers.
    pub fn invalidate_cached_assets(&mut self, geometry_ids: &[u64], texture_ids: &[u64]) {
        self.cache
            .invalidate_cached_assets(geometry_ids, texture_ids);
    }

    /// Encodes and submits a full 3D frame without synchronous pixel readback,
    /// using the exact same `GpuRenderCache`, non-blocking 3-slot timestamp
    /// profiler, and frame metrics as windowed rendering (zero DWM `acquire_ms`).
    pub fn render_benchmark_frame(
        &mut self,
        request: FrameRequest<'_>,
        shadow: Option<DirectionalShadow>,
    ) -> io::Result<()> {
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let t_val = std::time::Instant::now();
        crate::validate_surface_3d_budget_cached(
            &mut self.validated_cache,
            request.size,
            request.meshes,
            request.mesh_instances,
        )?;
        self.cache.skip_instance_validation = true;
        let val_ms = t_val.elapsed().as_secs_f64() * 1e3;
        if self.cache.metrics_enabled {
            self.cache.frame_metrics.reset();
            self.cache.frame_metrics.validate_ms = val_ms;
            self.cache.frame_metrics.surface_validates =
                u32::try_from(request.mesh_instances.len() + request.meshes.len())
                    .unwrap_or(u32::MAX);
        }
        let size = request.size;
        let (_, view) = self
            .cache
            .ensure_offscreen_target(&self.device, size, format);
        let view = view.clone();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.cache.encode_scene(
            EncodeTarget {
                device: &self.device,
                queue: &self.queue,
                format,
                encoder: &mut encoder,
                view: &view,
            },
            request,
            shadow,
        )?;
        let t_sub = std::time::Instant::now();
        self.queue.submit([encoder.finish()]);
        if self.cache.metrics_enabled {
            self.cache.frame_metrics.submit_ms = t_sub.elapsed().as_secs_f64() * 1e3;
        }
        self.cache.arm_profiler_readback();
        let t_poll = std::time::Instant::now();
        let _ = self.device.poll(wgpu::PollType::Poll);
        if self.cache.metrics_enabled {
            self.cache.frame_metrics.poll_ms = t_poll.elapsed().as_secs_f64() * 1e3;
        }
        self.cache.poll_async_readbacks();
        Ok(())
    }

    pub fn render_to_buffer_with_overlay(
        &mut self,
        request: FrameRequest<'_>,
        shadow: Option<DirectionalShadow>,
        paint: impl FnOnce(crate::SurfaceOverlay<'_>) -> io::Result<()>,
    ) -> io::Result<Vec<u8>> {
        self.render_to_buffer_with_overlay_timed(request, shadow, paint)
            .map(|(pixels, _)| pixels)
    }

    pub fn render_to_buffer_with_overlay_timed(
        &mut self,
        request: FrameRequest<'_>,
        shadow: Option<DirectionalShadow>,
        paint: impl FnOnce(crate::SurfaceOverlay<'_>) -> io::Result<()>,
    ) -> io::Result<(Vec<u8>, OffscreenTimings)> {
        render_frame_cached(
            &self.device,
            &self.queue,
            &mut self.cache,
            request,
            shadow,
            paint,
        )
    }

    /// Pre-compiles pipelines and uploads cached textures/geometries for
    /// `request` without readback so frame 0 runs at steady-state latency.
    pub fn warmup_3d(
        &mut self,
        request: FrameRequest<'_>,
        shadow: Option<&DirectionalShadow>,
    ) -> io::Result<()> {
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        validate_scene_frame(&self.device, &request, shadow)?;
        self.cache
            .warmup_3d(&self.device, &self.queue, format, request, shadow)
    }
}

fn render_frame(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    request: FrameRequest<'_>,
    shadow: Option<DirectionalShadow>,
    paint: impl FnOnce(crate::SurfaceOverlay<'_>) -> io::Result<()>,
) -> io::Result<(Vec<u8>, OffscreenTimings)> {
    let mut cache = GpuRenderCache::new(device, queue);
    render_frame_cached(device, queue, &mut cache, request, shadow, paint)
}

fn render_frame_cached(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    cache: &mut GpuRenderCache,
    request: FrameRequest<'_>,
    shadow: Option<DirectionalShadow>,
    paint: impl FnOnce(crate::SurfaceOverlay<'_>) -> io::Result<()>,
) -> io::Result<(Vec<u8>, OffscreenTimings)> {
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    validate_scene_frame(device, &request, shadow.as_ref())?;
    let size = request.size;
    let t_render = std::time::Instant::now();
    let (_, view) = cache.ensure_offscreen_target(device, size, format);
    let view = view.clone();
    let mut encoder = device.create_command_encoder(&Default::default());
    cache.encode_scene(
        EncodeTarget {
            device,
            queue,
            format,
            encoder: &mut encoder,
            view: &view,
        },
        request,
        shadow,
    )?;
    paint(crate::SurfaceOverlay {
        device,
        queue,
        encoder: &mut encoder,
        color_view: &view,
        format,
        size: (size.width, size.height),
    })?;
    queue.submit([encoder.finish()]);
    cache.arm_profiler_readback();
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(5)),
        })
        .map_err(|_| invalid("Offscreen frame did not finish within five seconds"))?;
    cache.poll_async_readbacks();
    let gpu_render_ns = u64::try_from(t_render.elapsed().as_nanos()).unwrap_or(u64::MAX);

    let t_readback = std::time::Instant::now();
    let bytes_per_row = size.bytes_per_row();
    let readback_bytes = u64::from(bytes_per_row) * u64::from(size.height);
    let _ = cache.ensure_offscreen_target(device, size, format);
    let _ = cache.ensure_readback_buffer(device, readback_bytes);
    let (target, _) = cache.ensure_offscreen_target(device, size, format);
    let target = target.clone();
    let buffer = cache.ensure_readback_buffer(device, readback_bytes).clone();
    let copy_encoder = device.create_command_encoder(&Default::default());
    let pixels = read_back(
        device,
        queue,
        copy_encoder,
        &target,
        &buffer,
        size,
        bytes_per_row,
    )?;
    let readback_ns = u64::try_from(t_readback.elapsed().as_nanos()).unwrap_or(u64::MAX);
    Ok((
        pixels,
        OffscreenTimings {
            gpu_render_ns,
            readback_ns,
        },
    ))
}

pub(crate) fn validate_scene_frame(
    device: &wgpu::Device,
    request: &FrameRequest<'_>,
    shadow: Option<&DirectionalShadow>,
) -> io::Result<()> {
    let has_meshes = !request.meshes.is_empty() || !request.mesh_instances.is_empty();
    let has_terrain = request.terrain.is_some();
    let has_foliage = request.foliage.is_some();
    let has_water = request.water.is_some();
    if let Some(shadow) = shadow {
        if !has_meshes {
            return Err(invalid("Directional shadows require at least one mesh"));
        }
        shadow.validate(device.limits().max_texture_dimension_2d)?;
    }
    if (has_meshes || has_terrain || has_foliage || has_water) && request.depth != Depth::Test {
        return Err(invalid(
            "Meshes, terrain, foliage, and water need Depth::Test: without a depth buffer triangles resolve by draw order",
        ));
    }
    let mesh_lighting = request.mesh_lighting.as_ref();
    if (has_meshes || has_terrain || has_foliage || has_water) && mesh_lighting.is_none() {
        return Err(invalid(
            "Meshes, terrain, foliage, and water need lighting: with_mesh_lighting sets the camera and the light",
        ));
    }
    if let Some(lighting) = mesh_lighting {
        lighting.validate()?;
    }
    if let Some(cascade) = &request.shadow_cascade {
        if shadow.is_none() {
            return Err(invalid(
                "Shadow cascade requires a primary DirectionalShadow",
            ));
        }
        cascade.validate()?;
    }
    if request.local_lights.len() > MAX_LOCAL_LIGHTS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Too many local lights (max {MAX_LOCAL_LIGHTS})"),
        ));
    }
    for light in request.local_lights {
        light.validate()?;
    }
    Ok(())
}

/// One depth-tested indexed mesh frame to render without a window.
#[derive(Clone)]
pub struct MeshFrameRequest<'a> {
    /// The mesh in world space.
    pub mesh: &'a MeshDraw,
    /// The mesh's single texture (the material's base color).
    pub texture: &'a SpriteTexture,
    /// The camera projection and the light.
    pub lighting: MeshLighting,
    pub size: FrameSize,
    pub clear: wgpu::Color,
}

/// Renders [`MeshFrameRequest`] into a new RGBA8 buffer with the same layout
/// and guarantees as [`render_to_buffer`]: depth is always attached and
/// tested, so triangles resolve per pixel regardless of index order.
pub fn render_mesh_to_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    request: MeshFrameRequest<'_>,
) -> io::Result<Vec<u8>> {
    request.lighting.validate()?;
    request.mesh.validate()?;
    let scene = SpriteScene::default();
    let frame = [MeshFrame {
        mesh: request.mesh.clone(),
        texture: request.texture.clone(),
    }];
    let frame_req = FrameRequest::new(&scene, SpriteCamera::default(), request.size)
        .with_depth(Depth::Test)
        .with_meshes(&frame)
        .with_mesh_lighting(request.lighting);
    let mut frame_req = frame_req;
    frame_req.clear = request.clear;
    render_to_buffer(device, queue, frame_req)
}

/// Submits `encoder`, copies `target` into `buffer` and maps it: the shared
/// tail of every offscreen frame.
fn read_back(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mut encoder: wgpu::CommandEncoder,
    target: &wgpu::Texture,
    buffer: &wgpu::Buffer,
    size: FrameSize,
    bytes_per_row: u32,
) -> io::Result<Vec<u8>> {
    let extent = wgpu::Extent3d {
        width: size.width,
        height: size.height,
        depth_or_array_layers: 1,
    };
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(size.height),
            },
        },
        extent,
    );
    queue.submit([encoder.finish()]);
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(5)),
        })
        .map_err(|_| invalid("Offscreen frame did not finish within five seconds"))?;
    receiver
        .recv_timeout(std::time::Duration::from_secs(1))
        .map_err(|_| invalid("Offscreen readback did not complete"))?
        .map_err(|_| invalid("Offscreen readback buffer mapping failed"))?;
    let source = buffer
        .slice(..)
        .get_mapped_range()
        .map_err(|_| invalid("Offscreen readback buffer range mapping failed"))?;
    let row = (size.width * 4) as usize;
    let mut pixels = Vec::with_capacity(row * size.height as usize);
    for y in 0..size.height as usize {
        let start = y * bytes_per_row as usize;
        pixels.extend_from_slice(&source[start..start + row]);
    }
    drop(source);
    buffer.unmap();
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_size_validates_bounds_and_aligns_rows() {
        assert!(FrameSize::new(0, 1).is_err());
        assert!(FrameSize::new(1, 0).is_err());
        assert!(FrameSize::new(16385, 1).is_err());
        assert_eq!(FrameSize::new(16384, 16384).unwrap().bytes_per_row(), 65536);
        assert_eq!(FrameSize::new(64, 64).unwrap().bytes_per_row(), 256);
        assert_eq!(FrameSize::new(65, 1).unwrap().bytes_per_row(), 512);
        assert_eq!(FrameSize::new(1, 1).unwrap().bytes_per_row(), 256);
    }
}
