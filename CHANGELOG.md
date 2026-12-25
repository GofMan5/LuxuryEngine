# Changelog

All notable changes are recorded from verified project history in [docs/project/STATUS.md](docs/project/STATUS.md) and [docs/project/RELEASE_NOTES_0.1.0.md](docs/project/RELEASE_NOTES_0.1.0.md). Releases are currently unsigned Windows x64 builds.

## [Unreleased]

## [0.2.0-rc1] — 2026-12-25

First prerelease candidate for the `0.2.0` / `1.1` cycle (`unsigned prerelease`; **`v0.1.0` remains `Latest` GA**). See [RELEASE_NOTES_0.2.0-rc1.md](docs/project/RELEASE_NOTES_0.2.0-rc1.md).

### Added
- **End-to-end Live Hot-Reload with Last-Known-Good Rollback (`LuxuryEngine 1.1`, zero new dependencies):**
  - **`crates/luxury-scene/src/hot_reload.rs` (`AssetWatchSet`, `ProjectHotReloader`):** `cap_std`-scoped debounced poller (`250 ms`), ignores `.bak`/`.tmp`/`.luxury/`, rejects `..`/symlinks/reparse points, silently retries Windows sharing violations (`os error 32`/`33`) and empty partial writes, validates `.gltf`/`.png`/scene before commit, and preserves Last-Known-Good on any error.
  - **`crates/luxury-scene/src/gateway/mod.rs`:** `replace_model_asset`, `check_external_scene_conflict` (`NoChange`/`ApplySafe`/`ConflictDirty`/`ConflictPlayActive`), and `reload_scene_from_disk` (refuses while `play_active`).
  - **`crates/luxury-render/src/cache/hot_reload.rs` (`ReloadableShader`, `ShaderReloadError`):** safe WGSL hot-reload for `mesh.wgsl`, `mesh_bindless.wgsl`, and `post.wgsl` wrapped in `device.push_error_scope(ErrorFilter::Validation)` resolved via `std::task::Waker::noop()` (zero new deps), plus `invalidate_cached_assets`.
  - **`crates/luxury-runtime`:** `ModelRenderCache::invalidate_asset` and `PlaySession3D::invalidate_model_asset`.
  - **`apps/editor/src/hot_reload.rs` + `ui/{mod,toolbar}.rs`:** automatic debounced asset/scene hot-reload logging `Info`/`Error` to Console, toolbar `Reload` button, and non-destructive `Scene changed on disk: Reload / Keep` banner when `dirty` or `play_active`.
  - **`apps/player/src/hot_reload.rs` + `--hot-reload`:** opt-in windowed `--project` watcher (off by default, zero benchmark/release impact) swapping reloaded `.gltf` models safely via `Arc::get_mut` when no frame worker holds a clone.
  - **Tests:** `crates/luxury-scene/tests/hot_reload.rs` (`3/3`) and `crates/luxury-render/tests/shader_hot_reload_gpu.rs` (`1/1` Vulkan & DX12, pixel-identical LKG verification).
- **Upgraded `first_fps_slice` into an official `LuxuryEngine 1.1` playable 3D demo (`apps/player/examples/first_fps_slice/`):**
  - Split monolithic `arena.rs` (`931` lines) into compact domain modules (`main.rs`, `arena.rs`, `enemies.rs`, `waves.rs`, `sfx.rs`, `props.rs`, `tests.rs`) with zero new Cargo crates.
  - Added rigged hostile `humanoid.gltf` enemies (reused from `games/character-gym/assets/`, rendered via instanced `BoneMat3x4` SSBO skinning) navigating around cover props via 4-tile `ChunkedNavMesh` + `find_path` + `step_crowd_orca` with `Chase`/`Attack`/`HitReact`/`Dead` FSM, body/headshot hitboxes, and timed corpse despawn.
  - Added 3-wave spawner (`3 -> 4 -> 5` enemies, breather countdown, inter-wave medkit respawn, `Victory` / `GameOver` / spotless `3× restart`).
  - Added 6 procedural mono 16-bit PCM `.wav` SFX (`shot`, `hit`, `footstep`, `death`, `heal`, `wave`) played spatially through `kira` (`--no-audio` safe fallback).
  - Added watertight Sculta cover props (`barricade.gltf`, `pillar.gltf`, `WT=ok NM=0 B=0 g=0`), procedural concrete grid floor texture, 4-cascade CSM shadows, right-hand muzzle flash, recoil/camera shake, 100% ASCII `HudOverlay3D`, and `docs/media/first-fps-slice-960x540.png` (`266.6 KiB`) embedded in `README.md` / `README.ru.md`.

