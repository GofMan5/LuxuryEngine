//! Explicit opt-in: the HUD's text scaling (`PlayerSettings::text_scale`,
//! the accessibility setting, times the height-derived DPI scale) verified on
//! real GPU pixels without a window. For each scale and frame size we render
//! the same playing HUD and measure the text pixels' bounding box: text must
//! grow monotonically with the setting and stay inside the frame at the
//! maximum setting on the smallest frame.
use luxury_player::{
    hud,
    menu::{MenuEvent, MenuScreen, MenuState},
    play::{MAX_FRAME, PlaySession, STEP},
    settings::{BindKey, PlayerSettings},
};
use luxury_render::{
    Backends, FrameRequest, FrameSize, OverlayScene, SpriteScene, SpriteTexture, render_to_buffer,
};
use luxury_runtime::RuntimeRunner;
use std::path::Path;

/// A pixel whose brightest channel exceeds this is HUD text (white glyphs
/// over a near-black translucent panel), not the panel or the cleared frame.
fn is_text(p: [u8; 4]) -> bool {
    p[0].max(p[1]).max(p[2]) >= 120
}

/// Bounding box of text pixels inside the top-left HUD region (the panel is
/// anchored at a 12 px margin; we scan a generous 70% x 40% window).
fn text_bounds(pixels: &[u8], width: u32, height: u32) -> Option<(usize, usize, usize, usize)> {
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0usize, 0usize);
    let mut any = false;
    for y in 0..(height as usize * 4 / 10) {
        for x in 0..(width as usize * 7 / 10) {
            let i = (y * width as usize + x) * 4;
            if is_text([pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]) {
                any = true;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    any.then_some((x0, y0, x1, y1))
}

struct Harness {
    device: wgpu::Device,
    queue: wgpu::Queue,
    overlay_textures: Vec<SpriteTexture>,
}

impl Harness {
    /// Renders an empty world plus the HUD for `hud` at `text_scale`.
    fn render_hud(
        &self,
        hud_value: &luxury_player::play::PlayHud,
        text_scale: f32,
        size: (u32, u32),
    ) -> Vec<u8> {
        let scene = SpriteScene::default();
        let overlay = OverlayScene {
            textures: self.overlay_textures.clone(),
            quads: hud::build_quads(hud_value, false, size.0, size.1, text_scale),
        };
        render_to_buffer(
            &self.device,
            &self.queue,
            FrameRequest::new(
                &scene,
                Default::default(),
                FrameSize::new(size.0, size.1).unwrap(),
            )
            .with_overlay(&overlay),
        )
        .unwrap()
    }

    fn render_menu(
        &self,
        hud_value: &luxury_player::play::PlayHud,
        muted: bool,
        menu: &luxury_player::menu::MenuView,
        text_scale: f32,
        size: (u32, u32),
    ) -> Vec<u8> {
        let scene = SpriteScene::default();
        let overlay = OverlayScene {
            textures: self.overlay_textures.clone(),
            quads: hud::build_quads_with_menu(
                hud_value,
                muted,
                Some(menu),
                size.0,
                size.1,
                text_scale,
            ),
        };
        render_to_buffer(
            &self.device,
            &self.queue,
            FrameRequest::new(
                &scene,
                Default::default(),
                FrameSize::new(size.0, size.1).unwrap(),
            )
            .with_overlay(&overlay),
        )
        .unwrap()
    }
}

fn focus_border_centroid_y(pixels: &[u8], width: u32, height: u32) -> Option<(usize, f64)> {
    let mut count = 0usize;
    let mut sum_y = 0usize;
    for y in (height as usize / 4)..height as usize {
        for x in 0..width as usize {
            let i = (y * width as usize + x) * 4;
            let [r, g, b, _] = [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]];
            // Linear FOCUS_BORDER [0.98, 0.86, 0.34] gamma-encodes to ~[252, 238, 158] in sRGB.
            if r >= 235 && g >= 210 && b <= 180 {
                count += 1;
                sum_y += y;
            }
        }
    }
    (count > 0).then(|| (count, sum_y as f64 / count as f64))
}

fn sample_hud() -> luxury_player::play::PlayHud {
    // Any collect-project session at tick 0 gives a playing HUD with 0/2.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/collect-project");
    let project = luxury_scene::load_project(&root).unwrap();
    let runtime = luxury_runtime::RuntimeWorld::from_project(&project).unwrap();
    let catalog = luxury_scene::texture_catalog(&project, &root).unwrap();
    let runner = RuntimeRunner::new(runtime, STEP, MAX_FRAME, 8.try_into().unwrap()).unwrap();
    PlaySession::new(runner, &catalog).unwrap().hud()
}

#[test]
#[ignore = "requires a real GPU; run explicitly on each available backend"]
fn hud_text_scales_with_the_accessibility_setting_on_gpu() {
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
        eprintln!("hud scaling GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let harness = Harness {
            device,
            queue,
            overlay_textures: hud::initial_scene().textures,
        };
        let hud = sample_hud();

        // The settings file round-trips every scale in the documented range.
        let dir = std::env::temp_dir().join(format!("luxury-hud-scale-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let mut scales = Vec::new();
        for scale in [PlayerSettings::default().text_scale, 0.75, 2.0] {
            let settings = PlayerSettings {
                text_scale: scale,
                ..PlayerSettings::default()
            };
            settings.save(&path).unwrap();
            let loaded = PlayerSettings::load(&path).unwrap();
            assert_eq!(loaded.text_scale, scale);
            scales.push(loaded.text_scale);
        }
        std::fs::remove_dir_all(&dir).unwrap();
        scales.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let [min, default, max] = [scales[0], scales[1], scales[2]];

        for (width, height) in [(512u32, 288u32), (1280u32, 720u32)] {
            let bounds = |scale: f32| {
                let pixels = harness.render_hud(&hud, scale, (width, height));
                let b = text_bounds(&pixels, width, height)
                    .unwrap_or_else(|| panic!("no HUD text at scale {scale} on {width}x{height}"));
                eprintln!(
                    "{width}x{height} scale={scale}: text bounds x={:?} y={:?} (w={} h={})",
                    (b.0, b.2),
                    (b.1, b.3),
                    b.2 - b.0 + 1,
                    b.3 - b.1 + 1
                );
                b
            };
            let b_min = bounds(min);
            let b_default = bounds(default);
            let b_max = bounds(max);
            // Text grows with the setting: the glyph run gets taller and wider.
            // The pixel scale is integral, so 0.75 and 1.0 coincide on the
            // short frame (both 1 px per texel row); 1.0 < 2.0 must hold
            // everywhere, and 0.75 < 1.0 wherever the DPI term allows it.
            let h = |b: (usize, usize, usize, usize)| b.3 - b.1 + 1;
            let w = |b: (usize, usize, usize, usize)| b.2 - b.0 + 1;
            assert!(
                h(b_default) < h(b_max) && w(b_default) < w(b_max),
                "2.0 enlarges text on {width}x{height}: h {} -> {}, w {} -> {}",
                h(b_default),
                h(b_max),
                w(b_default),
                w(b_max)
            );
            let min_coincides =
                (height as f32 / 270.0 * 0.75).round() == (height as f32 / 270.0).round();
            assert_eq!(
                h(b_min) == h(b_default) && w(b_min) == w(b_default),
                min_coincides,
                "0.75 vs 1.0 coincidence must follow the integral scale on {width}x{height}"
            );
            assert!(
                h(b_min) <= h(b_default),
                "0.75 never enlarges text on {width}x{height}"
            );
            // At the maximum setting the panel still fits inside the frame.
            assert!(
                b_max.2 < width as usize && b_max.3 < height as usize,
                "max-scale HUD stays inside the frame: right={} bottom={}",
                b_max.2,
                b_max.3
            );
            // The panel keeps its 12 px margin regardless of scale.
            assert!(b_default.1 >= 12, "text starts below the margin");
        }

        // Same setting on a taller frame: the DPI term (h / 270) makes the
        // default-scale text taller on 720p than on 288p.
        let small = text_bounds(&harness.render_hud(&hud, default, (512, 288)), 512, 288).unwrap();
        let large =
            text_bounds(&harness.render_hud(&hud, default, (1280, 720)), 1280, 720).unwrap();
        assert!(
            large.3 - large.1 > small.3 - small.1,
            "DPI scale grows text with frame height: small={} large={}",
            small.3 - small.1 + 1,
            large.3 - large.1 + 1
        );

        // A corrupt/out-of-range scale is rejected by the settings loader, so
        // it can never reach the HUD: 2.5 is outside TEXT_SCALE_RANGE.
        let dir = std::env::temp_dir().join(format!("luxury-hud-scale-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(
            &path,
            br#"{"muted":false,"volume":1.0,"text_scale":2.5,"reduced_motion":false}"#,
        )
        .unwrap();
        assert!(
            PlayerSettings::load(&path).is_err(),
            "out-of-range text_scale is rejected"
        );
        std::fs::remove_dir_all(&dir).unwrap();

        // Non-finite input is treated as the default rather than NaN quads.
        let nan_pixels = harness.render_hud(&hud, f32::NAN, (512, 288));
        let default_pixels = harness.render_hud(&hud, default, (512, 288));
        assert_eq!(
            nan_pixels, default_pixels,
            "NaN text_scale falls back to 1.0"
        );

        // M5 Title, Pause & Settings menus render visible focus highlights and new glyphs
        // (< > - % +) on real GPU pixels and move focus vertically with ArrowDown.
        let mut settings = PlayerSettings::default();
        let mut menu = MenuState::new();
        let unid = winit::keyboard::Key::Unidentified(winit::keyboard::NativeKey::Unidentified);
        let press = |menu: &mut MenuState, settings: &mut PlayerSettings, code| {
            menu.handle_key(
                settings,
                winit::keyboard::PhysicalKey::Code(code),
                &unid,
                true,
                false,
                false,
            )
        };
        menu.open_title();
        assert_eq!(menu.screen(), MenuScreen::Title);
        let title_frame = harness.render_menu(
            &hud,
            settings.muted,
            &menu.view(&settings).unwrap(),
            1.0,
            (1280, 720),
        );
        let (title_count, _) = focus_border_centroid_y(&title_frame, 1280, 720)
            .expect("title menu focus border visible on GPU");
        assert!(title_count > 40);
        assert_eq!(
            press(&mut menu, &mut settings, winit::keyboard::KeyCode::Enter),
            MenuEvent::Resume
        );
        assert!(!menu.is_open());

        assert_eq!(
            press(&mut menu, &mut settings, winit::keyboard::KeyCode::Escape),
            MenuEvent::Consumed
        );
        assert_eq!(menu.screen(), MenuScreen::Pause);
        let pause_row0 = harness.render_menu(
            &hud,
            settings.muted,
            &menu.view(&settings).unwrap(),
            1.0,
            (1280, 720),
        );
        let (c0, y0) = focus_border_centroid_y(&pause_row0, 1280, 720)
            .expect("pause menu focus border visible on GPU");

        press(
            &mut menu,
            &mut settings,
            winit::keyboard::KeyCode::ArrowDown,
        );
        press(
            &mut menu,
            &mut settings,
            winit::keyboard::KeyCode::ArrowDown,
        );
        let pause_row2 = harness.render_menu(
            &hud,
            settings.muted,
            &menu.view(&settings).unwrap(),
            1.0,
            (1280, 720),
        );
        let (c2, y2) = focus_border_centroid_y(&pause_row2, 1280, 720)
            .expect("pause row 2 focus border visible on GPU");
        assert!(c0 > 40 && c2 > 40);
        assert!(
            y2 > y0 + 20.0,
            "moving focus down in Pause must move GPU focus frame downward: y0={y0:.1} y2={y2:.1}"
        );

        press(&mut menu, &mut settings, winit::keyboard::KeyCode::Enter);
        assert_eq!(menu.screen(), MenuScreen::Settings);
        press(
            &mut menu,
            &mut settings,
            winit::keyboard::KeyCode::ArrowDown,
        );
        assert_eq!(
            press(
                &mut menu,
                &mut settings,
                winit::keyboard::KeyCode::ArrowLeft
            ),
            MenuEvent::SettingsChanged
        );
        for _ in 0..8 {
            press(
                &mut menu,
                &mut settings,
                winit::keyboard::KeyCode::ArrowDown,
            );
        }
        press(&mut menu, &mut settings, winit::keyboard::KeyCode::Enter);
        assert_eq!(
            press(&mut menu, &mut settings, winit::keyboard::KeyCode::KeyK),
            MenuEvent::SettingsChanged
        );
        assert_eq!(settings.bindings.jump, BindKey::KeyK);
        let settings_view = menu.view(&settings).unwrap();
        for size in [(512, 288), (1280, 720)] {
            for scale in [1.0, 2.0] {
                let pixels = harness.render_menu(&hud, settings.muted, &settings_view, scale, size);
                let (count, _) = focus_border_centroid_y(&pixels, size.0, size.1)
                    .expect("settings focus border visible on GPU");
                assert!(count > 20);
            }
        }
    });
}
