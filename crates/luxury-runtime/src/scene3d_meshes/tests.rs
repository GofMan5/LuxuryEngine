use super::*;
use crate::{Camera3D, CameraPose3D, Move3D, project_clip};
use luxury_scene::{
    AssetBinding, Body3DDocument, GltfError, LightDocument, ModelAsset, Scene3D, StaticModel, Uuid,
    load_gltf_with,
};
use pose::{fit_transform, turn_to_facing};
use std::time::Duration;

fn model() -> StaticModel {
    // A unit triangle in the XY plane with +Z normals, 2 × 2 texture.
    load_gltf_with(
        include_bytes!("../../../../samples/gltf-triangle-project/assets/triangle.gltf"),
        |uri| {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../samples/gltf-triangle-project/assets");
            let path = root.join(uri);
            std::fs::read(&path).map_err(|e| GltfError::Io(format!("{uri}: {e}")))
        },
    )
    .unwrap()
}

fn body_with(asset: Option<AssetBinding>, light: Option<[f32; 3]>) -> World3D {
    let scene = Scene3D {
        bodies: vec![Body3DDocument {
            id: Uuid::from_u128(1),
            name: "Prop".into(),
            half_extents: [0.5, 0.5, 0.5],
            center: [0.0, 1.0, 0.0],
            dynamic: false,
            asset,
            rotation_xyzw: luxury_scene::default_identity_quat(),
            scale: luxury_scene::default_unit_scale(),
            shape: luxury_scene::ColliderShape3D::Box,
            active: true,
            tags: Vec::new(),
            mover: None,
            material: None,
            mass_kg: None,
            restitution: None,
            friction: None,
        }],
        triggers: Vec::new(),
        character: Uuid::from_u128(1),
        speed: 3.0,
        gravity: 9.81,
        camera: None,
        light: light.map(|direction| LightDocument { direction }),
        lights: Vec::new(),
        atmosphere: None,
        audio_emitters: Vec::new(),
        particle_emitters: Vec::new(),
        air_density: None,
        world_origin: None,
        terrain: None,
        waters: Vec::new(),
    };
    // The character must be dynamic; make the body dynamic for the
    // runtime's sake â€” it is static for the test's purpose.
    let mut scene = scene;
    scene.bodies[0].dynamic = true;
    World3D::from_scene(&scene).unwrap()
}

fn view() -> CameraView3D {
    CameraView3D {
        camera: Camera3D::new(60.0, 0.1, 100.0).unwrap(),
        pose: CameraPose3D::new(
            Vec3::new(0.0, 1.0, 6.0),
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(0.0, 1.0, 0.0),
        )
        .unwrap(),
    }
}

fn models() -> Vec<ModelAsset> {
    vec![ModelAsset {
        id: Uuid::from_u128(42),
        path: "assets/triangle.gltf".into(),
        model: model(),
    }]
}

/// A binding names a node; the node's whole subtree is what the body
/// shows. A container node (no mesh of its own) with a mesh child is
/// bound through the child â€” it used to be refused as "node without
/// mesh" and its children were silently never drawn.
#[test]
fn a_bound_node_shows_its_whole_subtree() {
    // Same unit triangle as the sample, one node with two primitives
    // (textured + plain), under a mesh-less container node.
    let positions: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let normals: [f32; 9] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let uvs: [f32; 6] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let mut bin = Vec::new();
    for v in positions {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in normals {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in uvs {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    bin.extend_from_slice(&[0, 0, 1, 0, 2, 0, 0, 0]);
    let document = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [
            { "name": "Container", "children": [1, 2], "translation": [10.0, 0.0, 0.0] },
            { "name": "Left", "mesh": 0, "translation": [-0.5, 0.0, 0.0] },
            { "name": "Right", "mesh": 0, "translation": [0.5, 0.0, 0.0] }
        ],
        "meshes": [{ "primitives": [
            { "mode": 4, "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
             "indices": 3, "material": 0 },
            { "mode": 4, "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
             "indices": 3, "material": 1 }
        ]}],
        "materials": [
            { "pbrMetallicRoughness": { "baseColorFactor": [1.0, 0.0, 0.0, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.5 } },
            { "pbrMetallicRoughness": { "baseColorFactor": [0.0, 0.0, 1.0, 1.0] } }
        ],
        "buffers": [{ "uri": "tri.bin", "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 72, "byteLength": 24 },
            { "buffer": 0, "byteOffset": 96, "byteLength": 6 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" }
        ]
    });
    let bytes = bin.clone();
    let model = load_gltf_with(&serde_json::to_vec(&document).unwrap(), move |uri| {
        assert_eq!(uri, "tri.bin");
        Ok(bytes.clone())
    })
    .unwrap();
    let models = vec![ModelAsset {
        id: Uuid::from_u128(7),
        path: "parts.gltf".into(),
        model,
    }];
    let binding = AssetBinding {
        asset_id: Uuid::from_u128(7),
        node: 0,
    };
    let world = body_with(Some(binding), None);
    let frames = mesh_frames(&world, &models, &view(), 16.0 / 9.0).unwrap();
    // 2 nodes Ã— 2 primitives: four batches, parents first (container
    // has no geometry of its own), in document order below it.
    assert_eq!(frames.len(), 4, "every primitive of the subtree");
    let red = [1.0, 0.0, 0.0, 1.0];
    let blue = [0.0, 0.0, 1.0, 1.0];
    for frame in &frames {
        assert_eq!(frame.mesh.vertices.len(), 3);
        // The material's linear factors reach the vertex untouched; the
        // GPU shades them (M7-31), the host applies no lighting.
        let base_color = frame.mesh.vertices[0].base_color;
        let is = |expected: [f32; 4]| (0..4).all(|i| (base_color[i] - expected[i]).abs() < 1e-5);
        assert!(
            is(red) || is(blue),
            "the material's base colour, unshaded: {base_color:?}"
        );
        // The material's factors: the red one is authored a dielectric,
        // the blue one leaves them out and gets the glTF defaults.
        assert_eq!(
            frame.mesh.vertices[0].metallic,
            if is(red) { 0.0 } else { 1.0 }
        );
        assert_eq!(
            frame.mesh.vertices[0].roughness,
            if is(red) { 0.5 } else { 1.0 }
        );
    }
    // The two colours alternate per node: node "Left" = red, blue;
    // node "Right" = red, blue. The world x of the second vertex of each
    // frame tells the nodes apart: the whole subtree is fitted into the
    // 1 m box, so Left's triangles sit left of centre and Right's right.
    let x = |frame: &MeshFrame| frame.mesh.vertices[1].world[0];
    assert!(x(&frames[0]) < x(&frames[2]), "Left before Right");
    assert!(
        (x(&frames[0]) - x(&frames[1])).abs() < 1e-6,
        "same node, same geometry"
    );

    // A container whose subtree has no geometry is refused by name.
    let document = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "Empty", "children": [1] }, { "name": "Child" }]
    });
    let empty = load_gltf_with(&serde_json::to_vec(&document).unwrap(), |_| {
        Ok::<Vec<u8>, GltfError>(Vec::new())
    })
    .unwrap();
    let models = vec![ModelAsset {
        id: Uuid::from_u128(7),
        path: "empty.gltf".into(),
        model: empty,
    }];
    let error = mesh_frames(&world, &models, &view(), 16.0 / 9.0).unwrap_err();
    assert!(
        matches!(error, MeshBindError::NodeWithoutMesh { node: 0, .. }),
        "{error}"
    );
}

