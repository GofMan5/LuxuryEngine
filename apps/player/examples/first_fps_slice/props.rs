//! Arena PBR mesh assets: tactical floor/wall geometry, procedural concrete grid
//! texture, and watertight Sculta low-poly cover props (`barricade.gltf`, `pillar.gltf`).

use luxury_render::{
    IDENTITY_MODEL_MATRIX, IDENTITY_NORMAL_MATRIX, MeshDraw, MeshInstance, MeshVertex,
    SpriteTexture,
};
use luxury_runtime::{Mat4, Quat, Vec3};
use luxury_scene::load_gltf;
use std::{fs, path::Path, sync::Arc};

const GEOM_FLOOR: u64 = 0xD000_0001;
const GEOM_WALL: u64 = 0xD000_0002;
const GEOM_BARRICADE: u64 = 0xD000_0010;
const GEOM_PILLAR: u64 = 0xD000_0011;
const GEOM_MEDKIT: u64 = 0xD000_0020;

const TEX_WHITE: u64 = 1;
const TEX_FLOOR: u64 = 0xD100_0001;

pub const BARRICADE_HALF_EXTENTS: [f32; 3] = [1.20, 0.86, 0.48];
pub const PILLAR_HALF_EXTENTS: [f32; 3] = [0.68, 1.40, 0.68];

pub struct PropMesh {
    pub geometry_id: u64,
    pub texture_id: u64,
    pub mesh: Arc<MeshDraw>,
    pub texture: Arc<SpriteTexture>,
    pub local_bounds: [[f32; 3]; 2],
}

pub struct ArenaAssets {
    pub medkit: PropMesh,
    pub static_instances: Vec<MeshInstance>,
}

