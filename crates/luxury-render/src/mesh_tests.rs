use super::*;

fn draw(vertices: usize, indices: &[u32]) -> MeshDraw {
    MeshDraw {
        vertices: vec![
            MeshVertex {
                world: [0.0, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv: [0.0, 0.0],
                base_color: [1.0; 4],
                metallic: 0.0,
                roughness: 1.0,
            };
            vertices
        ],
        indices: indices.to_vec(),
    }
}

fn lighting() -> MeshLighting {
    MeshLighting {
        view_projection: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
        camera_position: [0.0, 0.0, 5.0],
        light_direction: [0.0, 0.0, 1.0],
        light_color: [1.0; 3],
        ambient: 0.1,
    }
}

/// The vertex bytes are `world xyz | normal xyz | uv | rgba | metallic
/// roughness | tangent xyzw`, 72 bytes per vertex, in that order.
#[test]
fn mesh_vertex_bytes_match_the_shader_layout() {
    let mesh = draw(1, &[0, 0, 0]);
    let bytes = mesh.vertex_bytes();
    assert_eq!(bytes.len(), MESH_VERTEX_BYTES);
    let (words, _) = bytes.as_chunks::<4>();
    let decoded: Vec<f32> = words.iter().map(|c| f32::from_ne_bytes(*c)).collect();
    assert_eq!(
        decoded,
        vec![
            0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0,
            1.0
        ]
    );
}

/// Everything the GPU would reject is refused before any buffer exists.
#[test]
fn mesh_validation_names_the_refusal() {
    assert!(draw(1, &[0, 0, 0]).validate().is_ok());
    assert_eq!(
        draw(MAX_MESH_VERTICES + 1, &[0, 0, 0])
            .validate()
            .unwrap_err()
            .to_string(),
        "Mesh needs 1..=65536 vertices"
    );
    assert_eq!(
        draw(0, &[0, 0, 0]).validate().unwrap_err().to_string(),
        "Mesh needs 1..=65536 vertices"
    );
    assert_eq!(
        draw(2, &[0, 1]).validate().unwrap_err().to_string(),
        "Mesh indices must be a triangle list of at most 196608"
    );
    assert_eq!(
        draw(2, &[0, 1, 2]).validate().unwrap_err().to_string(),
        "Mesh index out of range"
    );
    let mut nan = draw(2, &[0, 1, 0]);
    nan.vertices[1].metallic = f32::NAN;
    assert_eq!(
        nan.validate().unwrap_err().to_string(),
        "Mesh vertex contains NaN"
    );
}

#[test]
fn directional_shadow_validates_budget_bias_and_light_transform() {
    let valid = DirectionalShadow {
        light_view_projection: lighting().view_projection,
        resolution: DirectionalShadow::MAX_RESOLUTION,
        depth_bias: 0.001,
    };
    assert!(valid.validate(4096).is_ok());
    let assert_invalid = |config: DirectionalShadow, limit, field: &str| {
        let error = config.validate(limit).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains(field), "{error}");
    };
    assert_invalid(valid, 1024, "resolution");
    for resolution in [0, 2049] {
        assert_invalid(
            DirectionalShadow {
                resolution,
                ..valid
            },
            4096,
            "resolution",
        );
    }
    for depth_bias in [-0.001, f32::NAN, 1.001] {
        assert_invalid(
            DirectionalShadow {
                depth_bias,
                ..valid
            },
            4096,
            "bias",
        );
    }
    let mut non_finite = valid;
    non_finite.light_view_projection[3][0] = f32::INFINITY;
    assert_invalid(non_finite, 4096, "finite and affine");
    let mut perspective = valid;
    perspective.light_view_projection[2][3] = -1.0;
    assert_invalid(perspective, 4096, "finite and affine");
    let mut singular = valid;
    singular.light_view_projection[1] = singular.light_view_projection[0];
    assert_invalid(singular, 4096, "nondegenerate");
}

#[test]
fn shadow_uniform_preserves_columns_and_aligns_bias_to_a_vec4() {
    let shadow = DirectionalShadow {
        light_view_projection: [
            [0.25, 0.5, 0.75, 0.0],
            [1.0, 2.0, 3.0, 0.0],
            [4.0, 5.0, 6.0, 0.0],
            [-1.0, -2.0, -3.0, 1.0],
        ],
        resolution: 256,
        depth_bias: 0.003,
    };
    let bytes = shadow.uniform_bytes();
    assert_eq!(bytes.len(), 80);
    let (words, _) = bytes.as_chunks::<4>();
    let decoded: Vec<f32> = words.iter().map(|c| f32::from_ne_bytes(*c)).collect();
    assert_eq!(&decoded[..16], &shadow.light_view_projection.concat());
    assert_eq!(&decoded[16..], &[0.003, 0.0, 0.0, 0.0]);
}