### Changed
- **Atomic `wgpu 30.0.2` + `egui 0.38.1` + `skrifa 0.49.0` migration (`ADR-026`):**
  - Bumped `wgpu` (`=29.0.4 → =30.0.2`), `egui` / `egui-wgpu` / `egui-winit` / `epaint_default_fonts` (`=0.35.0 → =0.38.1`), and aligned `apps/player` `skrifa` (`=0.42.1 → =0.49.0` to match `epaint 0.38.1`, yielding **0 duplicates** for `wgpu`, `naga`, `egui`, `epaint`, `winit`, `font-types`, `read-fonts`, and `skrifa` in `Cargo.lock`).
  - Adapted `crates/luxury-render` (`VertexState.buffers: &[Option<VertexBufferLayout>]`, fallible `BufferSlice::get_mapped_range()`, `Queue::present(frame)`, `enable wgpu_binding_array;` in `mesh_bindless.wgsl` for `naga 30.0.2`) and `apps/editor` (`textures.set` `SmallVec<[ImageDelta; 1]>`, mandatory `TexturesDelta::clear()` in `EguiOverlayRenderer::paint_to_view`, `Drop`, `--headless-check`, and tests, `visuals.code.bg_color`, `Id::unique`, `Event::ModifiersChanged` in tests, and ASCII `Reset`/`->` replacing tofu glyphs `↺`/`→`).
  - Updated `docs/architecture/THIRD_PARTY_NOTICES.md` (`20` direct / `219` total external Windows crates, `0` missing licenses, `0` non-`crates.io`, `0` GPL-only/AGPL-only).
- **`tools/release-rc.ps1`:** replaced hardcoded `direct_external_crates = 20` / `total_external_crates_win = 205` with dynamic `cargo metadata --offline --locked --filter-platform x86_64-pc-windows-msvc --format-version 1` calculation (now `20` / `219`).

### Improved
- **`half_res_ssao` edge-aware refinement (`crates/luxury-render/src/ssao_upsample.wgsl`, `tests/ssao_diff_gpu.rs`):** added exact `(2p+1, 2p+1)` center reuse (`0` error for 25% of pixels) plus affine inverse-depth Laplacian (`rel_lap > 0.015`) and AO-spread (`> 0.14`) fallback to `eval_full_res_ssao`. On `ssao_diff_gpu` (`1280×720`): Vulkan `mae 0.1873 → 0.0330`, `psnr_db 44.32 → 52.81 dB`, `edge_mae 5.0811 → 0.8324`; DX12 `mae 0.1876 → 0.0333`, `psnr_db 44.31 → 52.73 dB`, `edge_mae 5.1303 → 0.8218`. Tightened assertions (`mae < 0.08`, `psnr > 50.0`, `edge_mae < 1.5`). `half_res_ssao` remains opt-in (`false` by default) because the edge-dense 5 000-box `res_4k_4x` stress scene (`6.449 ms` vs `6.906 ms` full-res) does not pass the `>= 40%` SSAO speedup gate.

## [0.1.0] — 2026-12-23

First general-availability unsigned open-source release for Windows x64 (`Vulkan > DX12`). Incorporates everything from `v0.1.0-rc4` plus Dependabot PR #6 (`rmcp 3.16.0` removing `chrono 0.4.45` / `RUSTSEC-2026-0543` and `hecs 0.11.4`, `sha2 0.11.3`, `tokio 1.54.2`, `uuid 1.29.3`), passing strict `cargo audit --deny warnings` with zero exceptions. Owner playtest (`PLAYTEST_CHECKLIST_1.0.md`), clean external Windows x64 machine, live audio, input, and Windows Narrator: **`PASS` (`GO`)**.