fn box_draw(
    hx: f32,
    hy: f32,
    hz: f32,
    color: [f32; 4],
    metallic: f32,
    roughness: f32,
    uv_scale: f32,
) -> MeshDraw {
    type BoxFace = ([f32; 3], [f32; 4], [[f32; 3]; 4], f32, f32);
    let faces: [BoxFace; 6] = [
        (
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 1.0],
            [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]],
            hx * 2.0,
            hy * 2.0,
        ),
        (
            [0.0, 0.0, -1.0],
            [-1.0, 0.0, 0.0, 1.0],
            [
                [hx, -hy, -hz],
                [-hx, -hy, -hz],
                [-hx, hy, -hz],
                [hx, hy, -hz],
            ],
            hx * 2.0,
            hy * 2.0,
        ),
        (
            [1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 1.0],
            [[hx, -hy, hz], [hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz]],
            hz * 2.0,
            hy * 2.0,
        ),
        (
            [-1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 1.0],
            [
                [-hx, -hy, -hz],
                [-hx, -hy, hz],
                [-hx, hy, hz],
                [-hx, hy, -hz],
            ],
            hz * 2.0,
            hy * 2.0,
        ),
        (
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0, 1.0],
            [[-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz], [-hx, hy, -hz]],
            hx * 2.0,
            hz * 2.0,
        ),
        (
            [0.0, -1.0, 0.0],
            [1.0, 0.0, 0.0, 1.0],
            [
                [-hx, -hy, -hz],
                [hx, -hy, -hz],
                [hx, -hy, hz],
                [-hx, -hy, hz],
            ],
            hx * 2.0,
            hz * 2.0,
        ),
    ];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (n, tan, corners, uw, vh) in faces {
        let base = vertices.len() as u32;
        let uvs = [
            [0.0, vh * uv_scale],
            [uw * uv_scale, vh * uv_scale],
            [uw * uv_scale, 0.0],
            [0.0, 0.0],
        ];
        for (p, uv) in corners.into_iter().zip(uvs) {
            vertices.push(MeshVertex {
                world: p,
                normal: n,
                tangent: tan,
                uv,
                base_color: color,
                metallic,
                roughness,
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    MeshDraw { vertices, indices }
}

fn build_floor_texture() -> SpriteTexture {
    let size = 128_u32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let border = x < 3 || y < 3 || x >= size - 2 || y >= size - 2;
            let mid = x.abs_diff(64) < 1 || y.abs_diff(64) < 1;
            let checker = ((x / 64) + (y / 64)) % 2 == 0;
            let grain = (((x * 37 + y * 17) ^ (x * 13)) % 11) as i32 - 5;
            let (base_r, base_g, base_b) = if border {
                (118, 128, 142)
            } else if mid {
                (82, 92, 106)
            } else if checker {
                (68, 76, 88)
            } else {
                (60, 68, 80)
            };
            let clamp_u8 = |v: i32| v.clamp(0, 255) as u8;
            rgba.push(clamp_u8(base_r + grain));
            rgba.push(clamp_u8(base_g + grain));
            rgba.push(clamp_u8(base_b + grain));
            rgba.push(255);
        }
    }
    SpriteTexture {
        width: size,
        height: size,
        rgba,
    }
}

fn load_sculta_prop(
    file_stem: &str,
    geometry_id: u64,
    white_tex: &Arc<SpriteTexture>,
) -> Result<PropMesh, String> {
    let base_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join("first_fps_slice")
        .join("assets")
        .join("meshes");
    let gltf_path = base_dir.join(format!("{file_stem}.gltf"));
    let bytes =
        fs::read(&gltf_path).map_err(|e| format!("failed to read {}: {e}", gltf_path.display()))?;
    let model = load_gltf(&bytes, &base_dir)
        .map_err(|e| format!("failed to parse {file_stem}.gltf: {e}"))?;
    let prim = model
        .meshes
        .first()
        .and_then(|m| m.primitives.first())
        .ok_or_else(|| format!("{file_stem}.gltf had no primitives"))?;

    let mut bmin = Vec3::splat(f32::INFINITY);
    let mut bmax = Vec3::splat(f32::NEG_INFINITY);
    let vertices: Vec<MeshVertex> = prim
        .positions
        .iter()
        .zip(&prim.normals)
        .zip(&prim.tangents)
        .zip(&prim.uvs)
        .map(|(((pos, nrm), tan), uv)| {
            bmin = bmin.min(*pos);
            bmax = bmax.max(*pos);
            MeshVertex {
                world: pos.to_array(),
                normal: nrm.to_array(),
                tangent: *tan,
                uv: *uv,
                base_color: prim.base_color_factor,
                metallic: prim.metallic,
                roughness: prim.roughness,
            }
        })
        .collect();
    let draw = MeshDraw {
        vertices,
        indices: prim.indices.clone(),
    };
    draw.validate()
        .map_err(|e| format!("invalid prop mesh {file_stem}: {e}"))?;
    Ok(PropMesh {
        geometry_id,
        texture_id: TEX_WHITE,
        mesh: Arc::new(draw),
        texture: Arc::clone(white_tex),
        local_bounds: [bmin.to_array(), bmax.to_array()],
    })
}

fn instance_at(prop: &PropMesh, pos: [f32; 3], scale: [f32; 3], rot: Quat) -> MeshInstance {
    let model =
        Mat4::from_scale_rotation_translation(Vec3::from_array(scale), rot, Vec3::from_array(pos));
    let m3_inv_t = Mat4::from_scale_rotation_translation(
        Vec3::new(
            1.0 / scale[0].max(1e-4),
            1.0 / scale[1].max(1e-4),
            1.0 / scale[2].max(1e-4),
        ),
        rot,
        Vec3::ZERO,
    )
    .to_cols_array_2d();
    MeshInstance {
        geometry_id: prop.geometry_id,
        texture_id: prop.texture_id,
        mesh: Arc::clone(&prop.mesh),
        texture: Arc::clone(&prop.texture),
        texture_mips: None,
        model_matrix: model.to_cols_array_2d(),
        normal_matrix: [
            [m3_inv_t[0][0], m3_inv_t[0][1], m3_inv_t[0][2]],
            [m3_inv_t[1][0], m3_inv_t[1][1], m3_inv_t[1][2]],
            [m3_inv_t[2][0], m3_inv_t[2][1], m3_inv_t[2][2]],
        ],
        dynamic_geometry: false,
        local_bounds: Some(prop.local_bounds),
        visible_in_camera: true,
        skin_vertices: None,
        skin_matrices: None,
        material: None,
    }
}

impl ArenaAssets {
    pub fn load() -> Result<Self, String> {
        let white_tex = Arc::new(SpriteTexture {
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 255],
        });
        let floor_tex = Arc::new(build_floor_texture());
        let floor = PropMesh {
            geometry_id: GEOM_FLOOR,
            texture_id: TEX_FLOOR,
            mesh: Arc::new(box_draw(
                12.0,
                0.5,
                12.0,
                [0.92, 0.94, 0.98, 1.0],
                0.08,
                0.84,
                0.25,
            )),
            texture: floor_tex,
            local_bounds: [[-12.0, -0.5, -12.0], [12.0, 0.5, 12.0]],
        };
        let wall_unit = PropMesh {
            geometry_id: GEOM_WALL,
            texture_id: TEX_WHITE,
            mesh: Arc::new(box_draw(
                0.5,
                0.5,
                0.5,
                [0.34, 0.39, 0.46, 1.0],
                0.14,
                0.72,
                1.0,
            )),
            texture: Arc::clone(&white_tex),
            local_bounds: [[-0.5, -0.5, -0.5], [0.5, 0.5, 0.5]],
        };
        let barricade = load_sculta_prop("barricade", GEOM_BARRICADE, &white_tex)?;
        let pillar = load_sculta_prop("pillar", GEOM_PILLAR, &white_tex)?;
        let medkit = PropMesh {
            geometry_id: GEOM_MEDKIT,
            texture_id: TEX_WHITE,
            mesh: Arc::new(box_draw(
                0.35,
                0.28,
                0.35,
                [0.18, 0.90, 0.42, 1.0],
                0.15,
                0.35,
                1.0,
            )),
            texture: Arc::clone(&white_tex),
            local_bounds: [[-0.35, -0.28, -0.35], [0.35, 0.28, 0.35]],
        };

        let mut static_instances = Vec::with_capacity(12);
        // Floor centered at y = -0.5 so top surface sits at exact y = 0.0.
        static_instances.push(MeshInstance {
            geometry_id: floor.geometry_id,
            texture_id: floor.texture_id,
            mesh: Arc::clone(&floor.mesh),
            texture: Arc::clone(&floor.texture),
            texture_mips: None,
            model_matrix: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, -0.5, 0.0, 1.0],
            ],
            normal_matrix: IDENTITY_NORMAL_MATRIX,
            dynamic_geometry: false,
            local_bounds: Some(floor.local_bounds),
            visible_in_camera: true,
            skin_vertices: None,
            skin_matrices: None,
            material: None,
        });
        let _ = IDENTITY_MODEL_MATRIX;
        // Four perimeter walls matching exact physics half-extents.
        for (pos, scale) in [
            ([0.0, 2.5, -12.0], [25.0, 5.0, 1.0]),
            ([0.0, 2.5, 12.0], [25.0, 5.0, 1.0]),
            ([-12.0, 2.5, 0.0], [1.0, 5.0, 24.0]),
            ([12.0, 2.5, 0.0], [1.0, 5.0, 24.0]),
        ] {
            static_instances.push(instance_at(&wall_unit, pos, scale, Quat::IDENTITY));
        }
        // Two Sculta beveled tactical barricades + two Sculta architectural pillars.
        static_instances.push(instance_at(
            &barricade,
            [-6.8, BARRICADE_HALF_EXTENTS[1], 2.5],
            [1.0, 1.0, 1.0],
            Quat::IDENTITY,
        ));
        static_instances.push(instance_at(
            &barricade,
            [6.8, BARRICADE_HALF_EXTENTS[1], 2.5],
            [1.0, 1.0, 1.0],
            Quat::IDENTITY,
        ));
        static_instances.push(instance_at(
            &pillar,
            [-2.2, PILLAR_HALF_EXTENTS[1], -4.0],
            [1.0, 1.0, 1.0],
            Quat::IDENTITY,
        ));
        static_instances.push(instance_at(
            &pillar,
            [2.2, PILLAR_HALF_EXTENTS[1], -4.0],
            [1.0, 1.0, 1.0],
            Quat::IDENTITY,
        ));

        Ok(Self {
            medkit,
            static_instances,
        })
    }

    pub fn push_medkit(&self, pos: [f32; 3], time_secs: f32, out: &mut Vec<MeshInstance>) {
        let bob = (time_secs * 2.8).sin() * 0.08 + 0.08;
        let rot = Quat::from_rotation_y(time_secs * 1.6);
        out.push(instance_at(
            &self.medkit,
            [pos[0], pos[1] + bob, pos[2]],
            [1.0, 1.0, 1.0],
            rot,
        ));
    }
}
