//! Desktop surface renderer for 2D sprites and bounded depth-tested 3D frames.
pub mod allocator;
pub mod atmosphere;
mod cache;
pub mod capture;
pub mod clustered;
pub mod culling;
pub mod foliage;
pub mod graph;
pub mod impostor;
mod mesh;
pub mod metrics;
mod offscreen;
mod particles;
mod scene3d;
mod shadow;
mod sprite;
pub mod taa;
pub mod terrain;
#[cfg(test)]
mod tests;
pub mod volumetric_fog;
pub mod water;
pub use allocator::VramStats;
pub use atmosphere::{DayNightParams, EvaluatedSky, evaluate_day_night_sky};
pub use cache::{
    MipLevel, ReloadableShader, ShaderReloadError, generate_linear_mipmaps, generate_srgb_mipmaps,
};
pub use capture::{AviSummary, AviWriter};
pub use culling::CullingStats;
pub use foliage::{FoliageDrawData, MAX_FOLIAGE_BENDERS};
pub use graph::{
    CompiledRenderGraph, GpuFrameProfile, PassKind, PassTiming, RenderGraph, TransientTextureDesc,
};
pub use impostor::{
    OctahedralImpostorAtlas, bake_octahedral_impostor_atlas, build_impostor_billboard_mesh,
    decode_octahedral_hemisphere, encode_octahedral_hemisphere,
};
pub use mesh::{
    AtmosphereParams, DirectionalShadow, FrustumPlanes, IDENTITY_MODEL_MATRIX,
    IDENTITY_NORMAL_MATRIX, IDENTITY_SKIN_PALETTE, LocalLight, LocalLightKind, MAX_LOCAL_LIGHTS,
    MAX_MESH_INDICES, MAX_MESH_VERTICES, MAX_SHADOW_CASCADES, MAX_SKIN_JOINTS, MESH_VERTEX_BYTES,
    MeshDraw, MeshInstance, MeshLighting, MeshVertex, PbrMaterialTextures, RenderQuality,
    ShadowCascade, SkinVertex, prioritize_local_lights, transform_local_aabb,
};
pub use metrics::RenderFrameMetrics;
pub use offscreen::{
    Depth, FrameRequest, FrameSize, MeshFrame, MeshFrameRequest, MsaaSamples, OffscreenRenderer,
    OffscreenTimings, render_mesh_to_buffer, render_shadowed_to_buffer, render_to_buffer,
    render_to_buffer_with_overlay, render_to_buffer_with_overlay_timed,
};
pub use particles::{MAX_PARTICLES, ParticleInstance};
pub use scene3d::{
    Backfaces, Box3, NDC_CAMERA, OrientedBox3, clip_to_frustum, polygon_quads,
    scene3d_oriented_quads_clipped, scene3d_quads, scene3d_quads_clipped,
};
use sprite::{OverlayBatch, SpriteBatch};
pub use sprite::{OverlayQuad, OverlayScene, SpriteCamera, SpriteQuad, SpriteScene, SpriteTexture};
pub use taa::{AutoExposureState, apply_projection_jitter, halton_jitter_ndc};
pub use terrain::{TerrainDrawData, TerrainLayerGpu, TerrainNodeGpu};
pub use volumetric_fog::{
    FROXEL_COUNT, FROXEL_X, FROXEL_Y, FROXEL_Z, froxel_index, froxel_slice_depth,
};
pub use water::WaterDrawData;

use std::{
    error::Error,
    io,
    sync::{Arc, mpsc},
};

pub use wgpu::{Backends, PresentMode};

/// Requested swapchain presentation policy for windowed rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PresentModePreference {
    /// VSync (FIFO): safe default, prevents tearing and never drops frames.
    #[default]
    Fifo,
    /// Low-latency triple-buffered VSync (`Mailbox`), falling back to `Immediate` or `Fifo`.
    Mailbox,
    /// Uncapped / tear-allowed (`Immediate`), falling back to `Mailbox` or `Fifo`.
    Immediate,
}

/// Renderer operation result. Errors include validation, surface lifecycle and
/// host overlay callback failures; callers should surface context rather than
/// retrying a failed frame blindly.
pub type RenderResult<T> = Result<T, Box<dyn Error>>;

/// Borrowed context for a host-owned overlay pass on an already encoded frame.
/// The renderer retains ownership of surface acquisition and presentation.
pub struct SurfaceOverlay<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub color_view: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    /// Physical surface dimensions in pixels.
    pub size: (u32, u32),
}