#[test]
fn embedded_mesh_and_shadow_wgsl_validate_without_gpu() {
    for source in [
        include_str!("mesh.wgsl"),
        include_str!("shadow.wgsl"),
        include_str!("skybox.wgsl"),
        include_str!("ssao.wgsl"),
        include_str!("post.wgsl"),
        include_str!("volumetric_fog.wgsl"),
        include_str!("volumetric_composite.wgsl"),
        include_str!("taa.wgsl"),
    ] {
        let module = wgpu::naga::front::wgsl::parse_str(source).unwrap();
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }
}

#[test]
fn lighting_bytes_match_the_shader_struct() {
    let bytes = lighting().bytes();
    assert_eq!(bytes.len(), LIGHTING_UNIFORM_BYTES as usize);
    let (words, _) = bytes.as_chunks::<4>();
    let decoded: Vec<f32> = words.iter().map(|c| f32::from_ne_bytes(*c)).collect();
    assert_eq!(decoded[0], 1.0);
    assert_eq!(decoded[5], 1.0);
    assert_eq!(decoded[15], 1.0);
    assert_eq!(decoded[32..36], vec![0.0, 0.0, 5.0, 0.0]);
    assert_eq!(decoded[36..40], vec![0.0, 0.0, 1.0, 0.1]);
    assert_eq!(decoded[40..44], vec![1.0, 1.0, 1.0, 1.0]);
    assert_eq!(decoded[60..62], vec![1280.0, 720.0]);
    let mut zero = lighting();
    zero.light_direction = [0.0; 3];
    assert_eq!(
        zero.validate().unwrap_err().to_string(),
        "Mesh light direction is zero"
    );
    let mut nan = lighting();
    nan.ambient = f32::NAN;
    assert!(nan.validate().is_err());
    let mut over = lighting();
    over.ambient = 1.5;
    assert!(over.validate().is_err());
}

#[test]
fn frustum_planes_culls_behind_camera_and_keeps_visible_aabbs() {
    let n = 1.0f32;
    let f = 100.0f32;
    let vp = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, f / (n - f), -1.0],
        [0.0, 0.0, (n * f) / (n - f), 0.0],
    ];
    let frustum = FrustumPlanes::from_view_projection(vp);
    assert!(frustum.intersects_aabb([-1.0, -1.0, -11.0], [1.0, 1.0, -9.0]));
    assert!(!frustum.intersects_aabb([-1.0, -1.0, 4.0], [1.0, 1.0, 6.0]));
    assert!(!frustum.intersects_aabb([-25.0, -1.0, -11.0], [-15.0, 1.0, -9.0]));

    let translated = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, -10.0, 1.0],
    ];
    let (wmin, wmax) = transform_local_aabb([[-1.0; 3], [1.0; 3]], &translated);
    assert_eq!(wmin, [-1.0, -1.0, -11.0]);
    assert_eq!(wmax, [1.0, 1.0, -9.0]);
    assert!(frustum.intersects_aabb(wmin, wmax));
}

#[test]
fn four_cascade_shadow_packs_288_bytes_with_valid_splits() {
    let primary = DirectionalShadow {
        light_view_projection: IDENTITY_MODEL_MATRIX,
        resolution: 2048,
        depth_bias: 0.00022,
    };
    let cascade = ShadowCascade::four_cascades(
        IDENTITY_MODEL_MATRIX,
        16.0,
        IDENTITY_MODEL_MATRIX,
        60.0,
        IDENTITY_MODEL_MATRIX,
        200.0,
    );
    assert_eq!(cascade.active_count(), 4);
    assert!(cascade.validate().is_ok());
    let bytes = primary.pass_uniform_bytes(Some(&cascade));
    assert_eq!(bytes.len(), SHADOW_UNIFORM_BYTES as usize);
    let (words, _) = bytes.as_chunks::<4>();
    let decoded: Vec<f32> = words.iter().map(|c| f32::from_ne_bytes(*c)).collect();
    assert_eq!(&decoded[68..72], &[16.0, 60.0, 200.0, 4.0]);
}

#[test]
fn prioritize_local_lights_keeps_closest_brightest_and_drops_invalid() {
    let mk = |pos: [f32; 3], intensity: f32| LocalLight {
        position: pos,
        radius: 5.0,
        color: [1.0, 1.0, 1.0],
        intensity,
        kind: LocalLightKind::Point,
    };
    let lights = [
        mk([100.0, 0.0, 0.0], 1.0),
        mk([1.0, 0.0, 0.0], 5.0),
        mk([2.0, 0.0, 0.0], 100.0),
        mk([0.0, f32::NAN, 0.0], 999.0),
    ];
    let (kept, dropped) = prioritize_local_lights(&lights, [0.0, 0.0, 0.0], 2);
    assert_eq!(kept.len(), 2);
    assert_eq!(dropped, 2);
    assert_eq!(kept[0].intensity, 100.0);
    assert_eq!(kept[1].intensity, 5.0);
}
