//! Static 2D presentation data. No scene IDs, ECS, image codecs or filesystem IO.
use std::io;
use wgpu::util::DeviceExt;

/// A decoded sRGB texture with straight-alpha RGBA8 pixels, top row first.
#[derive(Debug, Clone, PartialEq)]
pub struct SpriteTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 2D orthographic camera: world-space center in meters and positive vertical span.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteCamera {
    pub center: [f32; 2],
    pub vertical_span: f32,
}

impl Default for SpriteCamera {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            vertical_span: 6.0,
        }
    }
}

impl SpriteCamera {
    pub(crate) fn validate(&self) -> io::Result<()> {
        if self
            .center
            .iter()
            .any(|value| !value.is_finite() || value.abs() > 1e9)
            || !self.vertical_span.is_finite()
            || !(0.1..=1000.0).contains(&self.vertical_span)
        {
            return Err(invalid("Camera center/span is invalid"));
        }
        Ok(())
    }
}

/// Corners in world meters: bottom-left, bottom-right, top-right, top-left.
/// `z` is the corner's depth: inert `0.5` for flat 2D use, NDC depth in `0..1`
/// for the depth-tested 3D box pass. This 2D pass projects XY relative to
/// [`SpriteCamera`]; without a depth attachment it paints in input order (last
/// on top).
#[derive(Debug, Clone, PartialEq)]
pub struct SpriteQuad {
    pub texture_index: usize,
    pub corners: [[f32; 3]; 4],
    pub tint: [f32; 4],
}

/// Bounded immutable bootstrap scene. Retain CPU data for GPU/surface recreation.
/// Textures are upload-time only; quads may be replaced by [`crate::Renderer::set_sprite_quads`].
#[derive(Default)]
pub struct SpriteScene {
    pub textures: Vec<SpriteTexture>,
    pub quads: Vec<SpriteQuad>,
}

/// Screen-space quad in physical pixels from top-left `(0, 0)` to `(width, height)`.
/// `rect` is `[left, top, right, bottom]`; `uv` is normalized `[u_min, v_min, u_max, v_max]`.
/// Painted in input order (last on top) after world sprites.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayQuad {
    pub texture_index: usize,
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    pub tint: [f32; 4],
}

/// Bounded screen-space overlay scene. Textures are upload-time only; quads may be replaced by
/// [`crate::Renderer::set_overlay_quads`].
#[derive(Default)]
pub struct OverlayScene {
    pub textures: Vec<SpriteTexture>,
    pub quads: Vec<OverlayQuad>,
}

pub(crate) const MAX_QUADS: usize = 4096;
pub(crate) const MAX_OVERLAY_QUADS: usize = 2048;
/// Bytes per sprite quad: six vertices of `x, y, z, u, v, r, g, b, a`.
pub(crate) const VERTEX_BYTES: usize = 6 * 36;
/// Depth written for flat 2D sprites and overlays: the middle of the depth
/// range, inert on depth-less pipelines.
const FLAT_DEPTH: f32 = 0.5;

pub(crate) fn validate_textures(textures: &[SpriteTexture]) -> io::Result<()> {
    if textures.len() > 256 {
        return Err(invalid("Sprite scene exceeds texture count limit"));
    }
    let mut total = 0u64;
    for texture in textures {
        if texture.width == 0
            || texture.height == 0
            || texture.width > 2048
            || texture.height > 2048
        {
            return Err(invalid("Sprite texture dimensions must be 1..2048"));
        }
        let bytes = u64::from(texture.width) * u64::from(texture.height) * 4;
        total += bytes;
        if bytes != texture.rgba.len() as u64 || total > 64 * 1024 * 1024 {
            return Err(invalid("Sprite RGBA byte count/budget mismatch"));
        }
    }
    Ok(())
}

fn validate_quads(texture_count: usize, quads: &[SpriteQuad]) -> io::Result<()> {
    if quads.len() > MAX_QUADS {
        return Err(invalid("Sprite scene exceeds quad count limit"));
    }
    for quad in quads {
        if quad.texture_index >= texture_count
            || quad
                .corners
                .iter()
                .flatten()
                .any(|v| !v.is_finite() || v.abs() > 1e9)
            || quad
                .tint
                .iter()
                .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        {
            return Err(invalid("Invalid sprite texture reference, corner or tint"));
        }
    }
    Ok(())
}