/// Transient content of one depth-tested native frame, using the current
/// physical surface extent. The frame owns no window or renderer resources.
pub struct SurfaceFrame3D<'a> {
    /// Projected box/trigger quads and their textures. Use [`NDC_CAMERA`]
    /// for clip-space quads produced by [`scene3d_quads_clipped`].
    pub scene: &'a SpriteScene,
    pub camera: SpriteCamera,
    /// World-space meshes; they depth-test against the box quads.
    pub meshes: &'a [MeshFrame],
    /// Resident-cached mesh instances with per-instance transforms.
    pub mesh_instances: &'a [MeshInstance],
    /// Required when `meshes` or `mesh_instances` is not empty.
    pub lighting: Option<MeshLighting>,
    /// Screen-space overlay, drawn last without writing depth.
    pub overlay: Option<&'a OverlayScene>,
    /// Optional hard shadows for meshes only; needs at least one mesh.
    pub shadow: Option<DirectionalShadow>,
    /// Optional far cascade paired with [`Self::shadow`].
    pub shadow_cascade: Option<ShadowCascade>,
    /// Local analytical point and spot lights for the frame.
    pub local_lights: &'a [LocalLight],
    /// Camera-facing 3D billboard particles rendered in the HDR/MSAA depth pass.
    pub particles: &'a [ParticleInstance],
    /// Optional open-world CDLOD terrain payload.
    pub terrain: Option<&'a TerrainDrawData>,
    /// Optional GPU-scattered grass/foliage (`0..120m`).
    pub foliage: Option<&'a FoliageDrawData>,
    /// Optional Gerstner water surface (`refraction`, `Beer-Lambert`, `foam`).
    pub water: Option<&'a WaterDrawData>,
}

/// Returns candidate backend masks in engine priority order: Vulkan first,
/// then DirectX 12, then any remaining requested backends.
pub fn backend_candidates(requested: Backends) -> Vec<Backends> {
    let available = requested & wgpu::Instance::enabled_backend_features();
    let mut order = Vec::new();
    if available.contains(Backends::VULKAN) {
        order.push(Backends::VULKAN);
    }
    if available.contains(Backends::DX12) {
        order.push(Backends::DX12);
    }
    let rest = available - (Backends::VULKAN | Backends::DX12);
    if !rest.is_empty() {
        order.push(rest);
    }
    order
}

fn required_adapter_limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let al = adapter.limits();
    wgpu::Limits {
        max_storage_buffers_per_shader_stage: al.max_storage_buffers_per_shader_stage.min(8),
        max_storage_buffer_binding_size: al.max_storage_buffer_binding_size.min(128 << 20),
        max_uniform_buffer_binding_size: al.max_uniform_buffer_binding_size.min(64 << 10),
        ..wgpu::Limits::downlevel_defaults()
    }
    .using_resolution(al)
}

/// Creates a windowless GPU device following [`backend_candidates`] priority
/// (Vulkan before DX12 when both are requested).
pub async fn create_offscreen_device(
    requested: Backends,
) -> RenderResult<(wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
    let candidates = backend_candidates(requested);
    if candidates.is_empty() {
        return Err(
            io::Error::other("No requested GPU backend is compiled for this platform").into(),
        );
    }
    let mut last_error: Option<Box<dyn Error>> = None;
    for candidate in candidates {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = candidate;
        let instance = wgpu::Instance::new(descriptor);
        let adapter = match instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: None,
                ..Default::default()
            })
            .await
        {
            Ok(adapter) => adapter,
            Err(error) => {
                last_error = Some(Box::new(error));
                continue;
            }
        };
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("LuxuryEngine offscreen"),
                required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
                required_limits: required_adapter_limits(&adapter),
                ..Default::default()
            })
            .await?;
        return Ok((adapter, device, queue));
    }
    Err(last_error.unwrap_or_else(|| io::Error::other("No compatible GPU adapter found").into()))
}

/// Owns a surface and its GPU resources. Call on the window/event-loop thread.
///
/// Device loss and validation/OOM errors are terminal; the caller should report
/// the error and shut down, rather than silently claiming a presented frame.
pub struct Renderer {
    surface: Option<wgpu::Surface<'static>>,
    instance: wgpu::Instance,
    target: Box<dyn Fn() -> wgpu::SurfaceTarget<'static>>,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    size: Option<(u32, u32)>,
    max_dimension: u32,
    errors: mpsc::Receiver<String>,
    failure: Option<String>,
    surface_format: Option<wgpu::TextureFormat>,
    present_mode_pref: PresentModePreference,
    active_present_mode: wgpu::PresentMode,
    msaa: MsaaSamples,
    quality: RenderQuality,
    texture_upload_budget: Option<usize>,
    sprites: Option<SpriteBatch>,
    overlay: Option<OverlayBatch>,
    sprite_camera: SpriteCamera,
    surface_budget_cache: metrics::ValidatedSurfaceCache,
    cache: cache::GpuRenderCache,
}