### Security & Dependencies
- Merged Dependabot PR #6 (`5beed7a`): `hecs 0.11.2→0.11.4`, `rmcp 3.11.0→3.16.0` (`chrono 0.4.45` → `jiff 1.1.1`), `sha2 0.11.1→0.11.3`, `tokio 1.54.1→1.54.2`, `uuid 1.23.1→1.29.3`.
- Removed `--ignore RUSTSEC-2026-0543` from `.github/workflows/audit.yml` (`cargo audit --deny warnings` with zero ignores).
- Updated `docs/architecture/THIRD_PARTY_NOTICES.md` (`206` external Windows crates, `0` missing licenses, `0` non-`crates.io`).
- Deferred `egui 0.35 → 0.38.1` (`#2`, `#4`, `#5`) and `skrifa 0.42.1 → 0.50.0` (`#3`) to `1.1`.

### Verified
- Post-PR-#6 `luxury-editor --test mcp_write_stdio` (`1/1`, `rmcp 3.16.0`), `luxury-render --lib` (`12/12` Vk & DX12), `ssao_diff_gpu`, `openworld_gpu`, `character_gym_gpu`, `quiet_bay_gpu` — all **PASS** on Vulkan and DX12.

## [0.1.0-rc4] — 2026-12-22

Supersedes `v0.1.0-rc3` (`85d2bc7 → a95f2d2`) with the redesigned `egui 0.35.0` 3D editor UI, 3D Game SDK & Game Feel facades, rigged character locomotion / foot IK / ragdoll stack, MSAA terrain depth pass, modular `story/*` sidecar, and 3 playable 3D demos (`first_fps_slice`, `character-gym`, `quiet-bay-beacon`). `Cargo.toml` and `Cargo.lock` are unchanged since `0.1.0-rc3`.

### Added
- **Rigged Character Stack & Test Gym (`f0fcc57`, `games/character-gym/`):** Blender 5.3.1 humanoid (`20` bones, `4` clips w/ root motion), `anim/{root_motion,locomotion,foot_ik,character_rig}.rs`, world-anchored ragdoll joints, `apps/player/src/gym.rs`, `character_stack.rs` (`4/4`), and `character_gym_gpu.rs` (`Vulkan` & `DX12`).
- **Quiet Bay Beacon, MSAA terrain depth pass & modular `story/*` (`b18b2d7`, `games/quiet-bay-beacon/`):** added `TerrainGpuState::draw_depth_only` into `ssao.camera_depth_view` under `4× MSAA`, split `story.rs` (`959` lines) into `story/{mod,schema,hud,runtime,tests}.rs`, added `quiet_bay_gpu.rs` (`Vulkan` & `DX12`), ignored nested `**/.luxury/` cooked caches, and added `docs/media/{quiet-bay-beacon,character-gym}-960x540.png` + Playable Demos section to `README.md` / `README.ru.md`.
- **Playable FPS vertical slice (`apps/player/examples/first_fps_slice/{arena,main}.rs`, zero new dependencies):** closed `24×24 m` arena with grid floor, walls, cover, 6 destructible dynamic targets, patrolling hazard, medkit, `WASD`/mouse look/`Space`/`Shift`/`LMB`/`R`/`Esc`, built strictly on `Prefab3D`, `raycast_masked`, `ContactEdgeTracker`, `InputActionMap`, `FirstPersonCamera3D`, `CursorGrabRequest`, `ParticleBurstConfig`, `DecalRing3D`, `SoundEventQueue3D`, and `HudOverlay3D`. Includes headless `start → shoot/hit/decal/burst/sound → victory/defeat → 3× restart` test and offscreen GPU test (`Vulkan` & `DX12`, `MAD = 0.0000/255`).
- **`SoundEventQueue3D → Audio::play_at_3d` wiring (`apps/player/src/{audio,app,app_3d,main}.rs`):** added `drain_session_sound_events` using a reusable `Vec<SoundEvent3D>` scratch buffer (`NativePlay3D.sound_scratch`), safe no-op under `--no-audio`, stderr warnings for `Uuid::nil()`/playback errors, and `MockBackend` unit test.
- **3D Game SDK Ergonomics & Game Feel facades (`crates/luxury-runtime`):**
  - **`game_sdk.rs`:** `Prefab3D` + `spawn_prefab` / `despawn_entity` (validated bounds, `NaN`/duplicate-ID rejection), `raycast_masked` / `sphere_cast_masked` (reusing `World3D::raycast_with_filter` / `sphere_cast`, zero self-hit), double-buffered `ContactEdgeTracker` (`CollisionEnter`/`Stay`/`Exit` & `TriggerEnter`/`Exit`, zero steady-state heap allocations), `InputActionMap` (held/edge/axis states), `FirstPersonCamera3D` (`±89°` pitch clamp + smooth eye offset), and pure-data `CursorGrabRequest::{Free, Confined, Locked}`.
  - **`game_feel.rs` + `particles3d.rs` + `anim/graph.rs`:** `ParticleBurstConfig` + `ParticleSystem3D::spawn_burst` (`muzzle_flash`/`sparks`, capped at `MAX_PARTICLES = 4096`), bounded FIFO `SoundEventQueue3D` (`MAX_SOUND_EVENTS = 64`, `play_sound_at` / `drain_into`), `AnimBridge` (`set_bool`/`set_float`/`fire_trigger` validated against `AnimGraph::states()`), forwarded cleanly through `PlaySession3D`.
  - **`hud_overlay.rs`:** `egui`-independent `HudOverlay3D` (`crosshair`, `hitmarker`, `meter_bar`, `ammo_counter`, `world_prompt` via `project_hud_marker`/`world_to_screen`, `HudBannerKind::{Paused, GameOver, Victory}`, validated `OverlayQuad` output).
  - **`tests/play_restart_soak.rs`:** `PlaySession3D` `20×` consecutive start/stop/restart soak test confirming zero leaks/drift/panics.