fn validate_overlay_quads(texture_count: usize, quads: &[OverlayQuad]) -> io::Result<()> {
    if quads.len() > MAX_OVERLAY_QUADS {
        return Err(invalid("Overlay scene exceeds quad count limit"));
    }
    for quad in quads {
        let [left, top, right, bottom] = quad.rect;
        let [u0, v0, u1, v1] = quad.uv;
        if quad.texture_index >= texture_count
            || quad.rect.iter().any(|v| !v.is_finite() || v.abs() > 1e6)
            || left > right
            || top > bottom
            || quad
                .uv
                .iter()
                .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
            || u0 > u1
            || v0 > v1
            || quad
                .tint
                .iter()
                .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        {
            return Err(invalid(
                "Invalid overlay texture reference, rect, uv or tint",
            ));
        }
    }
    Ok(())
}

impl SpriteScene {
    /// Validates before creating GPU resources; at most 64 MiB of decoded textures.
    pub fn validate(&self) -> io::Result<()> {
        validate_textures(&self.textures)?;
        validate_quads(self.textures.len(), &self.quads)
    }
}

impl OverlayScene {
    /// Validates before creating GPU resources; at most 64 MiB of decoded textures.
    pub fn validate(&self) -> io::Result<()> {
        validate_textures(&self.textures)?;
        validate_overlay_quads(self.textures.len(), &self.quads)
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

pub(crate) struct QuadBatch {
    pipeline: wgpu::RenderPipeline,
    camera: wgpu::Buffer,
    camera_group: wgpu::BindGroup,
    vertices: wgpu::Buffer,
    textures: Vec<wgpu::BindGroup>,
    draws: Vec<usize>,
}

pub(crate) struct SpriteBatch(QuadBatch);

pub(crate) struct OverlayBatch(QuadBatch);

/// How a quad pipeline treats the depth attachment of the pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DepthMode {
    /// The pass has no depth attachment (2D, and the windowed overlay).
    None,
    /// Test each corner's `z` against `Depth32Float` and write it: the 3D
    /// box pass, where painter order alone cannot resolve intersecting or
    /// sloped geometry.
    Test,
    /// The pass attaches a depth buffer, but this pipeline neither tests
    /// nor writes it: screen-space UI drawn after the depth-tested world.
    /// The attachment format must still match the pipeline's or wgpu rejects
    /// the pass (found by the 3D + HUD GPU test in round 47).
    Overlay,
}

pub(crate) struct QuadBatchSpec<'a> {
    pub(crate) textures: &'a [SpriteTexture],
    pub(crate) initial_bytes: &'a [u8],
    pub(crate) initial_draws: Vec<usize>,
    /// Vertex buffer capacity in vertices (quads use six each).
    pub(crate) max_vertices: usize,
    pub(crate) label: &'a str,
    pub(crate) depth: DepthMode,
}