impl Renderer {
    /// Creates a renderer from an owned, cloneable window handle (e.g. Arc<Window>).
    /// Width/height are physical pixels. Either zero dimension suspends rendering.
    /// Returns an error for unavailable backends/adapters or unsupported dimensions.
    pub async fn new(
        target: impl Into<wgpu::SurfaceTarget<'static>> + Clone + 'static,
        width: u32,
        height: u32,
        backends: Backends,
    ) -> RenderResult<Self> {
        let candidates = backend_candidates(backends);
        if candidates.is_empty() {
            return Err(
                io::Error::other("No requested GPU backend is compiled for this platform").into(),
            );
        }
        let mut selected = None;
        let mut last_error: Option<Box<dyn Error>> = None;
        for candidate in candidates {
            let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
            descriptor.backends = candidate;
            let instance = wgpu::Instance::new(descriptor);
            let surface = match instance.create_surface(target.clone()) {
                Ok(surface) => surface,
                Err(error) => {
                    last_error = Some(Box::new(error));
                    continue;
                }
            };
            match instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    compatible_surface: Some(&surface),
                    ..Default::default()
                })
                .await
            {
                Ok(adapter) => {
                    selected = Some((instance, surface, adapter));
                    break;
                }
                Err(error) => {
                    drop(surface);
                    last_error = Some(Box::new(error));
                }
            }
        }
        let (instance, surface, adapter) = selected.ok_or_else(|| {
            last_error.unwrap_or_else(|| io::Error::other("No compatible GPU adapter found").into())
        })?;
        let info = adapter.get_info();
        eprintln!(
            "GPU: name={:?}, backend={:?}, type={:?}, driver={:?}, driver_info={:?}",
            info.name, info.backend, info.device_type, info.driver, info.driver_info
        );
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("LuxuryEngine renderer"),
                required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
                required_limits: required_adapter_limits(&adapter),
                ..Default::default()
            })
            .await?;

        // Only the first fatal error matters; callbacks must never block or panic.
        let (sender, errors) = mpsc::sync_channel(1);
        let lost_sender = sender.clone();
        device.set_device_lost_callback(move |reason, message| {
            let _ = lost_sender.try_send(format!("GPU device lost ({reason:?}): {message}"));
        });
        device.on_uncaptured_error(Arc::new(move |error| {
            let _ = sender.try_send(format!("GPU error: {error}"));
        }));

        // ponytail: cap bootstrap swapchains at 8192 pixels per axis; revisit with
        // a measured render-target memory budget when scene rendering is added.
        let max_dimension = device.limits().max_texture_dimension_2d.min(8192);
        let size = surface_size(width, height, max_dimension)?;
        let cache = cache::GpuRenderCache::new(&device, &queue);
        let mut renderer = Self {
            surface: Some(surface),
            instance,
            target: Box::new(move || target.clone().into()),
            adapter,
            device,
            queue,
            size,
            max_dimension,
            errors,
            failure: None,
            surface_format: None,
            present_mode_pref: PresentModePreference::Fifo,
            active_present_mode: wgpu::PresentMode::Fifo,
            msaa: MsaaSamples::X4,
            quality: RenderQuality::cinematic(),
            texture_upload_budget: None,
            sprites: None,
            overlay: None,
            sprite_camera: SpriteCamera::default(),
            surface_budget_cache: metrics::ValidatedSurfaceCache::default(),
            cache,
        };
        renderer.configure()?;
        Ok(renderer)
    }

    /// Selects the surface present mode preference and reconfigures the swapchain.
    /// Returns the actual [`PresentMode`] supported and activated on this surface.
    pub fn set_present_mode(
        &mut self,
        preference: PresentModePreference,
    ) -> RenderResult<wgpu::PresentMode> {
        self.present_mode_pref = preference;
        self.configure()?;
        Ok(self.active_present_mode)
    }

    /// Currently active swapchain [`PresentMode`].
    pub fn present_mode(&self) -> wgpu::PresentMode {
        self.active_present_mode
    }

    /// Selects the MSAA sample count for 3D depth-tested rendering (`X1` or `X4`).
    pub fn set_msaa(&mut self, msaa: MsaaSamples) {
        self.msaa = msaa;
    }

    /// Configures 3D visual quality features (HDR/ACES, Bloom, Skybox, IBL, SSAO).
    pub fn set_quality(&mut self, quality: RenderQuality) {
        self.quality = quality;
    }

    /// Returns the active 3D visual quality configuration.
    pub fn quality(&self) -> RenderQuality {
        self.quality
    }

    /// Returns resident GPU mega-buffer and texture VRAM statistics.
    pub fn vram_stats(&self) -> VramStats {
        self.cache.vram_stats()
    }

    /// Returns latest non-blocking hardware GPU pass timings (when supported).
    pub fn gpu_profile(&self) -> GpuFrameProfile {
        self.cache.gpu_profile()
    }

    /// Borrows the latest hardware GPU pass timings without allocating.
    pub fn last_gpu_profile(&self) -> &GpuFrameProfile {
        self.cache.last_gpu_profile()
    }

    /// Enables or disables zero-allocation per-frame timing and draw counters.
    pub fn set_metrics_enabled(&mut self, enabled: bool) {
        self.cache.metrics_enabled = enabled;
        if !enabled {
            self.cache.frame_metrics.reset();
        }
    }

    /// Returns the timing and submission counters from the most recent frame.
    pub fn last_frame_metrics(&self) -> RenderFrameMetrics {
        self.cache.frame_metrics
    }

    /// Returns latest non-blocking GPU frustum + Hi-Z occlusion culling stats.
    pub fn culling_stats(&self) -> CullingStats {
        self.cache.culling_stats()
    }

    /// Limits per-frame uncached mesh texture uploads to `bytes` (`None` = unlimited).
    pub fn set_texture_upload_budget(&mut self, bytes: Option<usize>) {
        self.texture_upload_budget = bytes;
    }

    /// Atomically reloads a WGSL shader and rebuilds its cached pipelines inside a
    /// `wgpu` validation error scope. Keeps the Last-Known-Good pipeline on any error.
    pub fn reload_shader(
        &mut self,
        shader: ReloadableShader,
        wgsl: &str,
    ) -> Result<(), ShaderReloadError> {
        self.cache.reload_shader(&self.device, shader, wgsl)
    }

    /// Evicts updated geometry/texture IDs from the GPU cache so the next frame uploads
    /// fresh bytes while keeping stable IDs intact.
    pub fn invalidate_cached_assets(&mut self, geometry_ids: &[u64], texture_ids: &[u64]) {
        self.cache
            .invalidate_cached_assets(geometry_ids, texture_ids);
    }

    /// Effective MSAA sample count supported on the current adapter/surface format.
    pub fn effective_msaa(&self) -> MsaaSamples {
        let Some(format) = self.surface_format else {
            return MsaaSamples::X1;
        };
        if self.msaa == MsaaSamples::X4 && supports_msaa_x4(&self.adapter, format) {
            MsaaSamples::X4
        } else {
            MsaaSamples::X1
        }
    }

    /// Updates physical pixel dimensions; zero suspends without configuring a
    /// zero-sized surface. Invalid sizes suspend rendering and return an error.
    pub fn resize(&mut self, width: u32, height: u32) -> RenderResult<()> {
        self.size = None;
        self.size = surface_size(width, height, self.max_dimension)?;
        self.configure()
    }

    fn configure(&mut self) -> RenderResult<()> {
        self.check_errors()?;
        let Some((width, height)) = self.size else {
            return Ok(());
        };
        let surface = self
            .surface
            .as_ref()
            .ok_or_else(|| io::Error::other("GPU surface is unavailable after recovery failure"))?;
        let mut config = surface
            .get_default_config(&self.adapter, width, height)
            .ok_or_else(|| io::Error::other("GPU adapter cannot configure this surface"))?;
        let capabilities = surface.get_capabilities(&self.adapter);
        if let Some(format) = capabilities
            .formats
            .into_iter()
            .find(|format| format.is_srgb())
        {
            config.format = format;
        }
        if (self.sprites.is_some() || self.overlay.is_some())
            && self.surface_format != Some(config.format)
        {
            return Err(io::Error::other(
                "Surface format changed; recreate renderer and upload sprites",
            )
            .into());
        }
        self.surface_format = Some(config.format);
        let selected_mode =
            select_present_mode(&capabilities.present_modes, self.present_mode_pref);
        config.present_mode = selected_mode;
        self.active_present_mode = selected_mode;
        surface.configure(&self.device, &config);
        self.check_errors()
    }

    /// Replaces static sprite resources after CPU validation and immediate GPU checks.
    /// Asynchronous GPU errors remain terminal; this is not a hot-reload rollback API.
    /// Init-time upload only: at most 64 MiB RGBA; no per-frame imports or hot reload.
    pub fn set_sprites(&mut self, scene: &SpriteScene) -> RenderResult<()> {
        self.check_errors()?;
        scene.validate()?;
        let format = match self.surface_format {
            Some(format) => format,
            None => self
                .surface
                .as_ref()
                .ok_or_else(|| io::Error::other("GPU surface is unavailable"))?
                .get_capabilities(&self.adapter)
                .formats
                .into_iter()
                .find(|format| format.is_srgb())
                .ok_or_else(|| io::Error::other("Sprite rendering requires an sRGB surface"))?,
        };
        let sprites = SpriteBatch::new(&self.device, &self.queue, format, scene)?;
        self.check_errors()?;
        self.surface_format = Some(format);
        self.sprites = Some(sprites);
        Ok(())
    }

    /// Replaces only the bounded sprite vertex stream; uploaded textures stay resident.
    /// Intended for CPU-driven tick extraction after [`Renderer::set_sprites`] has run.
    pub fn set_sprite_quads(&mut self, quads: &[SpriteQuad]) -> RenderResult<()> {
        self.check_errors()?;
        let sprites = self.sprites.as_mut().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Sprite resources are not initialized",
            )
        })?;
        sprites.update_quads(&self.queue, quads)?;
        self.check_errors()
    }

    /// Selects the orthographic camera used to project sprite world meters. Center is in
    /// world meters, vertical span is bounded to `0.1..=1000`. Takes effect on the next frame.
    pub fn set_sprite_camera(&mut self, camera: SpriteCamera) -> RenderResult<()> {
        camera.validate()?;
        self.sprite_camera = camera;
        Ok(())
    }

    /// Uploads screen-space overlay textures and initial quads; intended for HUD and status banners.
    pub fn set_overlay(&mut self, scene: &OverlayScene) -> RenderResult<()> {
        self.check_errors()?;
        scene.validate()?;
        let format = match self.surface_format {
            Some(format) => format,
            None => self
                .surface
                .as_ref()
                .ok_or_else(|| io::Error::other("GPU surface is unavailable"))?
                .get_capabilities(&self.adapter)
                .formats
                .into_iter()
                .find(|format| format.is_srgb())
                .ok_or_else(|| io::Error::other("Overlay rendering requires an sRGB surface"))?,
        };
        let overlay = OverlayBatch::new(&self.device, &self.queue, format, scene)?;
        self.check_errors()?;
        self.surface_format = Some(format);
        self.overlay = Some(overlay);
        Ok(())
    }

    /// Replaces only the screen-space overlay vertex stream; uploaded textures stay resident.
    pub fn set_overlay_quads(&mut self, quads: &[OverlayQuad]) -> RenderResult<()> {
        self.check_errors()?;
        let overlay = self.overlay.as_mut().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Overlay resources are not initialized",
            )
        })?;
        overlay.update_quads(&self.queue, quads)?;
        self.check_errors()
    }

    /// Clears using linear RGBA channels in [0,1], paints static sprites and presents once.
    /// Invalid/nonfinite channels return an error before touching the surface.
    /// Returns false if suspended, occluded, timed out,
    /// or recovering a surface. Calls `before_present` only immediately before
    /// presentation (use it for winit's `Window::pre_present_notify`).
    pub fn render(&mut self, color: [f64; 4], before_present: impl FnOnce()) -> RenderResult<bool> {
        self.render_surface(color, None, |_| Ok(()), before_present)
    }

    /// Encodes a host-owned overlay after the 2D scene, on the same device and
    /// command encoder. Start an additional pass with `LoadOp::Load` to preserve
    /// the scene. The callback is skipped when no surface frame is acquired;
    /// an error aborts the frame before submission and presentation.
    pub fn render_with_overlay(
        &mut self,
        color: [f64; 4],
        paint: impl FnOnce(SurfaceOverlay<'_>) -> RenderResult<()>,
        before_present: impl FnOnce(),
    ) -> RenderResult<bool> {
        self.render_surface(color, None, paint, before_present)
    }

    /// Renders projected boxes and lit meshes against shared depth, with an
    /// optional HUD and shadow map. Uses the same presentation/recovery
    /// result and callback semantics as [`Self::render`]. 2D resources set
    /// by `set_sprites` or `set_overlay` are not used or modified.
    ///
    /// Renders one frame using a resident GPU cache for meshes/textures when
    /// `mesh_instances` are provided, with fallback to ephemeral `meshes`.
    /// Limits: 4096² depth pixels, 1024 mesh draws, 524288 unique mesh
    /// vertices, 1572864 indices, and 256 MiB of mesh texture data.
    pub fn render_3d(
        &mut self,
        color: [f64; 4],
        frame: SurfaceFrame3D<'_>,
        before_present: impl FnOnce(),
    ) -> RenderResult<bool> {
        self.render_surface(color, Some(frame), |_| Ok(()), before_present)
    }

    /// Renders a 3D frame like [`Self::render_3d`], then encodes a host-owned
    /// overlay pass (such as editor UI) on the same encoder and surface view.
    pub fn render_3d_with_overlay(
        &mut self,
        color: [f64; 4],
        frame: SurfaceFrame3D<'_>,
        paint: impl FnOnce(SurfaceOverlay<'_>) -> RenderResult<()>,
        before_present: impl FnOnce(),
    ) -> RenderResult<bool> {
        self.render_surface(color, Some(frame), paint, before_present)
    }

    /// Updates procedural skybox colors and exponential height fog dynamically.
    pub fn set_atmosphere(&mut self, atmosphere: AtmosphereParams) {
        self.quality.atmosphere = atmosphere;
    }

    /// Updates elapsed sky simulation time (seconds) for animated procedural clouds.
    pub fn set_sky_time(&mut self, time_secs: f32) {
        self.quality.sky_time_secs = time_secs;
    }

    /// Pre-compiles 3D pipelines and uploads cached geometries/textures from
    /// `frame` before the active frame loop to avoid a first-frame hitch.
    pub fn warmup_3d(&mut self, frame: SurfaceFrame3D<'_>) -> RenderResult<()> {
        self.check_errors()?;
        let Some((width, height)) = self.size else {
            return Ok(());
        };
        let format = self
            .surface_format
            .filter(|format| format.is_srgb())
            .ok_or_else(|| invalid_frame("3D rendering requires an sRGB surface"))?;
        let size = FrameSize::new(width, height)?;
        validate_surface_3d_budget_cached(
            &mut self.surface_budget_cache,
            size,
            frame.meshes,
            frame.mesh_instances,
        )?;
        let msaa = if self.msaa == MsaaSamples::X4 && supports_msaa_x4(&self.adapter, format) {
            MsaaSamples::X4
        } else {
            MsaaSamples::X1
        };
        let request = FrameRequest {
            scene: frame.scene,
            camera: frame.camera,
            size,
            clear: wgpu::Color::BLACK,
            depth: Depth::Test,
            msaa,
            overlay: frame.overlay,
            meshes: frame.meshes,
            mesh_instances: frame.mesh_instances,
            mesh_lighting: frame.lighting,
            shadow_cascade: frame.shadow_cascade,
            local_lights: frame.local_lights,
            particles: frame.particles,
            terrain: frame.terrain,
            foliage: frame.foliage,
            water: frame.water,
            quality: self.quality,
            texture_upload_budget: None,
        };
        frame.camera.validate()?;
        offscreen::validate_scene_frame(&self.device, &request, frame.shadow.as_ref())?;
        self.cache.warmup_3d(
            &self.device,
            &self.queue,
            format,
            request,
            frame.shadow.as_ref(),
        )?;
        Ok(())
    }

    fn render_surface(
        &mut self,
        color: [f64; 4],
        frame_3d: Option<SurfaceFrame3D<'_>>,
        paint: impl FnOnce(SurfaceOverlay<'_>) -> RenderResult<()>,
        before_present: impl FnOnce(),
    ) -> RenderResult<bool> {
        if color
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Clear channels must be finite and in [0,1]",
            )
            .into());
        }
        let metrics_on = self.cache.metrics_enabled;
        if metrics_on {
            self.cache.frame_metrics.reset();
        }
        let t_poll_start = metrics_on.then(std::time::Instant::now);
        self.check_errors()?;
        if let Some(t0) = t_poll_start {
            self.cache.frame_metrics.poll_ms = t0.elapsed().as_secs_f64() * 1000.0;
        }
        let Some((width, height)) = self.size else {
            return Ok(false);
        };
        let clear = wgpu::Color {
            r: color[0],
            g: color[1],
            b: color[2],
            a: color[3],
        };
        let t_validate = metrics_on.then(std::time::Instant::now);
        let scene = frame_3d
            .map(|frame| {
                let format = self
                    .surface_format
                    .filter(|format| format.is_srgb())
                    .ok_or_else(|| invalid_frame("3D rendering requires an sRGB surface"))?;
                let size = FrameSize::new(width, height)?;
                validate_surface_3d_budget_cached(
                    &mut self.surface_budget_cache,
                    size,
                    frame.meshes,
                    frame.mesh_instances,
                )?;
                if metrics_on {
                    self.cache.frame_metrics.surface_validates =
                        (frame.meshes.len() + frame.mesh_instances.len()) as u32;
                }
                let msaa =
                    if self.msaa == MsaaSamples::X4 && supports_msaa_x4(&self.adapter, format) {
                        MsaaSamples::X4
                    } else {
                        MsaaSamples::X1
                    };
                let request = FrameRequest {
                    scene: frame.scene,
                    camera: frame.camera,
                    size,
                    clear,
                    depth: Depth::Test,
                    msaa,
                    overlay: frame.overlay,
                    meshes: frame.meshes,
                    mesh_instances: frame.mesh_instances,
                    mesh_lighting: frame.lighting,
                    shadow_cascade: frame.shadow_cascade,
                    local_lights: frame.local_lights,
                    particles: frame.particles,
                    terrain: frame.terrain,
                    foliage: frame.foliage,
                    water: frame.water,
                    quality: self.quality,
                    texture_upload_budget: self.texture_upload_budget,
                };
                frame.camera.validate()?;
                offscreen::validate_scene_frame(&self.device, &request, frame.shadow.as_ref())?;
                Ok::<_, io::Error>((format, request, frame.shadow))
            })
            .transpose()?;
        if let Some(t0) = t_validate {
            self.cache.frame_metrics.validate_ms = t0.elapsed().as_secs_f64() * 1000.0;
        }
        let t_acquire = metrics_on.then(std::time::Instant::now);
        let acquired = self
            .surface
            .as_ref()
            .ok_or_else(|| io::Error::other("GPU surface is unavailable after recovery failure"))?
            .get_current_texture();
        if let Some(t0) = t_acquire {
            self.cache.frame_metrics.acquire_ms = t0.elapsed().as_secs_f64() * 1000.0;
        }
        let (frame, reconfigure_after_present) = match acquired {
            wgpu::CurrentSurfaceTexture::Success(frame) => (frame, false),
            // Suboptimal is still usable; discarding every such frame can starve presentation.
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => (frame, true),
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                self.check_errors()?;
                return Ok(false);
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.configure()?;
                return Ok(false);
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                self.check_errors()?;
                // Release the old swapchain before creating another for the same window.
                drop(self.surface.take());
                self.surface = Some(self.instance.create_surface((self.target)())?);
                self.configure()?;
                return Ok(false);
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                self.check_errors()?;
                return Err(io::Error::other("Surface acquisition failed validation").into());
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("LuxuryEngine surface frame"),
            });
        let res = if let Some((format, request, shadow)) = scene {
            self.cache.skip_instance_validation = true;
            let r = self.cache.encode_scene(
                cache::EncodeTarget {
                    device: &self.device,
                    queue: &self.queue,
                    format,
                    encoder: &mut encoder,
                    view: &view,
                },
                request,
                shadow,
            );
            self.cache.skip_instance_validation = false;
            r
        } else {
            self.encode_2d(&mut encoder, &view, (width, height), clear);
            Ok(())
        };
        res?;
        paint(SurfaceOverlay {
            device: &self.device,
            queue: &self.queue,
            encoder: &mut encoder,
            color_view: &view,
            format: frame.texture.format(),
            size: (width, height),
        })?;
        let t_submit = metrics_on.then(std::time::Instant::now);
        self.queue.submit([encoder.finish()]);
        self.cache.arm_profiler_readback();
        if let Some(t0) = t_submit {
            self.cache.frame_metrics.submit_ms = t0.elapsed().as_secs_f64() * 1000.0;
        }
        let t_poll_end = metrics_on.then(std::time::Instant::now);
        self.check_errors()?;
        if let Some(t0) = t_poll_end {
            self.cache.frame_metrics.poll_ms += t0.elapsed().as_secs_f64() * 1000.0;
        }
        before_present();
        let t_present = metrics_on.then(std::time::Instant::now);
        self.queue.present(frame);
        if let Some(t0) = t_present {
            self.cache.frame_metrics.present_ms = t0.elapsed().as_secs_f64() * 1000.0;
        }
        // The view also holds the texture alive; release it before reconfiguration.
        drop(view);
        if reconfigure_after_present {
            self.configure()?;
        }
        let t_poll_final = metrics_on.then(std::time::Instant::now);
        self.check_errors()?;
        if let Some(t0) = t_poll_final {
            self.cache.frame_metrics.poll_ms += t0.elapsed().as_secs_f64() * 1000.0;
        }
        Ok(true)
    }

    fn encode_2d(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        (width, height): (u32, u32),
        clear: wgpu::Color,
    ) {
        if let Some(sprites) = &self.sprites {
            sprites.prepare(&self.queue, width, height, self.sprite_camera);
        }
        if let Some(overlay) = &self.overlay {
            overlay.prepare(&self.queue, width, height);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("LuxuryEngine clear pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        if let Some(sprites) = &self.sprites {
            sprites.draw(&mut pass);
        }
        if let Some(overlay) = &self.overlay {
            overlay.draw(&mut pass);
        }
    }

    fn check_errors(&mut self) -> RenderResult<()> {
        // Nonblocking poll also services async device-loss callbacks.
        self.device.poll(wgpu::PollType::Poll)?;
        if self.failure.is_none() {
            self.failure = self.errors.try_recv().ok();
        }
        match &self.failure {
            Some(message) => Err(io::Error::other(message.clone()).into()),
            None => Ok(()),
        }
    }
}