- **Redesigned `luxury-editor` UI (`apps/editor/src/ui/*`) on pure `egui 0.35.0` + `CommandGateway` + `Undo` (zero new dependencies):**
  - Neutral graphite 4-tier theme (`ui/theme.rs`) with unified axis colors (`X=#E05252`, `Y=#5CC25A`, `Z=#4C8DFF`), `>= 24 px` interactive heights, DPI scaling, and `fade_in(false)` floating viewport HUD pills + RGB axis orientation triad (`ui/viewport_hud.rs`).
  - Top toolbar (`ui/toolbar.rs`) with `Schema vN`, dirty dot, `Undo`/`Redo`/`Save`, `Play`/`Pause`/`Step`/`Stop`, `Select [Q]`/`Move [W]`/`Rotate [E]`/`Scale [R]`, `World`/`Local` space toggle, `Snap`, backend badge, `Ctrl+K` palette trigger, and panel toggles.
  - Dockable Outliner (`ui/outliner.rs`) with live search, `All`/`3D`/`2D` filter, type badges (`[CHR]`/`[MSH]`/`[DYN]`/`[BOX]`/`[E]`), 2D parent tree indentation, and inline `F2` / double-click rename.
  - Inspector (`ui/inspector.rs`) with collapsible `Transform` & `Collider & Body` sections, colored X/Y/Z `DragValue` chips, Reset buttons, SI Physics controls (Schema 10), and **`DragUndoCoalescer`** (`ui/drag_undo.rs`) emitting 1 Undo step per drag gesture.
  - Tabbed bottom drawer (`ui/browser.rs`, `ui/console.rs`) hosting `Content Browser` (asset filter + `.gltf`/world brushes/budget audit), `Console` (`Info`/`Warn`/`Error` ring with copy/clear/entity jump), and `Stats` (live FPS/ms/backend/bodies/revision).
  - Fuzzy `Ctrl+K`/`Ctrl+P` Command Palette (`ui/command_palette.rs`), pure shortcut dispatcher (`ui/shortcuts.rs`), and dependency-free user-settings layout persistence (`ui/layout.rs`, `%APPDATA%\LuxuryEngine\editor-layout.json` / XDG config — never inside install or project dirs).
  - Extended `EditorCamera` (`viewport_cam.rs`) with `MMB` orbit, `Shift+MMB` pan, and scroll-wheel fly speed while `RMB` is held; extended `picking3d.rs` with `GizmoMode::Select` and `GizmoSpace`.
  - Added 6 headless unit tests (`ui/tests.rs`) and HD/DPI offscreen GPU render test (`gpu.rs`).

