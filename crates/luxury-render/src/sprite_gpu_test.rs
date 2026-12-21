//! Explicit opt-in: real GPU pixel verification, not part of headless CI.
use super::*;

#[test]
#[ignore = "requires a real GPU; run explicitly on each available backend"]
fn sprite_pixels_orientation_srgb_alpha_and_paint_order() {
    pollster::block_on(async {
        let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => wgpu::Backends::DX12,
            Ok("vulkan") => wgpu::Backends::VULKAN,
            _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
        };
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("pixel-test GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let quad = |left, bottom, right, top, texture_index, tint| SpriteQuad {
            texture_index,
            corners: [
                [left, bottom, 0.0],
                [right, bottom, 0.0],
                [right, top, 0.0],
                [left, top, 0.0],
            ],
            tint,
        };
        let scene = SpriteScene {
            textures: vec![
                SpriteTexture {
                    width: 2,
                    height: 2,
                    rgba: vec![
                        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
                    ],
                },
                SpriteTexture {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                },
                SpriteTexture {
                    width: 1,
                    height: 1,
                    rgba: vec![128, 128, 128, 255],
                },
            ],
            quads: vec![
                quad(-1.5, -1.5, 1.5, 1.5, 0, [1.0; 4]),
                quad(-1.5, 0.0, 0.0, 1.5, 1, [0.0, 0.0, 1.0, 0.5]),
                // Mid-gray distinguishes source sRGB decode from linear UNORM.
                quad(2.0, 2.0, 2.75, 2.75, 2, [1.0; 4]),
            ],
        };
        let pixels = crate::render_to_buffer(
            &device,
            &queue,
            crate::FrameRequest::new(
                &scene,
                SpriteCamera::default(),
                crate::FrameSize::new(64, 64).unwrap(),
            ),
        )
        .unwrap();
        let sample = |x: usize, y: usize| &pixels[y * 256 + x * 4..y * 256 + x * 4 + 4];
        for (x, y, expected) in [
            (24, 24, [188, 0, 188, 255]),
            (40, 24, [0, 255, 0, 255]),
            (24, 40, [0, 0, 255, 255]),
            (40, 40, [255, 255, 0, 255]),
            (4, 4, [0, 0, 0, 255]),
            (57, 6, [128, 128, 128, 255]),
        ] {
            let actual = sample(x, y);
            assert!(
                actual
                    .iter()
                    .zip(expected)
                    .all(|(&a, b)| a.abs_diff(b) <= 2),
                "({x},{y}) actual={actual:?} expected={expected:?}"
            );
        }
    });
}