fn invalid_frame(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn supports_msaa_x4(adapter: &wgpu::Adapter, format: wgpu::TextureFormat) -> bool {
    let color_ok = adapter
        .get_texture_format_features(format)
        .flags
        .contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4);
    let depth_ok = adapter
        .get_texture_format_features(wgpu::TextureFormat::Depth32Float)
        .flags
        .contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4);
    color_ok && depth_ok
}

fn select_present_mode(
    available: &[wgpu::PresentMode],
    preference: PresentModePreference,
) -> wgpu::PresentMode {
    let candidates: &[wgpu::PresentMode] = match preference {
        PresentModePreference::Fifo => &[wgpu::PresentMode::Fifo],
        PresentModePreference::Mailbox => &[
            wgpu::PresentMode::Mailbox,
            wgpu::PresentMode::Immediate,
            wgpu::PresentMode::Fifo,
        ],
        PresentModePreference::Immediate => &[
            wgpu::PresentMode::Immediate,
            wgpu::PresentMode::Mailbox,
            wgpu::PresentMode::Fifo,
        ],
    };
    candidates
        .iter()
        .copied()
        .find(|mode| available.contains(mode))
        .unwrap_or(wgpu::PresentMode::Fifo)
}

pub const MAX_SURFACE_3D_DRAWS: usize = 16_384;
pub const MAX_SURFACE_3D_VERTICES: usize = 524_288;
pub const MAX_SURFACE_3D_INDICES: usize = 1_572_864;
pub const MAX_SURFACE_3D_TEXTURE_BYTES: usize = 256 * 1024 * 1024;