### Changed
- Decomposed `apps/editor/src/ui.rs` (`975` lines) into 14 focused modules under `apps/editor/src/ui/` (all `<= 594` total / `<= 566` prod lines; `mod.rs` `509` prod, `apply.rs` `284` prod).

### Fixed
- **`crates/luxury-scene/tests/owner_lock.rs` Windows temp-dir collision flake:** added `AtomicUsize` sequence counter to `fixture()` temp path (`50/50` passing iterations).

## [0.1.0-rc3] — 2026-12-22

Supersedes `v0.1.0-rc2` with security patches for `serde_json`, un-yanked `serde`/`pin-project-lite`, and a `1.5x–2.4x` early-Z fix in `SceneMain`.

### Security
- **Patched 3 RustSec CVEs in `serde_json` (`=1.0.154 -> =1.0.157`):** closed `RUSTSEC-2026-0650`, `RUSTSEC-2026-0659`, and `RUSTSEC-2026-0649`.
- **Un-yanked dependencies:** bumped `serde` / `serde_core` / `serde_derive` (`=1.0.229 -> =1.0.230`) and `pin-project-lite` (`0.2.18 -> 0.2.19`), targeted 5-package `Cargo.lock` diff.
- Updated `docs/architecture/THIRD_PARTY_NOTICES.md` from offline `cargo metadata` (`20` direct / `205` external crates).
- Narrowed `.github/workflows/audit.yml` to `cargo audit --deny warnings --ignore RUSTSEC-2026-0543` (unfixable transitive `chrono 0.4.45` via `rmcp 3.11.0` / `schemars 1.2.3`).

### Fixed
- **Early-Z occluder sorting regression (`1.5x–2.4x` in `SceneMain`):** replaced the broken boolean `is_occluder = vol >= 2.0 || max_dim >= 3.0` (which treated all `4 964` small boxes at `7.13 m³` as occluders and drew them before the `16` real walls at `geometry_id = 900`) with shared 3-tier `passes::occluder_sort_rank` (`cache/passes.rs`, `cache/resources.rs`, `cache/bindless.rs`, unit test `occluder_sort_rank_orders_walls_before_small_boxes`). `res_4k_4x`: Vk `13.271 -> 6.632 ms` (`Group 1: 6.509 ms`, `153.6 FPS`), DX12 `21.005 -> 8.688 ms` (`Group 1: 8.438 ms`, `118.5 FPS`); `tier3_5k_720p`: Vk `2.394 -> 1.603 ms`, DX12 `3.748 -> 1.900 ms`; `tier3_5k_1080p`: Vk `4.450 -> 2.316 ms`, DX12 `6.427 -> 3.130 ms`; `tier4_10k_720p`: Vk `3.373 -> 2.164 ms`, DX12 `5.683 -> 2.933 ms`; `dyn_storm_16k`: Vk `3.205 -> 2.173 ms`, DX12 `4.970 -> 2.734 ms`.
- **`ssao.wgsl` half-res integer alignment & `ssao_upsample.wgsl` sigma tuning:** fixed IEEE-754 boundary truncation where half-res texel centers landed on exact integer boundaries of the full-res depth texture (shifting normals, hash, and center samples by 1 pixel), and tightened `sigma_z` from `max(0.08, z * 0.03)` to `max(0.008, z * 0.003)`. In `ssao_diff_gpu`: `mae` `3.6743 -> 0.1873` (`19.6x`), `non_edge_mae` `3.5632 -> 0.0844`, `bias` `-1.5470 -> +0.0082`, `psnr_db` `31.88 -> 44.32 dB`, `edge_mae` `8.6266 -> 5.0811` (`96.6%` exact-zero pixels); `half_res_ssao` remains opt-in (`false`).
- **`task_graph::dag_runs_concurrent_readers_in_parallel_and_serializes_writer`:** replaced flaky `thread::sleep` synchronization with a deterministic timeout-guarded `Condvar` rendezvous (`100/100` passing iterations).