/// A bound body yields one frame per primitive; the mesh is fitted to the
/// body's box: the unit triangle's longest axis becomes the box's
/// shortest full extent (1 m), centred on the body.
#[test]
fn binds_the_sample_node_into_the_body_box() {
    let binding = AssetBinding {
        asset_id: Uuid::from_u128(42),
        node: 0,
    };
    // An authored light along the node's own world normal (the sample's
    // node is turned âˆ’90Â° about Y, so +Z becomes âˆ’X): fully lit.
    let normal = models()[0].model.world[0].transform_vector3(Vec3::new(0.0, 0.0, 1.0));
    let light: [f32; 3] = [normal.x, normal.y, normal.z];
    let world = body_with(Some(binding), Some(light));
    assert_eq!(
        effective_light(&world, &view()),
        normal.normalize(),
        "the authored light wins over the headlight"
    );
    let frames = mesh_frames(&world, &models(), &view(), 16.0 / 9.0).unwrap();
    assert_eq!(frames.len(), 1);
    let mesh = &frames[0].mesh;
    assert_eq!(mesh.vertices.len(), 3);
    assert_eq!(mesh.indices, vec![0, 1, 2]);
    // The frames are world-space: project them the way the GPU will and
    // all three vertices land in front of the camera (depth 0..1) and
    // inside the frame â€” the body is at the frame centre.
    let lighting = mesh_lighting(&world, &view(), 16.0 / 9.0).unwrap();
    for vertex in &mesh.vertices {
        let ndc = ndc_of(&lighting, vertex.world);
        assert!(ndc[2] > 0.0 && ndc[2] < 1.0, "{ndc:?}");
        assert!(ndc[0].abs() <= 1.0 && ndc[1].abs() <= 1.0, "{ndc:?}");
        // Unit normals, facing the camera (+Z): the sample's own.
        assert!((vertex.normal[2] - 1.0).abs() < 1e-4, "{:?}", vertex.normal);
    }
    // The material reaches the vertex as authored: linear factor and
    // the explicit dielectric metal/rough of the sample.
    assert_eq!(mesh.vertices[0].base_color, [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(mesh.vertices[0].metallic, 0.0);
    assert_eq!(mesh.vertices[0].roughness, 0.5);
    // The light travels with the scene: the authored direction points
    // down the light, the shader wants the direction *towards* it.
    assert!(
        (lighting.light_direction[2] + 1.0).abs() < 1e-4,
        "{lighting:?}"
    );
    assert_eq!(lighting.light_color, [1.0; 3]);
    assert_eq!(lighting.ambient, MESH_AMBIENT);
    // Without an authored light the headlight is the camera's forward.
    let headlit = body_with(Some(binding), None);
    let lighting = mesh_lighting(&headlit, &view(), 16.0 / 9.0).unwrap();
    assert!(
        (lighting.light_direction[2] - 1.0).abs() < 1e-4,
        "{lighting:?}"
    );
    let frames = mesh_frames(&headlit, &models(), &view(), 16.0 / 9.0).unwrap();
    assert_eq!(frames[0].texture.width, 2);
    // No binding: no frames, no error.
    let plain = body_with(None, None);
    assert!(
        mesh_frames(&plain, &models(), &view(), 16.0 / 9.0)
            .unwrap()
            .is_empty()
    );
}

/// NDC `xyz` of a world point under a lighting's view-projection: what
/// the mesh pass's vertex shader computes.
fn ndc_of(lighting: &MeshLighting, world: [f32; 3]) -> [f32; 3] {
    let clip = project_clip(lighting.view_projection, Vec3::from(world));
    let w = clip[3].max(f32::MIN_POSITIVE);
    [clip[0] / w, clip[1] / w, clip[2] / w]
}

/// Screen width (NDC) of a frame's silhouette, projected the way the
/// GPU projects it.
fn screen_width(lighting: &MeshLighting, frame: &MeshFrame) -> f32 {
    let xs: Vec<f32> = frame
        .mesh
        .vertices
        .iter()
        .map(|v| ndc_of(lighting, v.world)[0])
        .collect();
    xs.iter().cloned().fold(f32::MIN, f32::max) - xs.iter().cloned().fold(f32::MAX, f32::min)
}

/// The yaw turns +Z into the facing about the body's centre, leaving
/// the centre where it is and the model's "up" untouched.
#[test]
fn turn_to_facing_yaws_about_the_centre() {
    let centre = [0.0, 1.0, 0.0];
    let (identity, rotation) = turn_to_facing(Vec3::new(0.0, 0.0, 1.0), centre);
    let forward = identity.transform_point3(Vec3::new(0.0, 1.0, 1.0));
    assert!(
        (forward - Vec3::new(0.0, 1.0, 1.0)).length() < 1e-6,
        "{forward}"
    );
    assert!((rotation * Vec3::new(0.0, 0.0, 1.0) - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-6);
    // Facing +X: the point in front of the centre moves to its right,
    // up stays up.
    let (turn, rotation) = turn_to_facing(Vec3::new(1.0, 0.0, 0.0), centre);
    let front = turn.transform_point3(Vec3::new(0.0, 1.0, 1.0));
    assert!(
        (front - Vec3::new(1.0, 1.0, 0.0)).length() < 1e-6,
        "{front}"
    );
    let up = rotation * Vec3::new(0.0, 1.0, 0.0);
    assert!((up - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-6, "{up}");
    let kept = turn.transform_point3(Vec3::from(centre));
    assert!(
        (kept - Vec3::from(centre)).length() < 1e-6,
        "the centre stays"
    );
    // A diagonal is a 45Â° yaw; the vertical part of the facing is ignored.
    let (turn, _) = turn_to_facing(Vec3::new(1.0, 7.0, 1.0), centre);
    let diagonal = turn.transform_point3(Vec3::new(0.0, 1.0, 1.0));
    assert!(
        (diagonal - Vec3::new(2.0_f32.sqrt() / 2.0, 1.0, 2.0_f32.sqrt() / 2.0)).length() < 1e-5
    );
    // Zero facing: no turn at all.
    let (none, _) = turn_to_facing(Vec3::ZERO, centre);
    let unchanged = none.transform_point3(Vec3::new(0.25, 1.0, 1.0));
    assert!((unchanged - Vec3::new(0.25, 1.0, 1.0)).length() < 1e-6);
}

/// Every refusal is named; nothing is drawn silently.
#[test]
fn binding_errors_name_the_asset_and_node() {
    let binding = AssetBinding {
        asset_id: Uuid::from_u128(99),
        node: 0,
    };
    let world = body_with(Some(binding), None);
    let error = mesh_frames(&world, &models(), &view(), 16.0 / 9.0).unwrap_err();
    assert_eq!(error, MeshBindError::MissingAsset(Uuid::from_u128(99)));
    assert!(
        error.to_string().contains(&Uuid::from_u128(99).to_string()),
        "names the asset: {error}"
    );
    // Node 7 is outside the sample's single node.
    let binding = AssetBinding {
        asset_id: Uuid::from_u128(42),
        node: 7,
    };
    let world = body_with(Some(binding), None);
    let error = mesh_frames(&world, &models(), &view(), 16.0 / 9.0).unwrap_err();
    assert_eq!(
        error,
        MeshBindError::NodeWithoutMesh {
            asset: Uuid::from_u128(42),
            node: 7
        }
    );
    assert!(
        error.to_string().contains("node 7"),
        "names the node: {error}"
    );
}

/// The fit is uniform and centred: the node's bounding box, scaled,
/// lies inside the body's box and shares its centre.
#[test]
fn fit_transform_is_uniform_and_centred() {
    let binding = AssetBinding {
        asset_id: Uuid::from_u128(42),
        node: 0,
    };
    let world = body_with(Some(binding), None);
    let body = world.body(Uuid::from_u128(1)).unwrap();
    let fit = fit_transform(&models()[0].model, 0, &body).unwrap();
    // Apply the node's own world matrix first (as `mesh_frames` does):
    // the sample's matrix is a âˆ’90Â° turn about Y, so x â†’ âˆ’z.
    let node = models()[0].model.world[0];
    let corners = [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    ];
    let placed: Vec<Vec3> = corners
        .iter()
        .map(|c| fit.transform_point3(node.transform_point3(*c)))
        .collect();
    // Half-extents 0.5 â†’ the box is 1 m on every axis; the model's
    // longest axis is 1 â†’ scale 1, and the fitted bounding box is
    // centred on the body's centre (0, 1, 0).
    let min = placed
        .iter()
        .copied()
        .fold(Vec3::splat(f32::INFINITY), Vec3::min);
    let max = placed
        .iter()
        .copied()
        .fold(Vec3::splat(f32::NEG_INFINITY), Vec3::max);
    let mid = (min + max) * 0.5;
    assert!(
        (mid - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-5,
        "centred: {mid}"
    );
    // Every vertex lies inside the body's box.
    for p in &placed {
        assert!(p.x >= -0.5 - 1e-5 && p.x <= 0.5 + 1e-5, "x inside: {p}");
        assert!(p.y >= 0.5 - 1e-5 && p.y <= 1.5 + 1e-5, "y inside: {p}");
        assert!(p.z >= -0.5 - 1e-5 && p.z <= 0.5 + 1e-5, "z inside: {p}");
    }
    // Uniform scale: the triangle's legs keep their 1 m length.
    assert!((placed[0] - placed[1]).length() - 1.0 < 1e-5);
    assert!((placed[0] - placed[2]).length() - 1.0 < 1e-5);
}

#[test]
fn fit_body_transform_keeps_tall_character_grounded_in_capsule() {
    let mut body = crate::Body3D::dynamic_box([0.0, 1.0, 0.0], [0.46, 1.0, 0.46]);
    body.shape = luxury_scene::ColliderShape3D::Capsule;
    let bmin = Vec3::new(-0.46, -1.0, -0.26);
    let bmax = Vec3::new(0.46, 0.98, 0.19);
    let fit = pose::fit_body_transform(bmin, bmax, &body);
    let feet = fit.transform_point3(Vec3::new(0.0, bmin.y, 0.0));
    let head = fit.transform_point3(Vec3::new(0.0, bmax.y, 0.0));
    assert!(
        feet.y.abs() <= 0.02,
        "character boots must stand near y=0 ground (got {})",
        feet.y
    );
    assert!(
        (head.y - 1.99).abs() <= 0.03,
        "character height must fill ~2 m capsule instead of shrinking to horizontal radius (got {})",
        head.y
    );
}

/// The presented yaw turns towards the facing along the shortest arc
/// at no more than the configured rate, reaches it exactly (no
/// overshoot, no jitter), is continuous across the Â±Ï€ seam, and snaps
/// when the rate or the step is not positive.
#[test]
fn facing_yaw_turns_along_the_shortest_arc_at_a_bounded_rate() {
    const TAU: f32 = std::f32::consts::TAU;
    const RATE: f32 = std::f32::consts::FRAC_PI_2; // rad/s
    let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
    let (plus_z, minus_x, minus_z) = (
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(0.0, 0.0, -1.0),
    );
    // A fresh state is already turned: no swing-in on the first frame.
    let mut yaw = FacingYaw::facing(plus_z);
    assert!(near(yaw.advance(plus_z, 1.0 / 60.0, RATE), 0.0));

    // +Z â†’ âˆ’X is a quarter turn along the short way (âˆ’Ï€/2, reported as
    // 3Ï€/2 in [0, 2Ï€)), not the long way round (+3Ï€/2): at Ï€/2 rad/s
    // and 10 ms steps it takes exactly 100 steps and never moves more
    // than RATEÂ·dt per step.
    let mut yaw = FacingYaw::facing(plus_z);
    let mut previous = 0.0_f32;
    let mut steps = 0;
    for _ in 0..400 {
        let current = yaw.advance(minus_x, 0.01, RATE);
        let delta = (current - previous + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        let delta = delta.abs();
        assert!(
            delta <= RATE * 0.01 + 1e-5,
            "step {steps}: {delta} exceeds the rate"
        );
        assert!(current >= TAU - std::f32::consts::FRAC_PI_2 - 1e-5);
        previous = current;
        steps += 1;
        if near(current, TAU - std::f32::consts::FRAC_PI_2) {
            break;
        }
    }
    // 100 steps give or take one: float rounding decides whether the
    // last sliver is above or below the arrival tolerance.
    assert!(
        (99..=101).contains(&steps),
        "a quarter turn takes 1 s: {steps}"
    );
    // Reached: further steps do not move it (no overshoot, no jitter).
    for _ in 0..10 {
        assert!(near(
            yaw.advance(minus_x, 0.01, RATE),
            TAU - std::f32::consts::FRAC_PI_2
        ));
    }

    // A half turn from +Z to âˆ’Z goes through one of the Â±Ï€/2 sides in
    // 200 steps, and once there a new target across the Â±Ï€ seam is
    // reached by the short way (continuous, never spinning a full turn).
    let mut yaw = FacingYaw::facing(plus_z);
    let mut steps = 0;
    let mut last;
    while {
        last = yaw.advance(minus_z, 0.01, RATE);
        steps += 1;
        !near(last, std::f32::consts::PI)
    } {
        assert!(steps <= 201, "a half turn takes 2 s, got {steps}");
    }
    assert!(
        (199..=201).contains(&steps),
        "a half turn takes 2 s: {steps}"
    );
    assert!(near(last, std::f32::consts::PI));
    let mut steps = 0;
    let mut max_step = 0.0_f32;
    // From Ï€ (facing âˆ’Z) to +X (Ï€/2): the short way is âˆ’Ï€/2 (100 steps).
    while {
        let current = yaw.advance(Vec3::new(1.0, 0.0, 0.0), 0.01, RATE);
        max_step = max_step.max((current - last).abs().min(TAU - (current - last).abs()));
        last = current;
        steps += 1;
        !near(current, std::f32::consts::FRAC_PI_2)
    } {
        assert!(steps <= 101, "back across the seam took {steps}");
    }
    assert!(
        (99..=101).contains(&steps),
        "back across the seam takes 1 s: {steps}"
    );
    assert!(
        max_step <= RATE * 0.01 + 1e-5,
        "seam-crossing step {max_step}"
    );

    // Snaps: a non-positive rate, a zero or non-finite step, and a
    // non-finite rate turn instantly to the target.
    let mut yaw = FacingYaw::facing(plus_z);
    assert!(near(
        yaw.advance(minus_x, 0.01, 0.0),
        TAU - std::f32::consts::FRAC_PI_2
    ));
    let mut yaw = FacingYaw::facing(plus_z);
    assert!(near(
        yaw.advance(minus_x, 0.0, RATE),
        TAU - std::f32::consts::FRAC_PI_2
    ));
    let mut yaw = FacingYaw::facing(plus_z);
    assert!(near(
        yaw.advance(minus_x, f32::NAN, RATE),
        TAU - std::f32::consts::FRAC_PI_2
    ));
    let mut yaw = FacingYaw::facing(plus_z);
    assert!(near(
        yaw.advance(minus_x, 0.01, f32::NAN),
        TAU - std::f32::consts::FRAC_PI_2
    ));
    // A zero facing is the target +Z (turned to at the rate, not
    // snapped), and the vertical part of a facing is ignored: a jump
    // does not tilt the mesh, and a facing of +Z with a rise is yaw 0.
    let mut yaw = FacingYaw::facing(minus_x);
    let mut steps = 0;
    while !near(yaw.advance(Vec3::ZERO, 0.01, RATE), 0.0) {
        steps += 1;
        assert!(steps <= 101, "back to +Z from âˆ’X takes 1 s, got {steps}");
    }
    assert!((99..=101).contains(&steps), "back to +Z takes 1 s: {steps}");
    let mut yaw = FacingYaw::facing(plus_z);
    assert!(near(yaw.advance(Vec3::new(0.0, 9.0, 1.0), 1.0, RATE), 0.0));
}

/// `mesh_frames_turned` draws the character at the presented yaw and
/// nothing else: a flat triangle facing the camera is foreshortened by
/// cos(yaw) â€” 45Â° leaves 1/âˆš2 of its width, 90Â° leaves it edge-on â€” the
/// presented yaw that equals the facing reproduces the snapped frames,
/// and `None` is the snap.
#[test]
fn mesh_frames_turned_draws_the_character_at_the_presented_yaw() {
    let models = models();
    let binding = AssetBinding {
        asset_id: Uuid::from_u128(42),
        node: 0,
    };
    let mut world = body_with(Some(binding), None);
    // Walk right: the runtime's facing is +X (a quarter turn from +Z).
    world
        .step(
            Duration::from_millis(10),
            Move3D {
                right: true,
                ..Move3D::default()
            },
        )
        .unwrap();
    assert!(world.character_facing().x > 0.99);
    let frames_at =
        |yaw: Option<f32>| mesh_frames_turned(&world, &models, &view(), 16.0 / 9.0, yaw).unwrap();
    // Screen width of the character's first mesh, projected the way the
    // GPU projects it.
    let lighting = mesh_lighting(&world, &view(), 16.0 / 9.0).unwrap();
    let width = |frames: &[MeshFrame]| -> f32 {
        let mut min = f32::MAX;
        let mut max = f32::MIN;
        for vertex in &frames[0].mesh.vertices {
            let x = ndc_of(&lighting, vertex.world)[0];
            min = min.min(x);
            max = max.max(x);
        }
        max - min
    };
    let unturned = width(&frames_at(Some(0.0)));
    let quarter = width(&frames_at(Some(std::f32::consts::FRAC_PI_2)));
    let diagonal = width(&frames_at(Some(std::f32::consts::FRAC_PI_4)));
    assert!(unturned > 0.1, "the triangle faces the camera: {unturned}");
    assert!(quarter < 1e-3, "edge-on at 90Â°: {quarter}");
    assert!(
        // Perspective, not orthographic: the turned plane has varying
        // depth, so the ratio is 1/âˆš2 to within a couple of per mille.
        ((diagonal / unturned) - std::f32::consts::FRAC_1_SQRT_2).abs() < 3e-3,
        "45Â° foreshortens by 1/âˆš2: {diagonal} vs {unturned}"
    );
    // The presented yaw that equals the facing reproduces the snap,
    // and `None` is the snap.
    let snapped = mesh_frames(&world, &models, &view(), 16.0 / 9.0).unwrap();
    let presented = frames_at(Some(std::f32::consts::FRAC_PI_2));
    assert_eq!(snapped[0].mesh.vertices, presented[0].mesh.vertices);
    assert_eq!(snapped[0].mesh.vertices, frames_at(None)[0].mesh.vertices);
}

/// A rotated parent reaches the GPU data: a container turned 90Â° about
/// Y swings its children from left/right of each other to front/behind,
/// so in the frame the two triangles share a screen column and differ
/// in depth â€” and their normals turn with them (lit from the side).
#[test]
fn a_rotated_parent_turns_its_subtree() {
    let positions: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let normals: [f32; 9] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let uvs: [f32; 6] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let mut bin = Vec::new();
    for v in positions {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in normals {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in uvs {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    bin.extend_from_slice(&[0, 0, 1, 0, 2, 0, 0, 0]);
    // Quarter turn about +Y: (x, y, z) â†’ (z, y, âˆ’x), quaternion (0, âˆš2/2, 0, âˆš2/2).
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let document = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [
            { "name": "Turned", "children": [1, 2], "rotation": [0.0, half, 0.0, half] },
            { "name": "Left", "mesh": 0, "translation": [-0.5, 0.0, 0.0] },
            { "name": "Right", "mesh": 0, "translation": [0.5, 0.0, 0.0] }
        ],
        "meshes": [{ "primitives": [
            { "mode": 4, "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
             "indices": 3, "material": 0 }
        ]}],
        "materials": [
            { "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 1.0] } }
        ],
        "buffers": [{ "uri": "tri.bin", "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 72, "byteLength": 24 },
            { "buffer": 0, "byteOffset": 96, "byteLength": 6 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" }
        ]
    });
    let model = load_gltf_with(&serde_json::to_vec(&document).unwrap(), |uri| {
        assert_eq!(uri, "tri.bin");
        Ok::<Vec<u8>, GltfError>(bin.clone())
    })
    .unwrap();
    // The importer resolved the parent's rotation into the children's
    // world transforms: left/right became behind/front.
    let left = model.world[1].transform_point3(Vec3::ZERO);
    let right = model.world[2].transform_point3(Vec3::ZERO);
    assert!((left - Vec3::new(0.0, 0.0, 0.5)).length() < 1e-6, "{left}");
    assert!(
        (right - Vec3::new(0.0, 0.0, -0.5)).length() < 1e-6,
        "{right}"
    );
    let normal = model.world[1].transform_vector3(Vec3::new(0.0, 0.0, 1.0));
    assert!(
        (normal - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-6,
        "{normal}"
    );

    // Bound to the turned container: both children are drawn, on one
    // screen column, at different depths â€” the near one in front.
    let models = vec![ModelAsset {
        id: Uuid::from_u128(7),
        path: "assets/turned.gltf".into(),
        model,
    }];
    let world = body_with(
        Some(AssetBinding {
            asset_id: Uuid::from_u128(7),
            node: 0,
        }),
        None,
    );
    let frames = mesh_frames(&world, &models, &view(), 16.0 / 9.0).unwrap();
    assert_eq!(frames.len(), 2, "one batch per child");
    let lighting = mesh_lighting(&world, &view(), 16.0 / 9.0).unwrap();
    let centre_x = |frame: &MeshFrame| {
        frame
            .mesh
            .vertices
            .iter()
            .map(|vertex| ndc_of(&lighting, vertex.world)[0])
            .sum::<f32>()
            / 3.0
    };
    let mean_z = |frame: &MeshFrame| {
        frame
            .mesh
            .vertices
            .iter()
            .map(|vertex| ndc_of(&lighting, vertex.world)[2])
            .sum::<f32>()
            / 3.0
    };
    assert!(
        (centre_x(&frames[0]) - centre_x(&frames[1])).abs() < 1e-3,
        "one screen column: {} vs {}",
        centre_x(&frames[0]),
        centre_x(&frames[1])
    );
    assert!(
        mean_z(&frames[0]) < mean_z(&frames[1]),
        "the turned container's left child is now in front: {} vs {}",
        mean_z(&frames[0]),
        mean_z(&frames[1])
    );
    // The turned child faces +X (its normals went through the
    // container's turn); the light is the headlight, the camera's own
    // forward, which the shader receives as the direction towards it.
    for vertex in &frames[0].mesh.vertices {
        assert!((vertex.normal[0] - 1.0).abs() < 1e-4, "{:?}", vertex.normal);
    }
    assert!(
        (lighting.light_direction[2] - 1.0).abs() < 1e-4,
        "{lighting:?}"
    );
}

fn json_view(offset: usize, length: usize) -> serde_json::Value {
    serde_json::json!({ "buffer": 0, "byteOffset": offset, "byteLength": length })
}

fn json_accessor(view: usize, component_type: u32, count: usize, kind: &str) -> serde_json::Value {
    serde_json::json!({
        "bufferView": view, "componentType": component_type, "count": count, "type": kind
    })
}

/// A skinned node is placed by its parent's transform, never by its own
/// TRS (glTF ignores the transform of a node with a skin): in the bind
/// pose the skinning sum is the identity, so the vertices are already
/// in the parent's space. The skinned frame equals a rigid frame whose
/// node has the identity transform under the same parent â€” and differs
/// from what the node's own (large) translation would have produced.
#[test]
fn a_skinned_node_is_placed_by_its_parent_not_its_own_transform() {
    let positions: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let normals: [f32; 9] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let uvs: [f32; 6] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    // Skinning data: one joint (index 0) with full weight, and the
    // joint's inverse bind matrix (identity).
    let joints: [u8; 12] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let weights: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
    let identity: [f32; 16] = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    // Quarter turn about +Y: (x, y, z) â†’ (z, y, âˆ’x).
    let quarter = std::f32::consts::FRAC_1_SQRT_2;
    let model = |skinned: bool, own_turn: bool| -> StaticModel {
        let mut bin = Vec::new();
        for v in positions {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        for v in normals {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        for v in uvs {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        bin.extend_from_slice(&[0, 0, 1, 0, 2, 0, 0, 0]);
        let (views, accessors, skin_attributes) = if skinned {
            // The indices view is 6 bytes; drop the 2 pad bytes the
            // rigid document keeps so joints start at 102.
            bin.truncate(102);
            bin.extend_from_slice(&joints);
            bin.extend_from_slice(&[0; 2]);
            for v in weights {
                bin.extend_from_slice(&v.to_le_bytes());
            }
            for v in identity {
                bin.extend_from_slice(&v.to_le_bytes());
            }
            (
                vec![
                    json_view(0, 36),
                    json_view(36, 36),
                    json_view(72, 24),
                    json_view(96, 6),
                    json_view(102, 12),
                    json_view(116, 48),
                    json_view(164, 64),
                ],
                vec![
                    json_accessor(0, 5126, 3, "VEC3"),
                    json_accessor(1, 5126, 3, "VEC3"),
                    json_accessor(2, 5126, 3, "VEC2"),
                    json_accessor(3, 5123, 3, "SCALAR"),
                    json_accessor(4, 5121, 3, "VEC4"),
                    json_accessor(5, 5126, 3, "VEC4"),
                    json_accessor(6, 5126, 1, "MAT4"),
                ],
                serde_json::json!({ "JOINTS_0": 4, "WEIGHTS_0": 5 }),
            )
        } else {
            (
                vec![
                    json_view(0, 36),
                    json_view(36, 36),
                    json_view(72, 24),
                    json_view(96, 6),
                ],
                vec![
                    json_accessor(0, 5126, 3, "VEC3"),
                    json_accessor(1, 5126, 3, "VEC3"),
                    json_accessor(2, 5126, 3, "VEC2"),
                    json_accessor(3, 5123, 3, "SCALAR"),
                ],
                serde_json::json!({}),
            )
        };
        let mut attributes = serde_json::json!({ "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 });
        for (name, index) in skin_attributes.as_object().unwrap() {
            attributes[name] = index.clone();
        }
        // The node's own TRS: a 100-unit translation and, when asked,
        // a quarter turn â€” both ignored for a skinned node.
        let body = serde_json::json!({
            "name": "Body", "mesh": 0, "translation": [100.0, 0.0, 0.0],
            "rotation": if own_turn {
                [0.0, quarter, 0.0, quarter]
            } else {
                [0.0, 0.0, 0.0, 1.0]
            }
        });
        let mut document = serde_json::json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [
                { "name": "Rig", "children": [1, 2], "translation": [0.0, 0.5, 0.0] },
                body,
                { "name": "Hip" }
            ],
            "meshes": [{ "primitives": [
                { "mode": 4, "attributes": attributes, "indices": 3, "material": 0 }
            ]}],
            "materials": [
                { "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 1.0] } }
            ],
            "buffers": [{ "uri": "tri.bin", "byteLength": bin.len() }],
            "bufferViews": views,
            "accessors": accessors
        });
        if skinned {
            document["nodes"][1]["skin"] = serde_json::json!(0);
            document["skins"] = serde_json::json!([{ "joints": [2], "inverseBindMatrices": 6 }]);
        }
        load_gltf_with(&serde_json::to_vec(&document).unwrap(), |uri| {
            assert_eq!(uri, "tri.bin");
            Ok::<Vec<u8>, GltfError>(bin.clone())
        })
        .unwrap_or_else(|e| panic!("skinned={skinned}: {e}"))
    };
    let skinned = model(true, true);
    assert_eq!(skinned.node_skins, vec![None, Some(0), None]);
    assert_eq!(skinned.parents, vec![None, Some(0), Some(0)]);
    assert_eq!(skinned.skins[0].joints, vec![2]);
    assert_eq!(skinned.skins[0].inverse_bind, vec![Mat4::IDENTITY]);
    // The importer still resolves the node's own TRS into `world`; the
    // placement rule is what ignores it.
    assert_eq!(
        skinned.world[1].transform_point3(Vec3::ZERO),
        Vec3::new(100.0, 0.5, 0.0)
    );
    assert_eq!(
        skinned.node_to_model(1).transform_point3(Vec3::ZERO),
        Vec3::new(0.0, 0.5, 0.0),
        "a skinned node is placed by its parent"
    );

    let frames = |model: StaticModel| {
        let models = vec![ModelAsset {
            id: Uuid::from_u128(8),
            path: "assets/skinned.gltf".into(),
            model,
        }];
        let world = body_with(
            Some(AssetBinding {
                asset_id: Uuid::from_u128(8),
                node: 1,
            }),
            None,
        );
        mesh_frames(&world, &models, &view(), 16.0 / 9.0).unwrap()
    };
    let skinned_frames = frames(skinned);
    let control_frames = frames(model(false, false));
    assert_eq!(skinned_frames.len(), 1);
    for (a, b) in skinned_frames[0]
        .mesh
        .vertices
        .iter()
        .zip(&control_frames[0].mesh.vertices)
    {
        assert!(
            (a.world[0] - b.world[0]).abs() < 1e-5
                && (a.world[1] - b.world[1]).abs() < 1e-5
                && (a.world[2] - b.world[2]).abs() < 1e-5
                && a.normal == b.normal,
            "bind pose == a rigid identity node under the same parent: {:?} vs {:?}",
            a.world,
            b.world
        );
    }
    // Negative control: the same quarter turn on a rigid node turns the
    // triangle edge-on (its silhouette collapses to a column), whereas
    // the skinned node keeps its face-on silhouette â€” the skinned
    // node's own TRS is not what places or turns its mesh. The fit
    // centres either way, so compare silhouette widths, not positions.
    let lighting = mesh_lighting(
        &body_with(
            Some(AssetBinding {
                asset_id: Uuid::from_u128(8),
                node: 1,
            }),
            None,
        ),
        &view(),
        16.0 / 9.0,
    )
    .unwrap();
    let width = |frame: &MeshFrame| screen_width(&lighting, frame);
    let skinned_width = width(&skinned_frames[0]);
    let turned_width = width(&frames(model(false, true))[0]);
    assert!(
        skinned_width > 0.1,
        "the skinned node ignores its own quarter turn: {skinned_width}"
    );
    assert!(
        turned_width < skinned_width / 10.0,
        "a rigid node is turned edge-on: {turned_width} vs {skinned_width}"
    );
}

/// A sampled clip reaches the skinned mesh (M7-29): the joint's quarter
/// turn swings the skinned triangle edge-on through the skinning sum,
/// the clip's first key reproduces the rest frame exactly, and a pose
/// that does not match the model is refused by name.
#[test]
fn a_sampled_clip_poses_the_skinned_mesh() {
    let positions: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let normals: [f32; 9] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let uvs: [f32; 6] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let quarter = std::f32::consts::FRAC_1_SQRT_2;
    let mut bin = Vec::new();
    for v in positions {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in normals {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in uvs {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    bin.extend_from_slice(&[0, 0, 1, 0, 2, 0]);
    bin.extend_from_slice(&[0u8; 12]);
    bin.extend_from_slice(&[0u8; 2]);
    for _ in 0..3 {
        for v in [1.0f32, 0.0, 0.0, 0.0] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let identity: [f32; 16] = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    for v in identity {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    // Clip keys: times 0, 1; Hip rotation identity â†’ quarter turn.
    for v in [0.0f32, 1.0] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, quarter, 0.0, quarter] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    let document = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [
            { "name": "Rig", "children": [1, 2], "translation": [0.0, 0.5, 0.0] },
            { "name": "Body", "mesh": 0, "skin": 0 },
            { "name": "Hip" }
        ],
        "skins": [{ "name": "Arm", "joints": [2], "inverseBindMatrices": 6 }],
        "animations": [{
            "name": "Swing",
            "samplers": [{ "input": 7, "output": 8, "interpolation": "LINEAR" }],
            "channels": [{ "sampler": 0, "target": { "node": 2, "path": "rotation" } }]
        }],
        "meshes": [{ "primitives": [{
            "mode": 4,
            "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2,
                            "JOINTS_0": 4, "WEIGHTS_0": 5 },
            "indices": 3, "material": 0
        }]}],
        "materials": [
            { "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 1.0] } }
        ],
        "buffers": [{ "uri": "tri.bin", "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 72, "byteLength": 24 },
            { "buffer": 0, "byteOffset": 96, "byteLength": 6 },
            { "buffer": 0, "byteOffset": 102, "byteLength": 12 },
            { "buffer": 0, "byteOffset": 116, "byteLength": 48 },
            { "buffer": 0, "byteOffset": 164, "byteLength": 64 },
            { "buffer": 0, "byteOffset": 228, "byteLength": 8 },
            { "buffer": 0, "byteOffset": 236, "byteLength": 32 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" },
            { "bufferView": 4, "componentType": 5121, "count": 3, "type": "VEC4" },
            { "bufferView": 5, "componentType": 5126, "count": 3, "type": "VEC4" },
            { "bufferView": 6, "componentType": 5126, "count": 1, "type": "MAT4" },
            { "bufferView": 7, "componentType": 5126, "count": 2, "type": "SCALAR" },
            { "bufferView": 8, "componentType": 5126, "count": 2, "type": "VEC4" }
        ]
    });
    let model = load_gltf_with(&serde_json::to_vec(&document).unwrap(), |uri| {
        assert_eq!(uri, "tri.bin");
        Ok::<Vec<u8>, GltfError>(bin.clone())
    })
    .unwrap();
    assert_eq!(model.animations.len(), 1);
    let models = vec![ModelAsset {
        id: Uuid::from_u128(9),
        path: "assets/swing.gltf".into(),
        model,
    }];
    let clip = &models[0].model.animations[0];
    assert_eq!(clip.duration(), 1.0);
    let world = body_with(
        Some(AssetBinding {
            asset_id: Uuid::from_u128(9),
            node: 1,
        }),
        None,
    );
    let pose_at = |time: f32| MeshPose {
        asset: Uuid::from_u128(9),
        worlds: models[0]
            .model
            .posed_worlds(&clip.sample(time, models[0].model.nodes.len())),
    };
    let rest = mesh_frames(&world, &models, &view(), 16.0 / 9.0).unwrap();
    let first =
        mesh_frames_posed(&world, &models, &view(), 16.0 / 9.0, None, &pose_at(0.0)).unwrap();
    let lighting = mesh_lighting(&world, &view(), 16.0 / 9.0).unwrap();
    let width = |frame: &MeshFrame| screen_width(&lighting, frame);
    // The clip's first key is the bind pose: the same frame, vertex for
    // vertex, as the unposed path.
    assert_eq!(rest.len(), 1);
    for (a, b) in rest[0].mesh.vertices.iter().zip(&first[0].mesh.vertices) {
        assert_eq!(a.world, b.world, "first key == bind pose");
        assert_eq!(a.normal, b.normal);
        assert_eq!(a.base_color, b.base_color);
    }
    let rest_width = width(&rest[0]);
    assert!(rest_width > 0.1, "{rest_width}");
    // The last key turns the joint (and with it every weighted vertex)
    // a quarter turn: edge-on.
    let turned =
        mesh_frames_posed(&world, &models, &view(), 16.0 / 9.0, None, &pose_at(1.0)).unwrap();
    let turned_width = width(&turned[0]);
    assert!(
        turned_width < rest_width / 10.0,
        "the clip's joint turn reaches the skinned mesh: {turned_width} vs {rest_width}"
    );
    // Halfway: a 45Â° turn â€” between the two, closer to the turned width
    // (cosine), and the frame is not the rest frame.
    let half =
        mesh_frames_posed(&world, &models, &view(), 16.0 / 9.0, None, &pose_at(0.5)).unwrap();
    let half_width = width(&half[0]);
    assert!(
        turned_width < half_width && half_width < rest_width,
        "{half_width}"
    );
    // A pose of the wrong length is refused by name.
    let short = MeshPose {
        asset: Uuid::from_u128(9),
        worlds: Vec::new(),
    };
    let error = mesh_frames_posed(&world, &models, &view(), 16.0 / 9.0, None, &short).unwrap_err();
    assert!(
        matches!(
            error,
            MeshBindError::PoseLength {
                expected: 3,
                got: 0,
                ..
            }
        ),
        "{error}"
    );
}

/// Idle/walk locomotion (M7-30): the walk weight moves linearly at a
/// bounded rate and never pops, the pose at weight 0 is the bind pose,
/// at weight 1 the walk clip, and in between a cross-fade whose frame
/// sits between the two. Looping time is the caller's; the state never
/// touches the world.
#[test]
fn locomotion_blends_idle_and_walk_without_a_pop() {
    // Reuse the swing document: one clip turning the Hip a quarter turn.
    let models = vec![ModelAsset {
        id: Uuid::from_u128(11),
        path: "assets/swing.gltf".into(),
        model: swing_model(1.0),
    }];
    let swing = &models[0].model;
    let clip = &swing.animations[0];
    let nodes = swing.nodes.len(); // Weight: linear, bounded, monotone, clamped at both ends.
    let mut locomotion = Locomotion::idle(0.2);
    assert_eq!(locomotion.walk_weight(), 0.0);
    assert!(!locomotion.is_walking());
    assert_eq!(locomotion.advance(true, 0.0), 0.0, "a zero dt leaves it");
    assert_eq!(locomotion.advance(true, f32::NAN), 0.0);
    assert!(
        (locomotion.advance(true, 0.1) - 0.5).abs() < 1e-6,
        "half the fade"
    );
    assert!(locomotion.advance(true, 0.1) > 0.999, "the full fade");
    assert!(locomotion.is_walking());
    assert_eq!(locomotion.advance(true, 10.0), 1.0, "clamped at walking");
    assert!(
        (locomotion.advance(false, 0.05) - 0.75).abs() < 1e-6,
        "back down"
    );
    assert!((locomotion.advance(false, 0.05) - 0.5).abs() < 1e-6);
    assert!(!locomotion.is_walking(), "the middle reads as idle");
    assert_eq!(locomotion.advance(false, 10.0), 0.0, "clamped at idle");
    // A zero or non-positive fade snaps (infinite rate).
    let mut snap = Locomotion::idle(0.0);
    assert_eq!(snap.advance(true, 0.001), 1.0);
    assert_eq!(Locomotion::idle(f32::NAN).advance(false, 0.001), 0.0);

    // Poses: idle = the bind pose (no idle clip), walk = the clip. The
    // clip loops: `time % duration`, so a time of exactly the duration
    // is the first key â€” sample inside the loop (0.75 s = a 67.5Â° turn).
    let rest_worlds = swing.world.clone();
    let walk_worlds = swing.posed_worlds(&clip.sample(0.75, nodes));
    let at = |weight: f32| {
        let mut locomotion = Locomotion::idle(1.0);
        let _ = locomotion.advance(true, weight);
        locomotion
            .pose(swing, Uuid::from_u128(11), None, clip, 0.75)
            .worlds
    };
    assert_eq!(at(0.0), rest_worlds, "weight 0 is the bind pose");
    assert_eq!(at(1.0), walk_worlds, "weight 1 is the walk clip");
    // Weight 1 at the clip's own duration loops back to its first key.
    let mut walking = Locomotion::idle(1.0);
    let _ = walking.advance(true, 1.0);
    assert_eq!(
        walking
            .pose(swing, Uuid::from_u128(11), None, clip, clip.duration())
            .worlds,
        rest_worlds,
        "the clip loops: its duration is its first key"
    );
    let half = at(0.5);
    // Half the clip's 67.5Â° turn is 33.75Â°: a +X probe reads
    // (cos 33.75Â°, 0, âˆ’sin 33.75Â°) from the Rig's origin.
    let hip = half[2].transform_vector3(Vec3::new(1.0, 0.0, 0.0));
    let angle = 0.5 * 0.75 * std::f32::consts::FRAC_PI_2;
    let expected = Vec3::new(angle.cos(), 0.0, -angle.sin());
    // slerp: half the clip's turn is exactly half the angle (within f32).
    eprintln!(
        "locomotion half hip={hip} expected={expected} half[2]={}",
        half[2]
    );
    assert!((hip - expected).length() < 1e-3, "{hip}");

    // Frames: the half weight's silhouette sits between rest and turned.
    let world = body_with(
        Some(AssetBinding {
            asset_id: Uuid::from_u128(11),
            node: 1,
        }),
        None,
    );
    let frames_for = |weight: f32| {
        let mut locomotion = Locomotion::idle(1.0);
        let _ = locomotion.advance(true, weight);
        let pose = locomotion.pose(&models[0].model, Uuid::from_u128(11), None, clip, 0.75);
        mesh_frames_posed(&world, &models, &view(), 16.0 / 9.0, None, &pose).unwrap()
    };
    let lighting = mesh_lighting(&world, &view(), 16.0 / 9.0).unwrap();
    let width = |frame: &MeshFrame| screen_width(&lighting, frame);
    let (rest, half_frame, turned) = (frames_for(0.0), frames_for(0.5), frames_for(1.0));
    let angle = 0.5 * 0.75 * std::f32::consts::FRAC_PI_2;
    let (w0, w_half, w1) = (width(&rest[0]), width(&half_frame[0]), width(&turned[0]));
    assert!(w1 < w_half && w_half < w0, "{w1} < {w_half} < {w0}");
    // Half the clip's 67.5Â° turn is 33.75Â°: width â‰ˆ w0Â·cos 33.75Â°
    // (perspective keeps it within a few percent).
    assert!((w_half / w0 - angle.cos()).abs() < 0.05, "{w_half}/{w0}");
    // The runtime is untouched: the character's body did not move.
    assert_eq!(world.bodies().count(), 1);
}

/// The skinned swing document of the posed-clip test, with the clip's
/// last key scaled: `turn` = 1.0 the quarter turn, 0.0 identity.
fn swing_model(turn: f32) -> StaticModel {
    let positions: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let normals: [f32; 9] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let uvs: [f32; 6] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let quarter = std::f32::consts::FRAC_1_SQRT_2 * turn;
    let last = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2 * turn);
    let mut bin = Vec::new();
    for v in positions {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in normals {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in uvs {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    bin.extend_from_slice(&[0, 0, 1, 0, 2, 0]);
    bin.extend_from_slice(&[0u8; 12]);
    bin.extend_from_slice(&[0u8; 2]);
    for _ in 0..3 {
        for v in [1.0f32, 0.0, 0.0, 0.0] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let identity: [f32; 16] = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    for v in identity {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in [0.0f32, 1.0] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in [0.0f32, 0.0, 0.0, 1.0, last.x, last.y, last.z, last.w] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    let _ = quarter;
    let document = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [
            { "name": "Rig", "children": [1, 2], "translation": [0.0, 0.5, 0.0] },
            { "name": "Body", "mesh": 0, "skin": 0 },
            { "name": "Hip" }
        ],
        "skins": [{ "name": "Arm", "joints": [2], "inverseBindMatrices": 6 }],
        "animations": [{
            "name": "Swing",
            "samplers": [{ "input": 7, "output": 8, "interpolation": "LINEAR" }],
            "channels": [{ "sampler": 0, "target": { "node": 2, "path": "rotation" } }]
        }],
        "meshes": [{ "primitives": [{
            "mode": 4,
            "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2,
                            "JOINTS_0": 4, "WEIGHTS_0": 5 },
            "indices": 3, "material": 0
        }]}],
        "materials": [
            { "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 1.0] } }
        ],
        "buffers": [{ "uri": "tri.bin", "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 72, "byteLength": 24 },
            { "buffer": 0, "byteOffset": 96, "byteLength": 6 },
            { "buffer": 0, "byteOffset": 102, "byteLength": 12 },
            { "buffer": 0, "byteOffset": 116, "byteLength": 48 },
            { "buffer": 0, "byteOffset": 164, "byteLength": 64 },
            { "buffer": 0, "byteOffset": 228, "byteLength": 8 },
            { "buffer": 0, "byteOffset": 236, "byteLength": 32 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" },
            { "bufferView": 4, "componentType": 5121, "count": 3, "type": "VEC4" },
            { "bufferView": 5, "componentType": 5126, "count": 3, "type": "VEC4" },
            { "bufferView": 6, "componentType": 5126, "count": 1, "type": "MAT4" },
            { "bufferView": 7, "componentType": 5126, "count": 2, "type": "SCALAR" },
            { "bufferView": 8, "componentType": 5126, "count": 2, "type": "VEC4" }
        ]
    });
    load_gltf_with(&serde_json::to_vec(&document).unwrap(), |uri| {
        assert_eq!(uri, "tri.bin");
        Ok::<Vec<u8>, GltfError>(bin.clone())
    })
    .unwrap()
}

#[test]
fn gpu_skinning_emits_static_geometry_and_joint_palette_matching_cpu_skinning() {
    let model = swing_model(1.0);
    let asset_id = Uuid::from_u128(99);
    let clip = &model.animations[0];
    let sampled = clip.sample(0.5, model.nodes.len());
    let worlds = model.posed_worlds(&sampled);
    let pose = MeshPose {
        asset: asset_id,
        worlds,
    };
    let world = body_with(Some(AssetBinding { asset_id, node: 1 }), None);
    let cam_view = view();
    let models = [ModelAsset {
        id: asset_id,
        path: "assets/swing.gltf".into(),
        model,
    }];
    let mut cache = ModelRenderCache::new();
    cache.prewarm(&models);

    let instances = mesh_instances_posed(
        &mut cache,
        &world,
        &models,
        &cam_view,
        16.0 / 9.0,
        None,
        &pose,
    )
    .unwrap();
    assert_eq!(instances.len(), 1);
    let inst = &instances[0];
    assert!(
        !inst.dynamic_geometry,
        "skinned mesh must reuse static GPU VBO"
    );
    assert!(inst.skin_vertices.is_some());
    let palette = inst.skin_matrices.as_ref().unwrap();
    let frames = mesh_frames_posed(&world, &models, &cam_view, 16.0 / 9.0, None, &pose).unwrap();
    let gpu_model = Mat4::from_cols_array_2d(&inst.model_matrix);
    let skin_verts = inst.skin_vertices.as_ref().unwrap();
    for (idx, vert) in inst.mesh.vertices.iter().enumerate() {
        let sv = skin_verts[idx];
        let mut sm = Mat4::ZERO;
        for s in 0..4 {
            sm += Mat4::from_cols_array_2d(&palette[sv.joints[s] as usize]) * sv.weights[s];
        }
        let gpu_world =
            gpu_model.transform_point3(sm.transform_point3(Vec3::from_array(vert.world)));
        let cpu_world = Vec3::from_array(frames[0].mesh.vertices[idx].world);
        assert!(
            (gpu_world - cpu_world).length() < 1e-4,
            "GPU skinned position {gpu_world:?} must match CPU {cpu_world:?}"
        );
    }
}

#[test]
fn body_rotation_and_scale_apply_to_mesh_instances() {
    let mut cache = ModelRenderCache::new();
    let asset_id = Uuid::from_u128(55);
    let model = ModelAsset {
        id: asset_id,
        path: "assets/triangle.gltf".into(),
        model: model(),
    };
    let cam_view = CameraView3D {
        camera: Camera3D::DEFAULT,
        pose: CameraPose3D::new(
            Vec3::new(0.0, 2.0, 8.0),
            Vec3::new(0.0, -0.2, -1.0),
            Vec3::Y,
        )
        .unwrap(),
    };
    let rot = crate::Quat::from_rotation_x(20.0_f32.to_radians());
    let body = Body3D::static_box([0.0, 1.0, 0.0], [1.0, 0.5, 1.0])
        .with_rotation(rot)
        .with_scale([2.0, 1.0, 3.0])
        .with_asset(Some(AssetBinding { asset_id, node: 0 }));
    let mut world = World3D::new();
    world.insert(Uuid::from_u128(1), body).unwrap();
    let instances =
        mesh_instances_turned(&mut cache, &world, &[model], &cam_view, 16.0 / 9.0, None).unwrap();
    assert_eq!(instances.len(), 1);
    let m = Mat4::from_cols_array_2d(&instances[0].model_matrix);
    // The local Y axis of an X-rotated mesh tilts toward Z.
    let y_world = m.transform_vector3(Vec3::Y);
    assert!(y_world.z.abs() > 0.25, "rotated Y axis={y_world:?}");
    let x_world = m.transform_vector3(Vec3::X);
    let z_world = m.transform_vector3(Vec3::Z);
    assert!(
        x_world.length() < z_world.length(),
        "scale [2,1,3] must stretch Z more than X: x={}, z={}",
        x_world.length(),
        z_world.length()
    );
}

#[test]
fn polygon3d_ground_bodies_and_testbot_rest_flush_on_y0() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("samples")
        .join("polygon3d-project");
    let project = luxury_scene::load_project(&root).expect("load polygon3d-project");
    let scene3d = project.scene.scene3d.as_ref().expect("scene3d");
    let mut world = World3D::from_scene(scene3d).expect("world3d");
    for _ in 0..30 {
        world
            .step(std::time::Duration::from_millis(10), Move3D::default())
            .unwrap();
    }
    let mut cache = ModelRenderCache::new();
    let cam = world.camera_view().expect("camera");
    let instances =
        mesh_instances_turned(&mut cache, &world, &project.models, &cam, 16.0 / 9.0, None)
            .expect("instances");
    let bot_id = scene3d.character;
    let bot_body = world.body(bot_id).unwrap();
    let bot_model = project
        .models
        .iter()
        .find(|m| m.id == bot_body.asset.unwrap().asset_id)
        .unwrap();
    let [bmin, bmax] = cache
        .cached_bounds(bot_model.id, &bot_model.model, bot_body.asset.unwrap().node)
        .unwrap();
    let fit = pose::fit_body_transform(bmin, bmax, &bot_body);
    let bot_min_y = fit.transform_point3(Vec3::new(0.0, bmin.y, 0.0)).y;
    let bot_max_y = fit.transform_point3(Vec3::new(0.0, bmax.y, 0.0)).y;
    assert!(
        bot_min_y.abs() <= 0.002,
        "TestBot mesh boots must sit flush on y=0 floor (got min_y={bot_min_y}, max_y={bot_max_y}, inst_count={})",
        instances.len()
    );
}

#[test]
fn testbot_static_idle_and_blend_keep_legs_separated_and_grounded() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("samples")
        .join("polygon3d-project");
    let project = luxury_scene::load_project(&root).expect("load polygon3d-project");
    let scene3d = project.scene.scene3d.as_ref().expect("scene3d");
    let mut world = World3D::from_scene(scene3d).expect("world3d");
    for _ in 0..30 {
        world
            .step(std::time::Duration::from_millis(10), Move3D::default())
            .unwrap();
    }
    let bot_id = scene3d.character;
    let bot_body = world.body(bot_id).unwrap();
    let bot_asset_id = bot_body.asset.unwrap().asset_id;
    let bot_model = project
        .models
        .iter()
        .find(|m| m.id == bot_asset_id)
        .unwrap();
    let walk = &bot_model.model.animations[0];

    let cam = world.camera_view().expect("camera");
    let mut cache = ModelRenderCache::new();

    // 1. Static idle pose (`walk_weight = 0.0`) sampled mid-walk must match identity skinning.
    let idle_loco = Locomotion::idle(0.15);
    let idle_pose = idle_loco.pose(&bot_model.model, bot_asset_id, None, walk, 0.35);
    let idle_instances = mesh_instances_posed(
        &mut cache,
        &world,
        &project.models,
        &cam,
        16.0 / 9.0,
        None,
        &idle_pose,
    )
    .unwrap();
    let bot_inst = idle_instances
        .iter()
        .find(|inst| inst.skin_vertices.is_some())
        .expect("TestBot skinned instance");
    let palette = bot_inst.skin_matrices.as_ref().unwrap();
    for joint in 0..6 {
        let m = Mat4::from_cols_array_2d(&palette[joint]);
        for c in 0..4 {
            assert!(
                (m.col(c) - Mat4::IDENTITY.col(c)).length() < 1e-4,
                "static idle joint {joint} matrix drifted from identity: {m:?}"
            );
        }
    }
    let gpu_model = Mat4::from_cols_array_2d(&bot_inst.model_matrix);
    let skin_verts = bot_inst.skin_vertices.as_ref().unwrap();
    let mut leg_l_max_x = f32::NEG_INFINITY;
    let mut leg_r_min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    for (vert, sv) in bot_inst.mesh.vertices.iter().zip(skin_verts.iter()) {
        let sm = Mat4::from_cols_array_2d(&palette[sv.joints[0] as usize]);
        let w = gpu_model.transform_point3(sm.transform_point3(Vec3::from_array(vert.world)));
        min_y = min_y.min(w.y);
        if sv.joints[0] == 2 {
            leg_l_max_x = leg_l_max_x.max(w.x);
        } else if sv.joints[0] == 3 {
            leg_r_min_x = leg_r_min_x.min(w.x);
        }
    }
    assert!(
        min_y.abs() <= 0.002,
        "TestBot static idle boots must rest on y=0: min_y={min_y}"
    );
    assert!(
        leg_l_max_x < -0.02 && leg_r_min_x > 0.02,
        "Static idle legs must stay separated on -X/+X (not fused): leg_l_max_x={leg_l_max_x}, leg_r_min_x={leg_r_min_x}"
    );

    // 2. Half-fade (`walk_weight = 0.5`) must keep leg pivots separated across torso centerline.
    let mut blend_loco = Locomotion::idle(1.0);
    blend_loco.advance(true, 0.5);
    let blend_pose = blend_loco.pose(&bot_model.model, bot_asset_id, None, walk, 0.2);
    let blend_instances = mesh_instances_posed(
        &mut cache,
        &world,
        &project.models,
        &cam,
        16.0 / 9.0,
        None,
        &blend_pose,
    )
    .unwrap();
    let blend_bot = blend_instances
        .iter()
        .find(|inst| inst.skin_vertices.is_some())
        .unwrap();
    let b_palette = blend_bot.skin_matrices.as_ref().unwrap();
    let b_model = Mat4::from_cols_array_2d(&blend_bot.model_matrix);
    let b_sv = blend_bot.skin_vertices.as_ref().unwrap();
    let mut b_leg_l_max_x = f32::NEG_INFINITY;
    let mut b_leg_r_min_x = f32::INFINITY;
    for (vert, sv) in blend_bot.mesh.vertices.iter().zip(b_sv.iter()) {
        let sm = Mat4::from_cols_array_2d(&b_palette[sv.joints[0] as usize]);
        let w = b_model.transform_point3(sm.transform_point3(Vec3::from_array(vert.world)));
        if sv.joints[0] == 2 {
            b_leg_l_max_x = b_leg_l_max_x.max(w.x);
        } else if sv.joints[0] == 3 {
            b_leg_r_min_x = b_leg_r_min_x.min(w.x);
        }
    }
    assert!(
        b_leg_l_max_x < -0.02 && b_leg_r_min_x > 0.02,
        "Blended legs must stay separated on -X/+X: b_leg_l_max_x={b_leg_l_max_x}, b_leg_r_min_x={b_leg_r_min_x}"
    );
}
