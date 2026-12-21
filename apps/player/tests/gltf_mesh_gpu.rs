//! Explicit opt-in: the glTF sample (`samples/gltf-triangle-project`) loaded
//! from disk through the project path, imported by `luxury-assets`, bound to
//! an indexed `MeshDraw` by the host and rendered on the real GPU without a
//! window. This is the evidence that ROADMAP M7 step 2 reaches pixels: a
//! static mesh with its texture, drawn through the depth-tested mesh pass
//! from the project → import → render path, not from a hand-built fixture.
use luxury_render::{
    Backends, FrameSize, MeshDraw, MeshFrameRequest, MeshLighting, MeshVertex, SpriteTexture,
    render_mesh_to_buffer,
};
use luxury_runtime::{Camera3D, CameraPose3D, CameraView3D, Vec3};
use std::path::Path;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;

fn pixel(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
    let i = (y * WIDTH as usize + x) * 4;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

fn count(pixels: &[u8], test: impl Fn([u8; 4]) -> bool) -> usize {
    (0..WIDTH as usize * HEIGHT as usize)
        .filter(|&i| test(pixel(pixels, i % WIDTH as usize, i / WIDTH as usize)))
        .count()
}

/// Pixels that differ between two frames.
fn diff(a: &[u8], b: &[u8]) -> (usize, Option<(usize, usize, usize, usize)>) {
    let mut changed = 0usize;
    let mut bbox: Option<(usize, usize, usize, usize)> = None;
    for i in 0..WIDTH as usize * HEIGHT as usize {
        if a[i * 4..i * 4 + 4] != b[i * 4..i * 4 + 4] {
            changed += 1;
            let (x, y) = (i % WIDTH as usize, i / WIDTH as usize);
            bbox = Some(match bbox {
                None => (x, y, x, y),
                Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
            });
        }
    }
    (changed, bbox)
}

/// The host binding: one glTF primitive → one world-space `MeshDraw`
/// with the material's linear factors, exactly as `mesh_frames` builds it.
fn bind(model: &luxury_scene::StaticModel, node: usize, primitive: usize) -> MeshDraw {
    let world = model.world[node];
    let source = &model.meshes[model.nodes[node].mesh.unwrap()].primitives[primitive];
    let vertices = source
        .positions
        .iter()
        .zip(&source.normals)
        .zip(&source.tangents)
        .zip(&source.uvs)
        .map(|(((position, normal), tangent), uv)| MeshVertex {
            world: world.transform_point3(*position).to_array(),
            normal: world
                .transform_vector3(*normal)
                .normalize_or_zero()
                .to_array(),
            tangent: [tangent[0], tangent[1], tangent[2], tangent[3]],
            uv: *uv,
            base_color: source.base_color_factor,
            metallic: source.metallic,
            roughness: source.roughness,
        })
        .collect();
    MeshDraw {
        vertices,
        indices: source.indices.clone(),
    }
}

/// The mesh pass's lighting for a camera and a light direction given the
/// way the shader takes it: the direction *towards* the light.
fn lighting_for(view: &CameraView3D, aspect: f32, light: Vec3) -> MeshLighting {
    MeshLighting {
        view_projection: view.view_projection(aspect).unwrap(),
        camera_position: view.pose.eye.to_array(),
        light_direction: light.normalize().to_array(),
        light_color: [1.0; 3],
        ambient: 0.4,
    }
}

fn texture_of(model: &luxury_scene::StaticModel, index: usize) -> SpriteTexture {
    let image = &model.images[index];
    SpriteTexture {
        width: image.width,
        height: image.height,
        rgba: image.rgba.clone(),
    }
}

#[test]
#[ignore = "requires a real GPU; run explicitly on each available backend"]
fn imported_gltf_triangle_renders_textured_lit_and_depth_tested_on_gpu() {
    pollster::block_on(async {
        let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => Backends::DX12,
            Ok("vulkan") => Backends::VULKAN,
            _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
        };
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("gltf GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let size = FrameSize::new(WIDTH, HEIGHT).unwrap();
        let aspect = WIDTH as f32 / HEIGHT as f32;

        // The shipped sample, through the real project loader.
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
        let project = luxury_scene::load_project(&root).unwrap();
        assert_eq!(project.models.len(), 2, "triangle and twin");
        let model = &project.models[0].model;
        let texture = texture_of(model, 0);
        // The sample authors an explicit dielectric material.
        let source = &model.meshes[0].primitives[0];
        assert_eq!((source.metallic, source.roughness), (0.0, 0.5));

        // A camera 3 m in front of the unit triangle at the origin, looking
        // at its centroid: the triangle's vertices are (0,0), (1,0), (0,1)
        // in XY, so the centroid (1/3, 1/3) is strictly inside it (the
        // square's centre (0.5, 0.5) lies exactly on the hypotenuse).
        let pose = CameraPose3D::new(
            Vec3::new(1.0 / 3.0, 1.0 / 3.0, 3.0),
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(0.0, 1.0, 0.0),
        )
        .unwrap();
        let view = CameraView3D {
            camera: Camera3D::new(60.0, 0.1, 100.0).unwrap(),
            pose,
        };
        let light = Vec3::new(0.3, 0.8, 0.5).normalize();
        let mesh = bind(model, 0, 0);
        mesh.validate().unwrap();
        let frame = |mesh: &MeshDraw, texture: &SpriteTexture, lighting: &MeshLighting| {
            render_mesh_to_buffer(
                &device,
                &queue,
                MeshFrameRequest {
                    mesh,
                    texture,
                    lighting: *lighting,
                    size,
                    clear: wgpu::Color {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 1.0,
                    },
                },
            )
            .unwrap()
        };

        // Textured and lit: the triangle covers the centre of the frame and
        // the clear colour shows at the corners (the triangle is a
        // right angle in the lower-left of its unit square).
        let oblique = lighting_for(&view, aspect, light);
        let front = frame(&mesh, &texture, &oblique);
        let lit = |p: [u8; 4]| p[0] > 40 || p[1] > 40 || p[2] > 40;
        let centre = pixel(&front, WIDTH as usize / 2, HEIGHT as usize / 2);
        eprintln!("centre pixel={centre:?}");
        assert!(lit(centre), "the triangle covers the frame centre");
        assert_eq!(pixel(&front, 2, 2)[0], 0, "the corner is the clear colour");
        let covered = count(&front, lit);
        eprintln!("covered px={covered}");
        // At fov 60° and 3 m the view is ~3.46 m tall (52 px/m), so the
        // 0.5 m² triangle is ~1350 px²: 1326 measured.
        assert!(covered > 1000, "the triangle is large on screen");
        // Cook-Torrance: the sample's normal is +Z, the light has
        // z = 0.5/0.98, so n·L ~ 0.51; the diffuse (base/π · (1 − F)) plus
        // the ambient floor (0.4 · base) lands below the raw texture but
        // above the ambient-only floor (sRGB of 0.4 · linear(200) ≈ 132).
        let raw = (200u32, 100, 50);
        let c = centre;
        assert!(
            c[0] as u32 > 132 && c[0] as u32 <= raw.0,
            "lit below the raw texture but above the ambient floor: {c:?}"
        );
        assert!(c[0] > c[1] && c[1] > c[2], "the texture's hue survives");

        // Texture identity: the top-left vertex is uv (0,0) = the
        // texture's pixel (0,0); the whole sample texture is one colour,
        // so any covered pixel must carry approximately that hue ratio
        // (the specular term is colourless and shifts it slightly).
        let ratio = |p: [u8; 4]| (p[0] as f32 + 1.0) / (p[1] as f32 + 1.0);
        assert!((ratio(centre) - 2.0).abs() < 0.6, "hue 2:1 red:green");

        // Lighting is per fragment through the world normal: a light straight
        // at the triangle (+Z, its own normal) is fully lit, so the same
        // geometry is brighter than under the oblique light above.
        let facing_lighting = lighting_for(&view, aspect, Vec3::new(0.0, 0.0, 1.0));
        let facing_frame = frame(&mesh, &texture, &facing_lighting);
        let facing_centre = pixel(&facing_frame, WIDTH as usize / 2, HEIGHT as usize / 2);
        eprintln!("facing centre={facing_centre:?}");
        assert!(
            facing_centre[0] > centre[0],
            "a light along the normal is brighter than the oblique one"
        );
        // Same geometry, different lighting: coverage is identical, only
        // the colour of the covered pixels changes.
        let (changed, bbox) = diff(&front, &facing_frame);
        eprintln!("oblique vs facing: changed={changed} bbox={bbox:?}");
        assert!(changed > 1000);
        assert_eq!(count(&facing_frame, lit), covered, "coverage is unchanged");
        // Moving the camera to the right slides the triangle left on
        // screen: the world transform and projection are really applied —
        // on the GPU now, through the lighting's view-projection.
        let shifted_pose = CameraPose3D::new(
            Vec3::new(1.5 + 1.0 / 3.0, 1.0 / 3.0, 3.0),
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(0.0, 1.0, 0.0),
        )
        .unwrap();
        let shifted = CameraView3D {
            camera: view.camera,
            pose: shifted_pose,
        };
        let shifted_frame = frame(&mesh, &texture, &lighting_for(&shifted, aspect, light));
        let (moved, _) = diff(&front, &shifted_frame);
        eprintln!("camera shift changed={moved}");
        // The camera moved 1.5 m right (~78 px), so the triangle slid the
        // same distance left: the frame centre it covered is now clear,
        // the whole triangle is still in view (the view is ~6.1 m wide), and
        // old and new pixels do not overlap: exactly 2 × 1326 differ.
        assert!(moved >= 2 * covered, "old and new pixels both differ");
        assert_eq!(count(&shifted_frame, lit), covered, "still fully in view");
        assert!(
            !lit(pixel(
                &shifted_frame,
                WIDTH as usize / 2,
                HEIGHT as usize / 2
            )),
            "the triangle left the frame centre"
        );
    });
}

/// linear/sRGB conversion and texture fallback (ROADMAP M7 п.3): an
/// untextured material's `baseColorFactor` is linear by glTF spec. With the
/// light off and full ambient the shader returns the factor untouched, and
/// the sRGB attachment encodes it: a linear 0.5 reads back as 188 (not
/// 128), 0.04 as 56, 1.0 as 255 — and the fallback is a white 1×1 texture
/// that leaves the factor alone. A metal with no light and no ambient is
/// black (a metal has no diffuse), a dielectric under the same light shows
/// its colour.
#[test]
#[ignore = "requires a real GPU; run explicitly on each available backend"]
fn pbr_material_is_linear_in_and_srgb_out_with_a_texture_fallback() {
    pollster::block_on(async {
        let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => Backends::DX12,
            Ok("vulkan") => Backends::VULKAN,
            _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
        };
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let size = FrameSize::new(WIDTH, HEIGHT).unwrap();
        let aspect = WIDTH as f32 / HEIGHT as f32;
        let white = SpriteTexture {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        };
        // A unit triangle facing +Z at the origin, camera 3 m in front.
        let unit = |base_color: [f32; 4], metallic: f32, roughness: f32| MeshDraw {
            vertices: vec![
                MeshVertex {
                    world: [-0.5, -0.5, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                    uv: [0.0, 0.0],
                    base_color,
                    metallic,
                    roughness,
                },
                MeshVertex {
                    world: [0.5, -0.5, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                    uv: [1.0, 0.0],
                    base_color,
                    metallic,
                    roughness,
                },
                MeshVertex {
                    world: [0.0, 0.5, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                    uv: [0.5, 1.0],
                    base_color,
                    metallic,
                    roughness,
                },
            ],
            indices: vec![0, 1, 2],
        };
        let view = CameraView3D {
            camera: Camera3D::new(60.0, 0.1, 100.0).unwrap(),
            pose: CameraPose3D::new(
                Vec3::new(0.0, 0.0, 3.0),
                Vec3::new(0.0, 0.0, -1.0),
                Vec3::new(0.0, 1.0, 0.0),
            )
            .unwrap(),
        };
        let view_projection = view.view_projection(aspect).unwrap();
        let lighting = |light: Option<Vec3>, ambient: f32| MeshLighting {
            view_projection,
            camera_position: [0.0, 0.0, 3.0],
            light_direction: light.map_or([0.0, 0.0, 1.0], |l| l.normalize().to_array()),
            light_color: if light.is_some() { [1.0; 3] } else { [0.0; 3] },
            ambient,
        };
        let centre_of = |mesh: &MeshDraw, lighting: &MeshLighting| {
            let frame = render_mesh_to_buffer(
                &device,
                &queue,
                MeshFrameRequest {
                    mesh,
                    texture: &white,
                    lighting: *lighting,
                    size,
                    clear: wgpu::Color::BLACK,
                },
            )
            .unwrap();
            pixel(&frame, WIDTH as usize / 2, HEIGHT as usize / 2)
        };
        // The ambient-only path: factor × ambient, encoded to sRGB.
        for (linear, expected) in [(0.5f32, 188u8), (0.04, 56), (1.0, 255), (0.0, 0)] {
            let c = centre_of(
                &unit([linear, linear, linear, 1.0], 0.0, 0.5),
                &lighting(None, 1.0),
            );
            eprintln!("linear {linear} -> {c:?}");
            assert!(
                c[0].abs_diff(expected) <= 2 && c[0] == c[1] && c[1] == c[2],
                "linear {linear} reads back as sRGB {expected}, got {c:?}"
            );
        }
        // Ambient is a fraction of the base colour: 0.4 × 0.5 = 0.2 linear.
        let c = centre_of(&unit([0.5, 0.5, 0.5, 1.0], 0.0, 0.5), &lighting(None, 0.4));
        assert!(c[0].abs_diff(124) <= 2, "sRGB(0.2) = 124, got {c:?}");
        // A metal has no diffuse: lit off the mirror direction, with no ambient, it shows
        // only a thin specular term — far darker than a dielectric of the same
        // colour under the same light, whose diffuse carries the colour.
        // camera is: a roughness-1 metal spreads it thin).
        let lit = lighting(Some(Vec3::new(0.4, 0.5, 0.75)), 0.0);
        let metal = centre_of(&unit([1.0, 1.0, 1.0, 1.0], 1.0, 1.0), &lit);
        let dielectric = centre_of(&unit([1.0, 1.0, 1.0, 1.0], 0.0, 1.0), &lit);
        eprintln!("metal={metal:?} dielectric={dielectric:?}");
        assert!(metal[0].abs_diff(74) <= 2, "rough white metal: {metal:?}");
        assert!(
            metal[0] < dielectric[0],
            "the dielectric carries diffuse light"
        );
        assert!(dielectric[0] > 100, "a dielectric shows its colour");

        // White metal and roughness 1 give F=1 and D=1/pi. At N·L=0.25,
        // Schlick-Smith G_l=0.4 and G_v≈1 at the centre pixel. The resulting
        // 0.4/(4*pi) linear maps to about 50 sRGB, not 22 (a second N·L).
        let grazing = centre_of(
            &unit([1.0; 4], 1.0, 1.0),
            &lighting(Some(Vec3::new(15.0_f32.sqrt() / 4.0, 0.0, 0.25)), 0.0),
        );
        assert!(grazing[0].abs_diff(50) <= 2, "grazing metal: {grazing:?}");
        // Roughness: with the light at the mirror direction (the camera,
        // straight ahead) a smooth dielectric concentrates the specular term
        // into a highlight that saturates the centre, a rough one spreads it
        // thin; both stay lit.
        let mirror = lighting(Some(Vec3::new(0.0, 0.0, 1.0)), 0.0);
        let smooth = centre_of(&unit([1.0, 1.0, 1.0, 1.0], 0.0, 0.1), &mirror);
        let rough = centre_of(&unit([1.0, 1.0, 1.0, 1.0], 0.0, 1.0), &mirror);
        let zero_roughness = centre_of(&unit([1.0; 4], 0.0, 0.0), &mirror);
        let floor_roughness = centre_of(&unit([1.0; 4], 0.0, 0.045), &mirror);
        eprintln!("grazing={grazing:?} zero={zero_roughness:?} smooth={smooth:?} rough={rough:?}");
        assert_eq!(zero_roughness, floor_roughness);
        assert!(zero_roughness[0] > rough[0], "zero must retain a highlight");
        assert_eq!(smooth[0], 255, "a smooth surface has the sharper highlight");
        assert!(
            rough[0] < 200 && rough[0] > 40,
            "a rough one spreads it: {rough:?}"
        );
    });
}