### Added
- **`stress_bench --no-bindless` flag** (`crates/luxury-render/examples/stress_bench/main.rs`) for reproducible A/B testing between bindless and classic `Group 1` paths.
- **GitHub Security CI & Dependabot:** added `.github/workflows/audit.yml` (`cargo audit --deny warnings` via checksum-verified `taiki-e/install-action@v2.91.5`) and `.github/dependabot.yml` (weekly `cargo` and `github-actions` updates).
- **`tools/check-docs.ps1` gitignored-link guard:** rejects local Markdown links targeting paths matched by `git check-ignore` (UTF-8 LF stdin via `ProcessStartInfo`, PS 5.1 compatible) when inside a Git checkout.

### Changed
- `tools/release-rc.ps1` now records the real `git rev-parse HEAD` commit SHA in `build-manifest.json` when inside a Git checkout (fallback: `NO_GIT`).
- Upgraded `.github/workflows/ci.yml` actions to `actions/checkout@v7.0.1` (Node.js 24 native), `dtolnay/rust-toolchain@v1`, and `Swatinem/rust-cache@v2.9.3`.
- Removed 8 verified-empty legacy directories under `crates/` (`luxury-audio`, `luxury-ecs`, `luxury-editor`, `luxury-input`, `luxury-math`, `luxury-physics`, `luxury-scripting`, `luxury-ui`).
- Captured clean `[IDLE]` (`nvidia-smi: 0%` before and after) Wave 4 GPU matrix on RTX 3060 (`mat_1024`: `1.743 / 2.697 ms`, `skin_1000`: `2.738 / 2.957 ms`, `res_4k_4x -> half_ssao`: `13.519 -> 11.295 ms` Vk / `17.802 -> 17.542 ms` DX12 prior to the early-Z fix).

## [0.1.0-rc2] — 2026-12-21

### Added
- **Capability-gated Bindless Material Table** (`crates/luxury-render/src/cache/bindless.rs`, `mesh_bindless.wgsl`): `binding_array<texture_2d<f32>, 2048>` + `GpuBindlessMaterial` SSBO (`64 B`, `#[repr(C)]`), `material_idx` propagated via `gpu_cull.wgsl` (`draw_meta.w` -> `out_mat_indices`), explicit `textureSampleGrad`, automatic fallback to classic `Group 1`, and `mat_1024` benchmark tier. `mat_64 / mat_256 / mat_1024` collapse to `draws=4, indirect=4, pipes=5, bgs=7`.
- **Cross-bilateral depth-aware `half_res_ssao` upsample** (`crates/luxury-render/src/ssao_upsample.wgsl`): fast projective depth linearization with 2x2 depth-aware weights and nearest-depth fallback (`ssao_diff_gpu` passes on Vulkan & DX12; remains opt-in `false` by default because `edge_mae ~8.63 > 3.0`).
- **SSBO `BoneMat3x4` instanced skinning** (`48 B` matrices, `-25%` upload/VRAM, unified SSBO atlas, `skin_1000` tier): `skin_100 / 500 / 1000` batch into `draws=8, bgs=10`.
- **Dense `World3D` storage and cached BVH** (`crates/luxury-runtime/src/world3d/body_table.rs`, `solver_pgs.rs`, `solver_broadphase.rs`): eliminated `BTreeMap` copy-out/write-back in `step_world_post_character`, unified `SpatialIndex` onto `solver_scratch.bvh` with O(N) early-abort in `sync_bvh`, added `global_min_he` CCD early-out, parallel BVH broadphase for `>= 1 024` bodies, and `10 000`-body `cpu_scaling` tier (`5k`: `148.09 -> 12.09 -> 4.30 ms`, `10k`: `6.64 ms`).
- **Open-source repository infrastructure:** `.gitignore`, `.gitattributes`, Windows CI workflow (`.github/workflows/ci.yml`), issue/PR templates, `SECURITY.md`, `CHANGELOG.md`, and bilingual `README.md` (EN) / `README.ru.md` (RU).

