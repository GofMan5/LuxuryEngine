//! A synthetic glTF built byte by byte in the test: a two-node hierarchy with
//! one triangle mesh, a base-color texture and a scaled, rotated parent. No
//! fixture files — the document and its `.bin` are written to a temp dir so
//! the loader's path resolution is exercised too.
use super::*;
use std::{fs, path::PathBuf, sync::atomic::AtomicU64};

fn temp_dir(tag: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!(
        "luxury-gltf-{tag}-{}-{unique}",
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct Fixture {
    dir: PathBuf,
    json: Vec<u8>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// A unit right-triangle in the XY plane facing +Z, UVs in the unit square,
/// indexed. Layout (little endian, tightly packed, 4-byte aligned):
/// positions 3×3 f32 · normals 3×3 f32 · uvs 3×2 f32 · indices 3×u16 + pad.
fn triangle_buffer() -> Vec<u8> {
    let mut bytes = Vec::new();
    let push_f32 = |v: f32, out: &mut Vec<u8>| out.extend_from_slice(&v.to_le_bytes());
    for v in [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        push_f32(v, &mut bytes);
    }
    for v in [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0] {
        push_f32(v, &mut bytes);
    }
    for v in [0.0, 0.0, 1.0, 0.0, 0.0, 1.0] {
        push_f32(v, &mut bytes);
    }
    let indices_at = bytes.len();
    for i in [0u16, 1, 2] {
        bytes.extend_from_slice(&i.to_le_bytes());
    }
    assert_eq!(indices_at, 96);
    bytes
}

fn document(builder: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let mut json = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [
            {
                "name": "Triangle",
                "mesh": 0,
                "translation": [1.0, 2.0, 3.0],
                "rotation": [0.0, 0.0, 2.3367915e-7, 1.0],
                "scale": [2.0, 2.0, 2.0]
            }
        ],
        "meshes": [{
            "name": "Tri",
            "primitives": [{
                "mode": 4,
                "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
                "indices": 3,
                "material": 0
            }]
        }],
        "materials": [{
            "pbrMetallicRoughness": {
                "baseColorTexture": { "index": 0 },
                "baseColorFactor": [1.0, 0.5, 0.25, 1.0]
            }
        }],
        "textures": [{ "source": 0 }],
        "images": [{ "uri": "color.png" }],
        "buffers": [{ "uri": "tri.bin", "byteLength": 102 }],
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
    builder(&mut json);
    serde_json::to_vec(&json).unwrap()
}

/// A 2×1 opaque PNG produced with the same encoder the scene crate's tests
/// use, so no fixture binary is checked in.
fn one_pixel_png() -> Vec<u8> {
    use image::ImageEncoder;
    let pixels = image::RgbaImage::from_pixel(2, 1, image::Rgba([200, 100, 50, 255]));
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(pixels.as_raw(), 2, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    out
}

fn fixture() -> Fixture {
    let dir = temp_dir("ok");
    fs::write(dir.join("tri.bin"), triangle_buffer()).unwrap();
    fs::write(dir.join("color.png"), one_pixel_png()).unwrap();
    let json = document(|_| {});
    Fixture { dir, json }
}

#[test]
fn loads_a_static_triangle_with_its_hierarchy_and_texture() {
    let fx = fixture();
    let model = load_gltf(&fx.json, &fx.dir).unwrap();
    assert_eq!(model.roots, vec![0]);
    assert_eq!(model.nodes.len(), 1);
    assert_eq!(model.nodes[0].name.as_deref(), Some("Triangle"));
    let primitive = &model.meshes[0].primitives[0];
    assert_eq!(primitive.positions[0], Vec3::ZERO);
    assert_eq!(primitive.positions[1], Vec3::X);
    assert_eq!(primitive.positions[2], Vec3::Y);
    assert_eq!(primitive.normals[0], Vec3::Z, "normals point +Z");
    assert_eq!(primitive.uvs, vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
    assert_eq!(primitive.indices, vec![0, 1, 2]);
    assert_eq!(primitive.base_color, Some(0));
    assert_eq!(primitive.base_color_factor, [1.0, 0.5, 0.25, 1.0]);
    assert_eq!(model.images[0].width, 2);
    assert_eq!(model.images[0].height, 1);
    assert_eq!(&model.images[0].rgba[..4], &[200, 100, 50, 255]);

    // World transform: translation (1,2,3), scale 2, the authored rotation
    // is ~identity (w=1, tiny z), so the vertex at (1,0,0) lands at (3,2,3).
    let world = model.world[0];
    let mapped = world.transform_point3(Vec3::X);
    assert!(
        (mapped - Vec3::new(3.0, 2.0, 3.0)).length() < 1e-5,
        "{mapped:?}"
    );
    let origin = world.transform_point3(Vec3::ZERO);
    assert!(
        (origin - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-6,
        "{origin:?}"
    );
}

/// A model with several parts keeps every one: one mesh with two primitives
/// (a textured one and an untextured one with its own base colour) and a
/// second mesh on a second node. Nothing is merged or dropped — a host
/// draws each primitive as its own batch.
#[test]
fn several_primitives_and_nodes_are_all_kept_in_document_order() {
    let fx = fixture();
    let json = document(|j| {
        // Primitive 1 of mesh 0: same triangle, material 1 (no texture).
        j["meshes"][0]["primitives"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "mode": 4,
                "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
                "indices": 3,
                "material": 1
            }));
        j["materials"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "name": "Plain",
                "pbrMetallicRoughness": { "baseColorFactor": [0.25, 0.5, 1.0, 1.0] }
            }));
        // Mesh 1 with one primitive, on node 1, a child of node 0.
        j["meshes"].as_array_mut().unwrap().push(serde_json::json!({
            "name": "Second",
            "primitives": [{
                "mode": 4,
                "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
                "indices": 3,
                "material": 0
            }]
        }));
        j["nodes"].as_array_mut().unwrap().push(serde_json::json!({
            "name": "SecondPart",
            "mesh": 1,
            "translation": [0.0, 0.0, -1.0]
        }));
        j["nodes"][0]["children"] = serde_json::json!([1]);
    });
    let model = load_gltf(&json, &fx.dir).unwrap();

    assert_eq!(model.meshes.len(), 2);
    assert_eq!(model.meshes[0].primitives.len(), 2, "both primitives kept");
    let first = &model.meshes[0].primitives[0];
    let second = &model.meshes[0].primitives[1];
    assert_eq!(first.base_color, Some(0), "document order: textured first");
    assert_eq!(second.base_color, None, "the untextured one has no image");
    assert_eq!(second.base_color_factor, [0.25, 0.5, 1.0, 1.0]);
    // The same geometry was referenced, not re-decoded into something else.
    assert_eq!(second.positions, first.positions);
    assert_eq!(second.indices, vec![0, 1, 2]);
    assert_eq!(model.meshes[1].name.as_deref(), Some("Second"));
    assert_eq!(model.meshes[1].primitives.len(), 1);

    assert_eq!(model.nodes.len(), 2);
    assert_eq!(model.nodes[0].children, vec![1]);
    assert_eq!(model.nodes[1].mesh, Some(1));
    assert_eq!(model.nodes[1].name.as_deref(), Some("SecondPart"));
    // The child's world transform: parent (T 1,2,3 · S 2) · child (T 0,0,-1).
    let child = model.world[1].transform_point3(Vec3::ZERO);
    assert!(
        (child - Vec3::new(1.0, 2.0, 1.0)).length() < 1e-5,
        "{child:?}"
    );
    // Only material 0's image is decoded: once.
    assert_eq!(model.images.len(), 1);
}

/// A parent with an explicit column-major `matrix` and a child with TRS:
/// the child's world transform is parent · child.
#[test]
fn hierarchy_multiplies_parent_matrix_by_child_trs() {
    let fx = fixture();
    // Column-major: -90° about Y (x -> +z), then translation (10, 0, 0).
    let matrix = [
        0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 1.0,
    ];
    let json = document(|json| {
        json["scene"] = serde_json::json!(0);
        json["scenes"] = serde_json::json!([{ "nodes": [1] }]);
        json["nodes"] = serde_json::json!([
            { "name": "Child", "mesh": 0, "translation": [1.0, 0.0, 0.0] },
            { "name": "Parent", "matrix": matrix, "children": [0] }
        ]);
    });
    fs::write(fx.dir.join("tri.bin"), triangle_buffer()).unwrap();
    let model = load_gltf(&json, &fx.dir).unwrap();
    assert_eq!(model.roots, vec![1]);
    assert_eq!(model.nodes[1].children, vec![0]);
    // Child's local (1,0,0) is rotated by the parent's -90° about Y to
    // (0,0,1), then translated to (10,0,1).
    let origin = model.world[0].transform_point3(Vec3::ZERO);
    assert!(
        (origin - Vec3::new(10.0, 0.0, 1.0)).length() < 1e-5,
        "{origin:?}"
    );
    // Sanity on the parent itself.
    let parent_origin = model.world[1].transform_point3(Vec3::ZERO);
    assert!((parent_origin - Vec3::new(10.0, 0.0, 0.0)).length() < 1e-6);
}

/// Every field outside the subset is refused by name, never dropped.
#[test]
fn unsupported_features_are_diagnosed_by_name() {
    type Mutation = Box<dyn Fn(&mut serde_json::Value)>;
    let cases: Vec<(&str, Mutation, &str)> = vec![
        (
            "version",
            Box::new(|j| j["asset"]["version"] = serde_json::json!("1.0")),
            "asset.version",
        ),
        (
            "unknown interpolation",
            Box::new(|j| {
                j["animations"] = serde_json::json!([{
                    "samplers": [{ "input": 0, "output": 0, "interpolation": "CATMULLROM" }],
                    "channels": [{ "sampler": 0, "target": { "node": 0, "path": "scale" } }]
                }]);
            }),
            "animations[].samplers[].interpolation",
        ),
        (
            "cameras",
            Box::new(|j| j["cameras"] = serde_json::json!([{}])),
            "cameras",
        ),
        (
            "draco",
            Box::new(|j| j["extensionsUsed"] = serde_json::json!(["KHR_draco_mesh_compression"])),
            "KHR_draco_mesh_compression",
        ),
        (
            "required",
            Box::new(|j| j["extensionsRequired"] = serde_json::json!(["KHR_texture_transform"])),
            "KHR_texture_transform",
        ),
        (
            "mode",
            Box::new(|j| j["meshes"][0]["primitives"][0]["mode"] = serde_json::json!(6)),
            "mode",
        ),
        (
            "morph",
            Box::new(|j| j["meshes"][0]["primitives"][0]["targets"] = serde_json::json!([{}])),
            "morph targets",
        ),
        (
            "extra attribute",
            Box::new(|j| {
                j["meshes"][0]["primitives"][0]["attributes"]["COLOR_0"] = serde_json::json!(0)
            }),
            "attributes",
        ),
        (
            "sparse",
            Box::new(|j| j["accessors"][0]["sparse"] = serde_json::json!({})),
            "sparse",
        ),
        // Legal glTF that the subset does not import (it needs instancing).
        (
            "shared node",
            Box::new(|j| {
                j["scenes"] = serde_json::json!([{ "nodes": [0, 0] }]);
            }),
            "shared",
        ),
        (
            "data uri",
            Box::new(|j| {
                j["buffers"][0]["uri"] =
                    serde_json::json!("data:application/octet-stream;base64,AAAA")
            }),
            "data:",
        ),
        (
            "glb",
            Box::new(|j| j["buffers"][0]["uri"] = serde_json::Value::Null),
            "GLB",
        ),
    ];
    for (name, mutate, expected) in cases {
        let fx = fixture();
        let json = document(|j| mutate(j));
        let error = load_gltf(&json, &fx.dir).unwrap_err();
        assert!(
            matches!(error, GltfError::Unsupported(what) if what.contains(expected)),
            "{name}: {error}"
        );
    }
}

/// Broken structure is `Malformed`, with the offending field named.
#[test]
fn broken_structure_is_malformed_not_a_panic() {
    type Mutation = Box<dyn Fn(&mut serde_json::Value)>;
    let cases: Vec<(&str, Mutation, &str)> = vec![
        (
            "index range",
            Box::new(|j| j["bufferViews"][0]["byteLength"] = serde_json::json!(1000)),
            "bufferViews",
        ),
        (
            "index out of range",
            Box::new(|j| j["accessors"][3]["count"] = serde_json::json!(50)),
            "indices accessor",
        ),
        (
            "index out of range",
            Box::new(|j| j["meshes"][0]["primitives"][0]["indices"] = serde_json::json!(0)),
            "SCALAR",
        ),
        (
            "bad mesh ref",
            Box::new(|j| j["nodes"][0]["mesh"] = serde_json::json!(7)),
            "mesh",
        ),
        (
            "bad child",
            Box::new(|j| j["nodes"][0]["children"] = serde_json::json!([9])),
            "children",
        ),
        (
            "cycle",
            Box::new(|j| {
                j["nodes"][0]["children"] = serde_json::json!([0]);
            }),
            "cycle",
        ),
        (
            "bad scene",
            Box::new(|j| j["scene"] = serde_json::json!(5)),
            "scene",
        ),
        // Skins are imported (M7-28); a skin that names nothing, or a node
        // naming a skin the document lacks, is broken structure.
        (
            "skin without joints",
            Box::new(|j| j["skins"] = serde_json::json!([{}])),
            "skins[].joints is empty",
        ),
        (
            "skin index out of range",
            Box::new(|j| j["nodes"][0]["skin"] = serde_json::json!(0)),
            "nodes[].skin out of range",
        ),
        (
            "channel sampler out of range",
            Box::new(|j| {
                j["animations"] = serde_json::json!([{
                    "channels": [{ "sampler": 0, "target": { "node": 0, "path": "scale" } }],
                    "samplers": []
                }]);
            }),
            "channels[].sampler out of range",
        ),
    ];
    for (name, mutate, expected) in cases {
        let fx = fixture();
        let json = document(|j| mutate(j));
        let error = load_gltf(&json, &fx.dir).unwrap_err();
        let text = error.to_string();
        assert!(text.starts_with("GLTF_MALFORMED"), "{name}: {text}");
        assert!(text.contains(expected), "{name}: {text}");
    }
}

#[test]
fn missing_files_and_bad_json_are_reported_with_context() {
    let fx = fixture();
    let error = load_gltf(b"{ not json", &fx.dir).unwrap_err();
    assert!(matches!(error, GltfError::Json(_)), "{error}");
    let error = load_gltf(&fx.json, &fx.dir.join("nowhere")).unwrap_err();
    assert!(
        matches!(error, GltfError::Io(ref what) if what.contains("tri.bin")),
        "{error}"
    );
    fs::write(fx.dir.join("tri.bin"), [0u8; 4]).unwrap();
    let error = load_gltf(&fx.json, &fx.dir).unwrap_err();
    assert_eq!(
        error,
        GltfError::Malformed("buffers[].byteLength exceeds the file")
    );
    // A buffer long enough for the declaration but with a view past its end
    // is caught by the view bound instead.
    fs::write(fx.dir.join("tri.bin"), triangle_buffer()).unwrap();
    let json = document(|j| {
        j["bufferViews"][1]["byteOffset"] = serde_json::json!(100);
    });
    let error = load_gltf(&json, &fx.dir).unwrap_err();
    assert_eq!(
        error,
        GltfError::Malformed("bufferViews[] lies outside its buffer")
    );
    // JSON cannot carry NaN: an out-of-range number is a parse error, so no
    // non-finite transform can reach the node builder through this path.
    let json = document(|j| {
        j["nodes"][0]["translation"] = serde_json::json!([1e39, 0.0, 0.0]);
    });
    let error = load_gltf(&json, &fx.dir).unwrap_err();
    assert!(matches!(error, GltfError::Json(_)), "{error}");
    fs::write(fx.dir.join("tri.bin"), triangle_buffer()).unwrap();
    fs::write(fx.dir.join("color.png"), b"not a png").unwrap();
    let error = load_gltf(&fx.json, &fx.dir).unwrap_err();
    assert_eq!(error, GltfError::Malformed("images[] is not a valid PNG"));
    assert!(std::error::Error::source(&error).is_none());
}

/// A document without indices (non-indexed triangles) is accepted; one
/// whose index count is not a multiple of three is not.
#[test]
fn non_indexed_primitives_and_triangle_multiple() {
    let fx = fixture();
    let json = document(|j| {
        j["meshes"][0]["primitives"][0]["indices"] = serde_json::Value::Null;
    });
    let model = load_gltf(&json, &fx.dir).unwrap();
    assert_eq!(model.meshes[0].primitives[0].indices, vec![0, 1, 2]);
    let json = document(|j| {
        j["accessors"][3]["count"] = serde_json::json!(2);
    });
    let error = load_gltf(&json, &fx.dir).unwrap_err();
    assert_eq!(
        error,
        GltfError::Malformed("primitive indices are not a triangle list")
    );
}

/// Limits are enforced before allocation grows without bound.
#[test]
fn size_limits_are_enforced() {
    let fx = fixture();
    let error = load_gltf(&vec![b' '; MAX_JSON_BYTES + 1], &fx.dir).unwrap_err();
    assert_eq!(error, GltfError::TooLarge("JSON document"));
    let json = document(|j| {
        j["accessors"][0]["count"] = serde_json::json!(MAX_VERTICES + 1);
    });
    let error = load_gltf(&json, &fx.dir).unwrap_err();
    assert!(
        matches!(error, GltfError::TooLarge(_) | GltfError::Malformed(_)),
        "{error}"
    );
    let json = document(|j| {
        j["buffers"][0]["byteLength"] = serde_json::json!(MAX_BUFFER_BYTES + 1);
    });
    let error = load_gltf(&json, &fx.dir).unwrap_err();
    assert_eq!(error, GltfError::TooLarge("buffers[].byteLength"));
}

/// A skinned mesh is imported with its bind pose (M7-28): joint indices and
/// weights per vertex, the skin's joints and inverse bind matrices, and
/// the node→skin link — with the data limits diagnosed by name.
#[test]
fn a_skin_is_imported_with_its_bind_pose_and_limits() {
    /// Triangle data (102 bytes) + joints 3×u8×4 + weights 3×f32×4 + two
    /// inverse bind matrices, each a 4×4 f32 column-major.
    fn skinned_buffer(
        joints: [[u8; 4]; 3],
        weights: [[f32; 4]; 3],
        ibm: [[f32; 16]; 2],
    ) -> Vec<u8> {
        let mut bytes = triangle_buffer();
        bytes.truncate(102);
        for joint in joints {
            bytes.extend_from_slice(&joint);
        }
        // Pad to the next 4-byte boundary (114 → 116): the weights are f32.
        bytes.extend_from_slice(&[0; 2]);
        for weight in weights {
            for w in weight {
                bytes.extend_from_slice(&w.to_le_bytes());
            }
        }
        for matrix in ibm {
            for v in matrix {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        bytes
    }
    fn skinned_document(buffer_len: usize) -> serde_json::Value {
        serde_json::json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [
                { "name": "Body", "mesh": 0, "skin": 0, "children": [1, 2] },
                { "name": "Hip", "translation": [0.0, 2.0, 0.0] },
                { "name": "Tip" }
            ],
            "skins": [{
                "name": "Arm",
                "joints": [1, 2],
                "skeleton": 1,
                "inverseBindMatrices": 6
            }],
            "meshes": [{
                "primitives": [{
                    "mode": 4,
                    "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2,
                                    "JOINTS_0": 4, "WEIGHTS_0": 5 },
                    "indices": 3,
                    "material": 0
                }]
            }],
            "materials": [{ "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 1.0] } }],
            "buffers": [{ "uri": "tri.bin", "byteLength": buffer_len }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 36, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 72, "byteLength": 24 },
                { "buffer": 0, "byteOffset": 96, "byteLength": 6 },
                { "buffer": 0, "byteOffset": 102, "byteLength": 12 },
                { "buffer": 0, "byteOffset": 116, "byteLength": 48 },
                { "buffer": 0, "byteOffset": 164, "byteLength": 128 }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
                { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" },
                { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" },
                { "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" },
                { "bufferView": 4, "componentType": 5121, "count": 3, "type": "VEC4" },
                { "bufferView": 5, "componentType": 5126, "count": 3, "type": "VEC4" },
                { "bufferView": 6, "componentType": 5126, "count": 2, "type": "MAT4" }
            ]
        })
    }
    let identity = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    // The inverse of a (0, 2, 0) translation is (0, −2, 0).
    let inverse_hip = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -2.0, 0.0, 1.0,
    ];
    let load = |joints, weights, ibm, edit: &dyn Fn(&mut serde_json::Value)| {
        let dir = temp_dir("skin");
        let bytes = skinned_buffer(joints, weights, ibm);
        fs::write(dir.join("tri.bin"), &bytes).unwrap();
        fs::write(dir.join("color.png"), one_pixel_png()).unwrap();
        let mut json = skinned_document(bytes.len());
        edit(&mut json);
        let result = load_gltf(&serde_json::to_vec(&json).unwrap(), &dir);
        let _ = fs::remove_dir_all(&dir);
        result
    };
    // Joint indices are into the skin's joints array (0 = Hip, 1 = Tip).
    let ok_joints = [[1, 0, 0, 0], [0, 1, 0, 0], [1, 0, 0, 0]];
    let ok_weights = [
        [1.0, 0.0, 0.0, 0.0],
        [0.75, 0.25, 0.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
    ];

    // Imported: per-vertex joints and weights, the skin, the node link.
    let model = load(ok_joints, ok_weights, [identity, inverse_hip], &|_| {})
        .unwrap_or_else(|e| panic!("the valid skinned document: {e}"));
    assert_eq!(model.skins.len(), 1);
    let skin = &model.skins[0];
    assert_eq!(skin.name.as_deref(), Some("Arm"));
    assert_eq!(skin.joints, vec![1, 2]);
    assert_eq!(skin.inverse_bind.len(), 2);
    assert_eq!(skin.inverse_bind[0], Mat4::IDENTITY);
    let hip = skin.inverse_bind[1].transform_point3(Vec3::new(0.0, 2.0, 0.0));
    assert!(
        (hip - Vec3::ZERO).length() < 1e-6,
        "inverse of the hip: {hip}"
    );
    assert_eq!(
        skin.inverse_bind[1],
        Mat4::from_translation(Vec3::new(0.0, -2.0, 0.0))
    );
    assert_eq!(model.node_skins, vec![Some(0), None, None]);
    let primitive = &model.meshes[0].primitives[0];
    let weights = primitive.skin.as_ref().expect("skinned");
    assert_eq!(
        weights.joints,
        vec![[1, 0, 0, 0], [0, 1, 0, 0], [1, 0, 0, 0]]
    );
    assert_eq!(
        weights.weights,
        vec![
            [1.0, 0.0, 0.0, 0.0],
            [0.75, 0.25, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0]
        ]
    );
    // The joints are ordinary hierarchy nodes with resolved world transforms.
    assert_eq!(model.nodes[1].name.as_deref(), Some("Hip"));
    assert_eq!(
        model.world[1],
        Mat4::from_translation(Vec3::new(0.0, 2.0, 0.0))
    );

    // Without inverse bind matrices glTF specifies identity.
    let model = load(ok_joints, ok_weights, [identity, identity], &|j| {
        j["skins"][0]
            .as_object_mut()
            .unwrap()
            .remove("inverseBindMatrices");
    })
    .unwrap();
    assert_eq!(model.skins[0].inverse_bind, vec![Mat4::IDENTITY; 2]);

    // A rigid primitive stays unskinned (None) and an explicit joint index
    // beyond the palette, a weight sum off one, or a joint that is not a
    // node is refused by name.
    assert!(fixture_model().meshes[0].primitives[0].skin.is_none());
    type Edit = Box<dyn Fn(&mut serde_json::Value)>;
    type Joints = [[u8; 4]; 3];
    type Weights = [[f32; 4]; 3];
    type Ibm = [[f32; 16]; 2];
    let cases: Vec<(&str, Joints, Weights, Ibm, Edit, &str)> = vec![
        (
            "joint index out of range",
            [[200, 0, 0, 0], [0, 1, 0, 0], [1, 0, 0, 0]],
            ok_weights,
            [identity, inverse_hip],
            Box::new(|_: &mut serde_json::Value| {}),
            "JOINTS_0 index out of range",
        ),
        (
            "weights do not sum to one",
            ok_joints,
            [
                [0.5, 0.0, 0.0, 0.0],
                [0.75, 0.25, 0.0, 0.0],
                [1.0, 0.0, 0.0, 0.0],
            ],
            [identity, inverse_hip],
            Box::new(|_: &mut serde_json::Value| {}),
            "WEIGHTS_0 do not sum to one",
        ),
        (
            "joints out of range",
            ok_joints,
            ok_weights,
            [identity, inverse_hip],
            Box::new(|j: &mut serde_json::Value| {
                j["skins"][0]["joints"] = serde_json::json!([1, 9])
            }),
            "skins[].joints out of range",
        ),
        (
            "joint count mismatch",
            ok_joints,
            ok_weights,
            [identity, inverse_hip],
            Box::new(|j: &mut serde_json::Value| j["accessors"][6]["count"] = serde_json::json!(1)),
            "inverseBindMatrices count differs",
        ),
        (
            "weights without joints",
            ok_joints,
            ok_weights,
            [identity, inverse_hip],
            Box::new(|j: &mut serde_json::Value| {
                j["meshes"][0]["primitives"][0]["attributes"]
                    .as_object_mut()
                    .unwrap()
                    .remove("JOINTS_0");
            }),
            "JOINTS_0 and WEIGHTS_0 come together",
        ),
        (
            "skin data on a rigid mesh",
            ok_joints,
            ok_weights,
            [identity, inverse_hip],
            Box::new(|j: &mut serde_json::Value| {
                j["nodes"][0].as_object_mut().unwrap().remove("skin");
            }),
            "must come together on the node's mesh",
        ),
    ];
    for (name, joints, weights, ibm, edit, expected) in cases {
        let error = load(joints, weights, ibm, &edit)
            .err()
            .unwrap_or_else(|| panic!("{name}: the broken document was accepted"));
        assert!(
            matches!(error, GltfError::Malformed(what) if what.contains(expected)),
            "{name}: {error}"
        );
    }
    // More joints than the palette budget is unsupported, by name.
    let dir = temp_dir("skin-large");
    let bytes = skinned_buffer(ok_joints, ok_weights, [identity; 2]);
    fs::write(dir.join("tri.bin"), &bytes).unwrap();
    fs::write(dir.join("color.png"), one_pixel_png()).unwrap();
    let mut json = skinned_document(bytes.len());
    json["skins"][0]["joints"] = serde_json::json!((0..65).collect::<Vec<u32>>());
    json["skins"][0]
        .as_object_mut()
        .unwrap()
        .remove("inverseBindMatrices");
    let error = load_gltf(&serde_json::to_vec(&json).unwrap(), &dir).unwrap_err();
    let _ = fs::remove_dir_all(&dir);
    assert!(
        matches!(error, GltfError::Unsupported(what) if what.contains("more than 64 joints")),
        "{error}"
    );
}

fn fixture_model() -> StaticModel {
    let fx = fixture();
    load_gltf(&fx.json, &fx.dir).unwrap()
}

/// A clip is imported and sampled (M7-29): key times and values by channel,
/// LINEAR interpolation for translation/scale, shortest-arc interpolation
/// for rotation, clamping outside the keys, a pose that moves a node's
/// subtree — and broken samplers refused by name.
#[test]
fn a_clip_is_imported_sampled_and_applied_as_a_pose() {
    // Key data: times [0, 1, 2]; translation (0,0,0) → (2,0,0) → (2,0,0);
    // rotation identity → quarter turn about +Y → quarter turn; scale
    // 1 → 1 → 3 on the Tip node.
    let times: [f32; 3] = [0.0, 1.0, 2.0];
    let translations: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 0.0, 0.0]];
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let rotations: [[f32; 4]; 3] = [
        [0.0, 0.0, 0.0, 1.0],
        [0.0, half, 0.0, half],
        [0.0, half, 0.0, half],
    ];
    let scales: [[f32; 3]; 3] = [[1.0, 1.0, 1.0], [1.0, 1.0, 1.0], [3.0, 3.0, 3.0]];
    let mut bin = triangle_buffer();
    bin.truncate(102);
    // Pad to the next 4-byte boundary (102 → 104): key times are f32.
    bin.extend_from_slice(&[0; 2]);
    for v in times {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for t in translations {
        for v in t {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    for r in rotations {
        for v in r {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    for s in scales {
        for v in s {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let document = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [
            { "name": "Body", "mesh": 0 },
            { "name": "Arm", "children": [2] },
            { "name": "Tip" }
        ],
        "animations": [{
            "name": "Walk",
            "samplers": [
                { "input": 4, "output": 5, "interpolation": "LINEAR" },
                { "input": 4, "output": 6 },
                { "input": 4, "output": 7 }
            ],
            "channels": [
                { "sampler": 0, "target": { "node": 1, "path": "translation" } },
                { "sampler": 1, "target": { "node": 1, "path": "rotation" } },
                { "sampler": 2, "target": { "node": 2, "path": "scale" } }
            ]
        }],
        "meshes": [{
            "primitives": [{
                "mode": 4,
                "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
                "indices": 3, "material": 0
            }]
        }],
        "materials": [{ "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 1.0] } }],
        "buffers": [{ "uri": "tri.bin", "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 72, "byteLength": 24 },
            { "buffer": 0, "byteOffset": 96, "byteLength": 6 },
            { "buffer": 0, "byteOffset": 104, "byteLength": 12 },
            { "buffer": 0, "byteOffset": 116, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 152, "byteLength": 48 },
            { "buffer": 0, "byteOffset": 200, "byteLength": 36 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" },
            { "bufferView": 4, "componentType": 5126, "count": 3, "type": "SCALAR" },
            { "bufferView": 5, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 6, "componentType": 5126, "count": 3, "type": "VEC4" },
            { "bufferView": 7, "componentType": 5126, "count": 3, "type": "VEC3" }
        ]
    });
    let load = |edit: &dyn Fn(&mut serde_json::Value)| {
        let dir = temp_dir("clip");
        fs::write(dir.join("tri.bin"), &bin).unwrap();
        fs::write(dir.join("color.png"), one_pixel_png()).unwrap();
        let mut json = document.clone();
        edit(&mut json);
        let result = load_gltf(&serde_json::to_vec(&json).unwrap(), &dir);
        let _ = fs::remove_dir_all(&dir);
        result
    };
    let model = load(&|_| {}).unwrap_or_else(|e| panic!("the valid clip: {e}"));
    assert_eq!(model.animations.len(), 1);
    let clip = &model.animations[0];
    assert_eq!(clip.name.as_deref(), Some("Walk"));
    assert_eq!(clip.channels.len(), 3);
    assert_eq!(clip.duration(), 2.0, "the latest key over the channels");
    assert_eq!(clip.channels[0].times, vec![0.0, 1.0, 2.0]);
    let node_count = model.nodes.len();

    // Rest pose: no override reproduces the imported world transforms.
    let rest = model.posed_worlds(&[]);
    assert_eq!(rest, model.world);

    // Known poses (ROADMAP M7 п.6): at the first key the rest pose; at
    // 0.5 the arm is halfway (translation x = 1, half the quarter turn, the
    // tip still unit); at the last key the full turn and a 3× tip.
    let pose_at = |time: f32| model.posed_worlds(&clip.sample(time, node_count));
    let at = |pose: &[Mat4], node: usize, point: Vec3| pose[node].transform_point3(point);
    let rest_arm = at(&model.world, 1, Vec3::ZERO);
    let (p0, p_half, p_end) = (pose_at(0.0), pose_at(0.5), pose_at(2.0));
    assert!((at(&p0, 1, Vec3::ZERO) - rest_arm).length() < 1e-6);
    assert!((at(&p_half, 1, Vec3::ZERO) - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-6);
    assert!((at(&p_end, 1, Vec3::ZERO) - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-6);
    // The quarter turn maps +X to −Z (and the subtree's Tip with it).
    let turned = at(&p_end, 1, Vec3::new(1.0, 0.0, 0.0)) - at(&p_end, 1, Vec3::ZERO);
    assert!(
        (turned - Vec3::new(0.0, 0.0, -1.0)).length() < 1e-6,
        "{turned}"
    );
    // Halfway along the shortest arc is a 45° turn: (1,0,0) → (√2/2, 0, −√2/2).
    let half_turned = at(&p_half, 1, Vec3::new(1.0, 0.0, 0.0)) - at(&p_half, 1, Vec3::ZERO);
    assert!(
        (half_turned - Vec3::new(half, 0.0, -half)).length() < 1e-5,
        "{half_turned}"
    );
    // The Tip is driven directly (scale 3) and carried by the Arm.
    let tip = at(&p_end, 2, Vec3::new(1.0, 0.0, 0.0)) - at(&p_end, 2, Vec3::ZERO);
    assert!((tip - Vec3::new(0.0, 0.0, -3.0)).length() < 1e-5, "{tip}");
    // Clamped outside the keys: before the first key the first, after the
    // last key the last.
    assert_eq!(pose_at(-1.0), p0);
    assert_eq!(pose_at(5.0), p_end);
    // Looping is the caller's: time % duration lands on the first key.
    assert_eq!(pose_at(2.0 % clip.duration()), p0);

    // Broken samplers are refused by name.
    type Edit = Box<dyn Fn(&mut serde_json::Value)>;
    let cases: Vec<(&str, Edit, &str)> = vec![
        (
            "one key only",
            Box::new(|j: &mut serde_json::Value| {
                j["accessors"][4]["count"] = serde_json::json!(1);
                j["accessors"][5]["count"] = serde_json::json!(1);
            }),
            "at least two keys",
        ),
        (
            "driven twice",
            Box::new(|j: &mut serde_json::Value| {
                j["animations"][0]["channels"]
                    .as_array_mut()
                    .unwrap()
                    .push(serde_json::json!({
                        "sampler": 2, "target": { "node": 2, "path": "scale" }
                    }));
            }),
            "drive one node property twice",
        ),
        (
            "node out of range",
            Box::new(|j: &mut serde_json::Value| {
                j["animations"][0]["channels"][0]["target"]["node"] = serde_json::json!(9)
            }),
            "target.node out of range",
        ),
    ];
    for (name, edit, expected) in cases {
        let error = load(&edit).unwrap_err();
        assert!(
            matches!(error, GltfError::Malformed(what) if what.contains(expected)),
            "{name}: {error}"
        );
    }
}

/// Poses cross-fade node by node: the ends are the inputs, the middle is
/// half-way (translation/scale lerp, rotation the shortest arc even across
/// the quaternion sign), and a node only one pose drives blends against
/// rest.
#[test]
fn poses_blend_node_by_node_along_the_shortest_arc() {
    let rest = NodeTrs::default();
    let moved = NodeTrs {
        translation: Vec3::new(2.0, 0.0, 0.0),
        rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        scale: Vec3::new(3.0, 3.0, 3.0),
    };
    // The far end expressed with the opposite sign: same rotation.
    let flipped = NodeTrs {
        rotation: -moved.rotation,
        ..moved
    };
    let from = vec![None, Some(rest), Some(rest)];
    let to = vec![Some(moved), Some(moved), Some(flipped)];
    assert_eq!(
        blend_poses(&from, &to, 0.0),
        vec![Some(rest), Some(rest), Some(rest)]
    );
    assert_eq!(blend_poses(&from, &to, 1.0), to);
    let half = blend_poses(&from, &to, 0.5);
    assert_eq!(half[0], Some(NodeTrs::default().blend(&moved, 0.5)));
    for node in [1, 2] {
        let half_moved = half[node].as_ref().unwrap();
        assert!((half_moved.translation - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-6);
        assert!((half_moved.scale - Vec3::splat(2.0)).length() < 1e-6);
        // Half the quarter turn about +Y is 45°: +X → (√2/2, 0, −√2/2).
        let turned = half_moved.rotation.mul_vec3(Vec3::new(1.0, 0.0, 0.0));
        let expected = Vec3::new(
            std::f32::consts::FRAC_1_SQRT_2,
            0.0,
            -std::f32::consts::FRAC_1_SQRT_2,
        );
        assert!((turned - expected).length() < 1e-5, "{turned}");
        assert!((half_moved.rotation.length() - 1.0).abs() < 1e-6, "unit");
    }
    // Out-of-range weights clamp; a non-finite weight is the start pose.
    assert_eq!(blend_poses(&from, &to, 7.0), to);
    assert_eq!(
        blend_poses(&from, &to, -1.0),
        vec![Some(rest), Some(rest), Some(rest)]
    );
    assert_eq!(
        blend_poses(&from, &to, f32::NAN),
        vec![Some(rest), Some(rest), Some(rest)]
    );
    // A shorter pose is rest for its missing nodes.
    assert_eq!(
        blend_poses(&[], &to, 0.5)[1],
        Some(NodeTrs::default().blend(&moved, 0.5))
    );
    assert_eq!(
        blend_poses(&from, &[], 0.5),
        vec![None, Some(rest), Some(rest)]
    );
    assert!(blend_poses(&[], &[], 0.5).is_empty());
}

#[test]
fn loads_pbr_maps_and_generates_orthogonal_tangents() {
    let fx = fixture();
    let mut json = document(|j| {
        j["images"] = serde_json::json!([
            { "uri": "color.png" },
            { "uri": "color.png" },
            { "uri": "color.png" },
            { "uri": "color.png" },
            { "uri": "color.png" }
        ]);
        j["textures"] = serde_json::json!([
            { "source": 0 },
            { "source": 1 },
            { "source": 2 },
            { "source": 3 },
            { "source": 4 }
        ]);
        j["materials"] = serde_json::json!([{
            "pbrMetallicRoughness": {
                "baseColorTexture": { "index": 0 },
                "metallicRoughnessTexture": { "index": 1 },
                "metallicFactor": 0.5,
                "roughnessFactor": 0.7
            },
            "normalTexture": { "index": 2, "scale": 0.85 },
            "occlusionTexture": { "index": 3, "strength": 0.6 },
            "emissiveTexture": { "index": 4 },
            "emissiveFactor": [0.2, 0.4, 0.8]
        }]);
    });
    let model = load_gltf(&json, &fx.dir).unwrap();
    let prim = &model.meshes[0].primitives[0];
    assert_eq!(prim.base_color, Some(0));
    assert_eq!(prim.metallic_roughness_texture, Some(1));
    assert_eq!(prim.normal_texture, Some(2));
    assert!((prim.normal_scale - 0.85).abs() < 1e-6);
    assert_eq!(prim.occlusion_texture, Some(3));
    assert!((prim.occlusion_strength - 0.6).abs() < 1e-6);
    assert_eq!(prim.emissive_texture, Some(4));
    assert_eq!(prim.emissive_factor, [0.2, 0.4, 0.8]);
    assert_eq!(prim.tangents.len(), prim.positions.len());
    for (n, t) in prim.normals.iter().zip(&prim.tangents) {
        let tv = Vec3::new(t[0], t[1], t[2]);
        assert!((tv.length() - 1.0).abs() < 1e-4);
        assert!(n.dot(tv).abs() < 1e-4);
        assert_eq!(t[3].abs(), 1.0);
    }
    json.clear();
}

#[test]
fn model_sample_clip_and_blend_poses_preserve_rest_translation() {
    let mut bin = Vec::new();
    for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for i in [0u16, 1, 2] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    bin.extend_from_slice(&[0u8; 2]);
    for v in [0.0f32, 1.0] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    let half = std::f32::consts::FRAC_1_SQRT_2;
    for v in [0.0f32, 0.0, 0.0, 1.0, half, 0.0, 0.0, half] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    let json = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [
            { "name": "Root", "children": [1] },
            { "name": "LegL", "mesh": 0, "translation": [-0.14, -0.18, 0.0] }
        ],
        "animations": [{
            "name": "Step",
            "samplers": [{ "input": 4, "output": 5, "interpolation": "LINEAR" }],
            "channels": [{ "sampler": 0, "target": { "node": 1, "path": "rotation" } }]
        }],
        "meshes": [{ "primitives": [{
            "mode": 4,
            "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
            "indices": 3, "material": 0
        }]}],
        "materials": [{ "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 1.0] } }],
        "buffers": [{ "uri": "tri.bin", "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 72, "byteLength": 24 },
            { "buffer": 0, "byteOffset": 96, "byteLength": 6 },
            { "buffer": 0, "byteOffset": 104, "byteLength": 8 },
            { "buffer": 0, "byteOffset": 112, "byteLength": 32 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" },
            { "bufferView": 4, "componentType": 5126, "count": 2, "type": "SCALAR" },
            { "bufferView": 5, "componentType": 5126, "count": 2, "type": "VEC4" }
        ]
    });
    let model = load_gltf_with(&serde_json::to_vec(&json).unwrap(), |_| {
        Ok::<Vec<u8>, GltfError>(bin.clone())
    })
    .unwrap();
    let clip = &model.animations[0];
    let walk = model.sample_clip(clip, 0.5);
    assert!(
        (walk[1].unwrap().translation - Vec3::new(-0.14, -0.18, 0.0)).length() < 1e-6,
        "rotation-only clip must keep node rest translation"
    );
    let rest_only = vec![None; model.nodes.len()];
    let idle = model.blend_poses(&rest_only, &walk, 0.0);
    let worlds_idle = model.posed_worlds(&idle);
    assert_eq!(worlds_idle[1], model.world[1]);
    let mid = model.blend_poses(&rest_only, &walk, 0.5);
    assert!(
        (mid[1].unwrap().translation - Vec3::new(-0.14, -0.18, 0.0)).length() < 1e-6,
        "blending idle->walk must keep bone pivot translation"
    );
}