impl QuadBatch {
    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        spec: QuadBatchSpec<'_>,
    ) -> io::Result<Self> {
        let QuadBatchSpec {
            textures: source_textures,
            initial_bytes,
            initial_draws,
            max_vertices,
            label,
            depth,
        } = spec;
        if !format.is_srgb() {
            return Err(invalid("Sprite rendering requires an sRGB surface"));
        }
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Luxury sprite shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("sprite.wgsl").into()),
        });
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Sprite camera layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: std::num::NonZeroU64::new(16),
                },
                count: None,
            }],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Sprite texture layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Sprite pipeline layout"),
            bind_group_layouts: &[Some(&camera_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label), layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader, entry_point: Some("vs_main"), compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 36, step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader, entry_point: Some("fs_main"), compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: (depth != DepthMode::None).then(|| wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(depth == DepthMode::Test),
                depth_compare: Some(if depth == DepthMode::Test {
                    wgpu::CompareFunction::Less
                } else {
                    wgpu::CompareFunction::Always
                }),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(), multiview_mask: None, cache: None,
        });
        let camera = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Sprite camera"),
            contents: &[0; 16],
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let camera_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Sprite camera"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Nearest clamp sprite sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let mut textures = Vec::with_capacity(source_textures.len());
        for source in source_textures {
            let size = wgpu::Extent3d {
                width: source.width,
                height: source.height,
                depth_or_array_layers: 1,
            };
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Sprite sRGB RGBA8"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                texture.as_image_copy(),
                &source.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(source.width * 4),
                    rows_per_image: Some(source.height),
                },
                size,
            );
            let view = texture.create_view(&Default::default());
            textures.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Sprite texture"),
                layout: &texture_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            }));
        }
        let vertices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Sprite vertices"),
            size: (max_vertices * 36) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !initial_bytes.is_empty() {
            queue.write_buffer(&vertices, 0, initial_bytes);
        }
        Ok(Self {
            pipeline,
            camera,
            camera_group,
            vertices,
            textures,
            draws: initial_draws,
        })
    }

    fn update_bytes(&mut self, queue: &wgpu::Queue, bytes: &[u8], draws: Vec<usize>) {
        if !bytes.is_empty() {
            queue.write_buffer(&self.vertices, 0, bytes);
        }
        self.draws = draws;
    }

    pub(crate) fn write_camera(&self, queue: &wgpu::Queue, bytes: [u8; 16]) {
        queue.write_buffer(&self.camera, 0, &bytes);
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.draws.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.camera_group, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        let mut start = 0usize;
        while start < self.draws.len() {
            let texture = self.draws[start];
            let mut end = start + 1;
            while end < self.draws.len() && self.draws[end] == texture {
                end += 1;
            }
            pass.set_bind_group(1, &self.textures[texture], &[]);
            pass.draw(start as u32 * 6..end as u32 * 6, 0..1);
            start = end;
        }
    }
}

impl SpriteBatch {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        scene: &SpriteScene,
    ) -> io::Result<Self> {
        Self::with_depth(device, queue, format, scene, false)
    }

    /// Like [`Self::new`], but the pipeline tests and writes depth from each
    /// corner's `z` (NDC depth in `0..1`). The pass must attach a
    /// `Depth32Float` attachment; 2D callers keep [`Self::new`].
    #[allow(dead_code)]
    pub fn new_depth(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        scene: &SpriteScene,
    ) -> io::Result<Self> {
        Self::with_depth(device, queue, format, scene, true)
    }

    fn with_depth(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        scene: &SpriteScene,
        depth_test: bool,
    ) -> io::Result<Self> {
        scene.validate()?;
        let bytes = vertex_bytes(&scene.quads);
        let draws = scene.quads.iter().map(|q| q.texture_index).collect();
        Ok(Self(QuadBatch::new(
            device,
            queue,
            format,
            QuadBatchSpec {
                textures: &scene.textures,
                initial_bytes: &bytes,
                initial_draws: draws,
                max_vertices: MAX_QUADS * 6,
                label: if depth_test {
                    "Luxury sprite pipeline (depth)"
                } else {
                    "Luxury sprite pipeline"
                },
                depth: if depth_test {
                    DepthMode::Test
                } else {
                    DepthMode::None
                },
            },
        )?))
    }

    /// Reuses uploaded textures and replaces the bounded vertex stream for the next frame.
    pub fn update_quads(&mut self, queue: &wgpu::Queue, quads: &[SpriteQuad]) -> io::Result<()> {
        validate_quads(self.0.textures.len(), quads)?;
        let bytes = vertex_bytes(quads);
        let draws = quads.iter().map(|quad| quad.texture_index).collect();
        self.0.update_bytes(queue, &bytes, draws);
        Ok(())
    }

    pub fn prepare(&self, queue: &wgpu::Queue, width: u32, height: u32, camera: SpriteCamera) {
        self.0
            .write_camera(queue, camera_bytes(width, height, camera));
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.0.draw(pass);
    }
}