### Changed
- Decomposed monoliths: `mesh.rs` -> `mesh/{mod,material,lighting,frustum}.rs`; `cache/encode.rs` -> `cache/{encode,prepass_encode,post_encode}.rs`; `world3d/solver.rs` -> `solver.rs` + `solver_pgs.rs` + `solver_broadphase.rs`.
- Gated `JobPool::parallel_map_into` with `effective_grain = min_grain.max(32_768)` to avoid Windows thread-spawn overhead on small slices (`16k`: `0.40x -> 0.96-1.11x`).
- Synchronized documentation to `12` workspace members, `Schema 1..=11`, `11` read-only MCP tools, and Windows x64 (`Vulkan > DX12`).
- Sanitized local user paths out of `tools/run-3d-suite.ps1`, `docs/project/STATUS.md`, and `.agents/skills/luxury-engine/SKILL.md`.

### Fixed
- Fixed pre-existing `half_res_ssao` UV bug in `mesh.wgsl:342` (and `mesh_bindless.wgsl:284`) where full-res `in.position.xy` was divided by half-res `textureDimensions(screen_ao_texture)`.
- Fixed `mesh_bindless.wgsl` unshadowed `fs_main` pipeline-layout reference by moving `directional_visibility` into `fs_shadowed`.
- Aligned `ssao.wgsl:62` hash to `floor(in.uv * vec2<f32>(dim))`.

### Verification (`0.1.0-rc2` artifacts in `dist/`, not committed to Git)
- `./tools/build.ps1 -Action verify` (12 crates, `fmt --check`, `clippy -D warnings`, `luxury-headless`): PASS.
- `test-archive.ps1` (Vulkan): `PassedCases=6` (including 3 tamper/missing-file refusals).
- `test-package.ps1` (relocated Unicode+spaces temp): Headless `17/17`, Vulkan `22/22`, DX12 `22/22`.
- `luxury-render --lib -- --ignored` (`12/12`), `ssao_diff_gpu`, `openworld_gpu`, `run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites`: PASS.

## [0.1.0-rc1] — 2026-12-20

### Added
- Versioned Windows x64 RC packaging (`tools/release-rc.ps1`), separated user archive and PDB symbols zip, `build-manifest.json`, `SHA256SUMS.txt`, and `docs/project/RELEASE_NOTES_0.1.0-rc1.md`.
- Flagship 8-vector `stress_bench` / `cpu_scaling` suite with `adapter.limits()` checks, VRAM budget guard, and `overload_cliffs` (`8/8` PASS on Vulkan & DX12).
- Offline security audit (M8.4) and adversarial test suites across `luxury-assets`, `luxury-scene`, and `luxury-player` (`--mcp-stdio`).
- Named inventory of all `20` direct external crates (`205` Windows closure) in [docs/architecture/THIRD_PARTY_NOTICES.md](docs/architecture/THIRD_PARTY_NOTICES.md).
- End-to-end scene schema migration (`1..=10 -> 11`) with atomic `.bak` backup (`--migrate-project` and editor `Upgrade -> v11`).
- Package fault and NTFS Deny-Write ACL read-only install matrix in `tools/test-package.ps1`.

### Fixed
- Hardened glTF relative URI checks (`check_relative_uri`) against Windows escapes (`\`, drive/root/UNC/ADS, reserved names, trailing `.`/` `).
- Removed raw `std::fs` fallback in `luxury-scene` after capability-scoped glTF loading.
- Added `validate_relative_path` pre-check in `luxury-scene/src/cook.rs`.
- Added path context to `load_project` / `capability::load_with_saver` errors.
- Fixed `UndoOp::RestoreScene3D` to restore `before_schema_version` (preventing lingering `dirty=true` after undoing schema-bumping edits).