pub(crate) fn validate_surface_3d_budget_cached(
    cache: &mut metrics::ValidatedSurfaceCache,
    size: FrameSize,
    meshes: &[MeshFrame],
    mesh_instances: &[MeshInstance],
) -> io::Result<()> {
    if u64::from(size.width) * u64::from(size.height) > 4096 * 4096 {
        return Err(invalid_frame("3D surface depth exceeds the pixel budget"));
    }
    if meshes.len() + mesh_instances.len() > MAX_SURFACE_3D_DRAWS {
        return Err(invalid_frame("3D surface exceeds 16384 mesh draws"));
    }
    let (mut vertices, mut indices, mut texture_bytes) = (0, 0, 0);
    for frame in meshes {
        frame.mesh.validate()?;
        let texture = &frame.texture;
        if !(1..=2048).contains(&texture.width)
            || !(1..=2048).contains(&texture.height)
            || (texture.width * texture.height * 4) as usize != texture.rgba.len()
        {
            return Err(invalid_frame(
                "3D surface mesh texture has invalid RGBA dimensions",
            ));
        }
        vertices += frame.mesh.vertices.len();
        indices += frame.mesh.indices.len();
        texture_bytes += texture.rgba.len();
        if vertices > MAX_SURFACE_3D_VERTICES
            || indices > MAX_SURFACE_3D_INDICES
            || texture_bytes > MAX_SURFACE_3D_TEXTURE_BYTES
        {
            return Err(invalid_frame(
                "3D surface exceeds the aggregate mesh upload budget",
            ));
        }
    }
    cache.begin_frame();
    for inst in mesh_instances {
        let (new_geom, v_len, i_len, new_tex, tex_bytes) = cache.validate_instance(inst)?;
        if new_geom {
            vertices += v_len;
            indices += i_len;
        }
        if new_tex {
            texture_bytes += tex_bytes;
        }
        if vertices > MAX_SURFACE_3D_VERTICES
            || indices > MAX_SURFACE_3D_INDICES
            || texture_bytes > MAX_SURFACE_3D_TEXTURE_BYTES
        {
            return Err(invalid_frame(
                "3D surface exceeds the aggregate mesh upload budget",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn validate_surface_3d_budget(
    size: FrameSize,
    meshes: &[MeshFrame],
    mesh_instances: &[MeshInstance],
) -> io::Result<()> {
    let mut cache = metrics::ValidatedSurfaceCache::default();
    validate_surface_3d_budget_cached(&mut cache, size, meshes, mesh_instances)
}

fn surface_size(width: u32, height: u32, maximum: u32) -> io::Result<Option<(u32, u32)>> {
    if width == 0 || height == 0 {
        return Ok(None);
    }
    if width > maximum || height > maximum {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Surface {width}x{height} exceeds the {maximum}-pixel dimension limit"),
        ));
    }
    Ok(Some((width, height)))
}