impl OverlayBatch {
    /// Overlay for a pass without a depth attachment (the windowed player).
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        scene: &OverlayScene,
    ) -> io::Result<Self> {
        Self::with_depth(device, queue, format, scene, false)
    }

    /// Overlay for a pass that attaches a depth buffer (a depth-tested 3D
    /// world underneath): the UI is drawn after it, ignoring depth.
    #[allow(dead_code)]
    pub fn new_over_depth(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        scene: &OverlayScene,
    ) -> io::Result<Self> {
        Self::with_depth(device, queue, format, scene, true)
    }

    fn with_depth(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        scene: &OverlayScene,
        depth_attached: bool,
    ) -> io::Result<Self> {
        scene.validate()?;
        let bytes = overlay_vertex_bytes(&scene.quads);
        let draws = scene.quads.iter().map(|q| q.texture_index).collect();
        Ok(Self(QuadBatch::new(
            device,
            queue,
            format,
            QuadBatchSpec {
                textures: &scene.textures,
                initial_bytes: &bytes,
                initial_draws: draws,
                max_vertices: MAX_OVERLAY_QUADS * 6,
                label: if depth_attached {
                    "Luxury overlay pipeline (over depth)"
                } else {
                    "Luxury overlay pipeline"
                },
                depth: if depth_attached {
                    DepthMode::Overlay
                } else {
                    DepthMode::None
                },
            },
        )?))
    }

    pub fn update_quads(&mut self, queue: &wgpu::Queue, quads: &[OverlayQuad]) -> io::Result<()> {
        validate_overlay_quads(self.0.textures.len(), quads)?;
        let bytes = overlay_vertex_bytes(quads);
        let draws = quads.iter().map(|quad| quad.texture_index).collect();
        self.0.update_bytes(queue, &bytes, draws);
        Ok(())
    }

    pub fn prepare(&self, queue: &wgpu::Queue, width: u32, height: u32) {
        self.0
            .write_camera(queue, overlay_camera_bytes(width, height));
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.0.draw(pass);
    }
}

pub(crate) fn vertex_bytes(quads: &[SpriteQuad]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(quads.len() * VERTEX_BYTES);
    write_vertex_bytes(quads, &mut bytes);
    bytes
}

pub(crate) fn write_vertex_bytes(quads: &[SpriteQuad], bytes: &mut Vec<u8>) {
    bytes.clear();
    bytes.reserve(quads.len() * VERTEX_BYTES);
    let uvs = [[0.0f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    for quad in quads {
        for index in [0, 1, 2, 0, 2, 3] {
            let [x, y, z] = quad.corners[index];
            for value in [x, y, z, uvs[index][0], uvs[index][1]]
                .into_iter()
                .chain(quad.tint)
            {
                bytes.extend_from_slice(&value.to_ne_bytes());
            }
        }
    }
}

pub(crate) fn camera_bytes(width: u32, height: u32, camera: SpriteCamera) -> [u8; 16] {
    let mut bytes = [0; 16];
    let x = 2.0 * height as f32 / (camera.vertical_span * width.max(1) as f32);
    let y = 2.0 / camera.vertical_span;
    bytes[..4].copy_from_slice(&x.to_ne_bytes());
    bytes[4..8].copy_from_slice(&y.to_ne_bytes());
    bytes[8..12].copy_from_slice(&camera.center[0].to_ne_bytes());
    bytes[12..16].copy_from_slice(&camera.center[1].to_ne_bytes());
    bytes
}

pub(crate) fn overlay_vertex_bytes(quads: &[OverlayQuad]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(quads.len() * VERTEX_BYTES);
    write_overlay_vertex_bytes(quads, &mut bytes);
    bytes
}

pub(crate) fn write_overlay_vertex_bytes(quads: &[OverlayQuad], bytes: &mut Vec<u8>) {
    bytes.clear();
    bytes.reserve(quads.len() * VERTEX_BYTES);
    for quad in quads {
        let [left, top, right, bottom] = quad.rect;
        let [u0, v0, u1, v1] = quad.uv;
        let corners = [
            [left, bottom, u0, v1],
            [right, bottom, u1, v1],
            [right, top, u1, v0],
            [left, top, u0, v0],
        ];
        for index in [0, 1, 2, 0, 2, 3] {
            for value in [corners[index][0], corners[index][1], FLAT_DEPTH]
                .into_iter()
                .chain(std::iter::once(corners[index][2]))
                .chain(std::iter::once(corners[index][3]))
                .chain(quad.tint)
            {
                bytes.extend_from_slice(&value.to_ne_bytes());
            }
        }
    }
}

pub(crate) fn overlay_camera_bytes(width: u32, height: u32) -> [u8; 16] {
    let mut bytes = [0; 16];
    let w = width.max(1) as f32;
    let h = height.max(1) as f32;
    // Physical pixel origin (0, 0) at top-left -> clip (-1, +1), (w, h) -> (+1, -1).
    let x = 2.0 / w;
    let y = -2.0 / h;
    let cx = w * 0.5;
    let cy = h * 0.5;
    bytes[..4].copy_from_slice(&x.to_ne_bytes());
    bytes[4..8].copy_from_slice(&y.to_ne_bytes());
    bytes[8..12].copy_from_slice(&cx.to_ne_bytes());
    bytes[12..16].copy_from_slice(&cy.to_ne_bytes());
    bytes
}

#[cfg(test)]
#[path = "sprite_gpu_test.rs"]
mod gpu_test;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_wgsl_validates_without_gpu() {
        let module = wgpu::naga::front::wgsl::parse_str(include_str!("sprite.wgsl")).unwrap();
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
        assert_eq!(module.entry_points.len(), 2);
    }

    #[test]
    fn validates_upload_boundary_and_vertex_layout() {
        let mut scene = SpriteScene {
            textures: vec![SpriteTexture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            }],
            quads: vec![SpriteQuad {
                texture_index: 0,
                corners: [
                    [-1.0, -1.0, 0.25],
                    [1.0, -1.0, 0.25],
                    [1.0, 1.0, 0.25],
                    [-1.0, 1.0, 0.25],
                ],
                tint: [1.0; 4],
            }],
        };
        scene.validate().unwrap();
        let bytes = vertex_bytes(&scene.quads);
        assert_eq!(bytes.len(), 6 * 36);
        // First vertex: x, y, then the corner's z.
        assert_eq!(
            &bytes[..12],
            [
                (-1.0f32).to_ne_bytes(),
                (-1.0f32).to_ne_bytes(),
                0.25f32.to_ne_bytes(),
            ]
            .concat()
        );
        assert_eq!(
            &bytes[12..20],
            [0.0f32.to_ne_bytes(), 1.0f32.to_ne_bytes()].concat()
        );
        let landscape = camera_bytes(200, 100, SpriteCamera::default());
        let portrait = camera_bytes(100, 200, SpriteCamera::default());
        assert_eq!(
            f32::from_ne_bytes(landscape[..4].try_into().unwrap()),
            1.0 / 6.0
        );
        assert_eq!(
            f32::from_ne_bytes(portrait[..4].try_into().unwrap()),
            2.0 / 3.0
        );
        let custom = camera_bytes(
            200,
            100,
            SpriteCamera {
                center: [2.0, -3.0],
                vertical_span: 4.0,
            },
        );
        assert_eq!(f32::from_ne_bytes(custom[..4].try_into().unwrap()), 0.25);
        assert_eq!(f32::from_ne_bytes(custom[4..8].try_into().unwrap()), 0.5);
        assert_eq!(
            [
                f32::from_ne_bytes(custom[8..12].try_into().unwrap()),
                f32::from_ne_bytes(custom[12..16].try_into().unwrap()),
            ],
            [2.0, -3.0]
        );
        assert!(SpriteCamera::default().validate().is_ok());
        for camera in [
            SpriteCamera {
                center: [f32::NAN, 0.0],
                vertical_span: 6.0,
            },
            SpriteCamera {
                center: [0.0, 1e10],
                vertical_span: 6.0,
            },
            SpriteCamera {
                center: [0.0, 0.0],
                vertical_span: 0.05,
            },
        ] {
            assert!(camera.validate().is_err());
        }
        scene.quads[0].texture_index = 1;
        assert!(scene.validate().is_err());
        scene.quads[0].texture_index = 0;
        scene.quads[0].tint[0] = f32::NAN;
        assert!(scene.validate().is_err());
        scene.quads.clear();
        scene.textures[0].rgba.clear();
        assert!(scene.validate().is_err());
        assert!(validate_quads(1, &[]).is_ok());
        scene.textures[0].rgba = vec![255; 4];
        assert!(
            validate_quads(
                0,
                &[SpriteQuad {
                    texture_index: 0,
                    corners: [[0.0; 3]; 4],
                    tint: [1.0; 4],
                }]
            )
            .is_err()
        );
        let too_many = (0..=MAX_QUADS)
            .map(|_| SpriteQuad {
                texture_index: 0,
                corners: [[0.0; 3]; 4],
                tint: [1.0; 4],
            })
            .collect::<Vec<_>>();
        assert!(validate_quads(1, &too_many).is_err());
    }

    #[test]
    fn validates_overlay_projection_and_bounds() {
        let cam = overlay_camera_bytes(800, 400);
        let sx = f32::from_ne_bytes(cam[..4].try_into().unwrap());
        let sy = f32::from_ne_bytes(cam[4..8].try_into().unwrap());
        let cx = f32::from_ne_bytes(cam[8..12].try_into().unwrap());
        let cy = f32::from_ne_bytes(cam[12..16].try_into().unwrap());
        // Top-left (0, 0) -> clip (-1, +1); bottom-right (800, 400) -> clip (+1, -1).
        assert!(((0.0 - cx) * sx + 1.0).abs() < 1e-6);
        assert!(((0.0 - cy) * sy - 1.0).abs() < 1e-6);
        assert!(((800.0 - cx) * sx - 1.0).abs() < 1e-6);
        assert!(((400.0 - cy) * sy + 1.0).abs() < 1e-6);

        let valid = OverlayScene {
            textures: vec![SpriteTexture {
                width: 2,
                height: 2,
                rgba: vec![255; 16],
            }],
            quads: vec![OverlayQuad {
                texture_index: 0,
                rect: [10.0, 20.0, 30.0, 40.0],
                uv: [0.0, 0.25, 0.5, 0.75],
                tint: [1.0, 0.5, 0.25, 0.8],
            }],
        };
        valid.validate().unwrap();
        let bytes = overlay_vertex_bytes(&valid.quads);
        assert_eq!(bytes.len(), VERTEX_BYTES);
        // First vertex: bottom-left (left, bottom), inert depth, UV (u0, v1).
        assert_eq!(f32::from_ne_bytes(bytes[..4].try_into().unwrap()), 10.0);
        assert_eq!(f32::from_ne_bytes(bytes[4..8].try_into().unwrap()), 40.0);
        assert_eq!(
            f32::from_ne_bytes(bytes[8..12].try_into().unwrap()),
            FLAT_DEPTH
        );
        assert_eq!(f32::from_ne_bytes(bytes[12..16].try_into().unwrap()), 0.0);
        assert_eq!(f32::from_ne_bytes(bytes[16..20].try_into().unwrap()), 0.75);

        for bad in [
            OverlayQuad {
                texture_index: 1,
                ..valid.quads[0]
            },
            OverlayQuad {
                rect: [30.0, 20.0, 10.0, 40.0],
                ..valid.quads[0]
            },
            OverlayQuad {
                rect: [10.0, 40.0, 30.0, 20.0],
                ..valid.quads[0]
            },
            OverlayQuad {
                uv: [0.5, 0.0, 0.2, 1.0],
                ..valid.quads[0]
            },
            OverlayQuad {
                uv: [-0.1, 0.0, 1.0, 1.0],
                ..valid.quads[0]
            },
            OverlayQuad {
                tint: [1.0, 1.0, 1.0, 1.2],
                ..valid.quads[0]
            },
        ] {
            assert!(validate_overlay_quads(1, &[bad]).is_err());
        }
        let too_many = vec![valid.quads[0]; MAX_OVERLAY_QUADS + 1];
        assert!(validate_overlay_quads(1, &too_many).is_err());
    }
}
