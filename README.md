<div align="center">

# LuxuryEngine

**A focused, memory-safe 3D desktop game engine written in pure Rust.**

![Rust 1.99](https://img.shields.io/badge/Rust-1.99.0-dea584?logo=rust&logoColor=white)
![Edition 2024](https://img.shields.io/badge/edition-2024-3178c6)
![Unsafe forbid](https://img.shields.io/badge/unsafe-forbid-2ea44f)
![Platform Windows x64](https://img.shields.io/badge/platform-Windows%20x64-0078d4)
![Backends Vulkan | DX12](https://img.shields.io/badge/backends-Vulkan%20%7C%20DX12-6e40c9)
[![CI](https://github.com/GofMan5/LuxuryEngine/actions/workflows/ci.yml/badge.svg)](https://github.com/GofMan5/LuxuryEngine/actions/workflows/ci.yml)
[![Security Audit](https://github.com/GofMan5/LuxuryEngine/actions/workflows/audit.yml/badge.svg)](https://github.com/GofMan5/LuxuryEngine/actions/workflows/audit.yml)
![License MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)
![Release 0.1.0](https://img.shields.io/badge/release-0.1.0-2ea44f)

**English** | [Русский](README.ru.md)

</div>

LuxuryEngine targets a clear 1.0 goal: **an external team can build, edit, package, and ship a small 3D game on Windows x64** (`Vulkan` prioritized, `DX12` automatic fallback per [ADR-022](docs/architecture/ADR.md)). It includes a standalone player, an `egui`-based 3D editor, a headless authoritative UDP server, and a read-only MCP `2025-11-25` server for AI tooling.

**Explicit non-goals for 1.0:** Not an Unreal Engine feature clone, no C++ core, no custom RHI/allocator/async executor, no plugin ABI, and no Linux/mobile/web/console release gates. The existing 2D foundation is preserved as non-gating post-1.0 scope ([ADR-023](docs/architecture/ADR.md)).

> **Status:** Stable `Latest`: `0.1.0` ([RELEASE_NOTES_0.1.0.md](docs/project/RELEASE_NOTES_0.1.0.md)) · Preview prerelease: `0.2.0-rc1` ([RELEASE_NOTES_0.2.0-rc1.md](docs/project/RELEASE_NOTES_0.2.0-rc1.md)). Unsigned Windows x64 builds (`publish = false`). Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE). Strict `cargo audit --deny warnings` with zero exceptions.

<p align="center">
  <img src="docs/media/editor-1280x720.png" alt="LuxuryEngine 3D Editor (1280x720, Vulkan)" width="960" />
</p>

<p align="center">
  <img src="docs/media/quiet-bay-beacon-960x540.png" alt="Quiet Bay Beacon — Schema 11 Terrain, Water & Story Sidecar (Vulkan)" width="32%" />
  &nbsp;
  <img src="docs/media/character-gym-960x540.png" alt="Character Test Gym — 2-Bone Foot IK & Rigged Humanoid (Vulkan)" width="32%" />
  &nbsp;
  <img src="docs/media/first-fps-slice-960x540.png" alt="First FPS Vertical Slice — NavMesh Rigged Enemies, Sculta Cover & Waves (Vulkan)" width="32%" />
</p>

## Playable Demos

```powershell
# 1. Quiet Bay Beacon (Schema 11 island, CDLOD terrain, Gerstner water, story.json quests)
cargo run --release --offline --locked -p luxury-player -- --project games\quiet-bay-beacon --backend vulkan --quality cinematic

# 2. Character Test Gym (Blender 5.3.1 humanoid, locomotion, 2-bone Foot IK, ragdoll: I / T / G / R)
cargo run --release --offline --locked -p luxury-player -- --project games\character-gym --backend vulkan

# 3. First FPS Vertical Slice (NavMesh rigged enemies, 3 waves, Sculta cover, spatial .wav SFX)
cargo run --release --offline --locked -p luxury-player --example first_fps_slice -- --backend vulkan
```

---

## Architecture

```mermaid
flowchart TD
    Core["luxury-core (std-only)\nFixedClock · JobPool · TaskGraph · Arenas · Profiler · Crash"]
    Assets["luxury-assets\nglTF 2.0 · PNG · WAV · mesh_opt · LUXPAK01"]
    Scene["luxury-scene\nSchema 1..=11 · migrate.rs · CommandGateway · cap-std"]
    Render["luxury-render (wgpu 30.0.2)\nVulkan > DX12 · RenderGraph · Clustered+ · Bindless · CSM · Hi-Z"]
    Net["luxury-net\nUDP · delta AOI · prediction · lag-comp · anti-cheat"]
    Runtime["luxury-runtime (hecs 0.11.4)\nWorld3D · BodyTable · DynamicBvh · PGS · Nav/ORCA · Audio2"]
    Mcp["luxury-mcp (rmcp 3.16.0)\n11 read-only MCP 2025-11-25 stdio tools"]
    Player["apps/player\nStandalone 3D/2D player · CLI · --mcp-stdio"]
    Editor["apps/editor\negui 3D/2D editor · PlaySession3D · export"]
    Server["apps/server\nHeadless authoritative UDP server"]

    Core --> Scene
    Core --> Runtime
    Assets --> Scene
    Scene --> Runtime
    Render --> Runtime
    Core --> Net
    Scene --> Net
    Runtime --> Net
    Scene --> Mcp
    Core --> Player
    Scene --> Player
    Render --> Player
    Runtime --> Player
    Net --> Player
    Mcp --> Player
    Core --> Editor
    Scene --> Editor
    Render --> Editor
    Runtime --> Editor
    Mcp --> Editor
    Core --> Server
    Scene --> Server
    Runtime --> Server
    Net --> Server
```

**Core invariants:**
- `[workspace.lints.rust] unsafe_code = "forbid"` across all 12 workspace members; zero `unwrap()` / `expect()` / `todo!()` / `unimplemented!()` / `panic!()` in production `runtime`/`render` paths.
- `luxury-core` is strictly `std`-only (no GPU, window, ECS, editor, MCP, or OS APIs).
- `luxury-runtime` never depends on the editor or MCP; `luxury-render` never depends on `luxury-scene`, `luxury-runtime`, `egui`, or filesystem I/O.
- Authoring state (`CommandGateway` with exclusive `ProjectOwner` lock, revisions, idempotency, atomic `.bak` saves) is strictly isolated from play-mode snapshots.
- Anti-monolith budget: ~600 prod lines target, 1000 prod lines hard ceiling per module; no `include!`, no `pub use module::*;`.

---

## Capabilities

- **Rendering (`luxury-render`, `wgpu 29.0.4`):**
  - `RenderGraph` with dead-pass culling, transient aliasing, and non-blocking 3-slot `GpuTimestampProfiler`.
  - 4-cascade CSM shadows (amortized far cascades `C2`/`C3`), Clustered Forward+ (`16×9×24` froxels, up to `1 024` lights with `prioritize_local_lights`).
  - GPU 6-plane frustum + Hi-Z occlusion culling with `draw_indexed_indirect`.
  - **Capability-gated Bindless Material Table** (`binding_array<texture_2d<f32>, 2048>` + `64 B` `#[repr(C)]` Material SSBO, explicit `textureSampleGrad`, automatic fallback to classic `Group 1`).
  - **SSBO `BoneMat3x4` instanced skinning** (`48 B` matrices, `-25%` upload/VRAM, unified atlas batching).
  - CDLOD GPU terrain, GPU foliage scatter, octahedral impostor baker, 4-octave Gerstner water, day/night atmosphere + 2.5D FBM clouds, Froxel `80×45×32` volumetric fog.
  - Halton `(2,3)` motion-reprojected TAA, HDR/ACES/Bloom, RCAS sharpening, SSAO + contact shadows (opt-in `half_res_ssao` with cross-bilateral depth-aware upsample).
- **Simulation & CPU (`luxury-runtime`, `luxury-core`):**
  - Dense `BodyTable` storage (no `BTreeMap` in the hot tick), cached `DynamicBvh` with O(N) early-abort before rebuild, parallel BVH broadphase (`>= 1 024` bodies), `global_min_he` CCD early-out, 6-DOF PGS solver with island sleep/wake.
  - `JobPool` (`parallel_for`, `parallel_map`, `parallel_map_arc`, `parallel_map_into`), DAG `TaskGraph`, `SlotArena` / `ByteArena` / `ScratchPool`, `ProfilerTimeline` (Perfetto JSON export on `F9`), crash event ring with PII redaction.
  - SI ballistics, raycast vehicles, ragdolls, 6-DOF joints, chunked NavMesh + A* + ORCA, `SpatialAudioEngine2`, `FloatingOrigin` + `64×64 m` streaming, `AnimGraph` + IK.
- **Scenes, Assets & Migration (`luxury-scene`, `luxury-assets`):**
  - Versioned `Schema 1..=11` with atomic migration `1..=10 → 11` and `.bak` backups (`--migrate-project` CLI and editor `Upgrade → v11`). Future versions are rejected without modifying disk.
  - Bounded glTF 2.0 (static + skins + `LINEAR`/`STEP`/`CUBICSPLINE` clips + smallest-3 `i16` rotation compression), pure-Rust `.wav`, `mesh_opt`, `LUXPAK01` streaming archive, `LUXCOOK1` v3 cook cache.
- **MCP Security (`luxury-mcp`):**
  - `luxury-player --mcp-stdio --project <root>` exposes **11** read-only MCP `2025-11-25` tools (`host.info`, `scene.list`, `scene3d.list`, `entity.get`, `assets.list`, `diagnostics.start`, `jobs.get`, `jobs.cancel`, `scene.audit`, `terrain.sample_height`, `playtest.audit`).
  - Zero arbitrary shell, eval, install, or network tools. `cap-std` / `cap-fs-ext` handle-relative I/O blocks `../`, `..\`, absolute/UNC/device paths, NTFS ADS, reserved names, trailing dots/spaces, and symlink/reparse escapes. Prompt-injection strings remain inert data. See [SECURITY.md](SECURITY.md) and [docs/mcp/SECURITY.md](docs/mcp/SECURITY.md).
- **Authoring & Networking:**
  - `apps/editor`: `egui 0.35.0` 3D/2D editor with free-fly/orbit camera, gizmos, SI physics inspector, live terrain/foliage/water viewport, transactional `SetTerrain3D` sculpting, asset browser, standalone ZIP export, and `PlaySession3D`.
  - `luxury-net` & `apps/server`: pure-Rust authoritative UDP server (`30/60 Hz`), spatial AOI delta snapshots, client prediction/reconciliation, lag-comp hitbox history, anti-cheat clamping/kick.

---

## Benchmarks (`RTX 3060`, driver `621.47`, `12` hw threads, `--release`)

All measurements are taken directly on a local **NVIDIA GeForce RTX 3060** (12 hardware threads, `lto = "thin"`, zero DWM `acquire_ms` in `stress_bench`). The Wave 4 post-`rc2` GPU matrix below was captured cleanly at **`[IDLE]`** (`nvidia-smi: 0%` before and after, `38.5–111.1 W`, `48–65 °C`).

### CPU Scaling (`cpu_scaling`, `--release`, `12T`)

| Benchmark | Wave 2 | Wave 3 | Wave 4 | Notes |
|---|---:|---:|---:|---|
| `world3d_tick` (200 bodies) | `0.787 ms` | `0.434 ms` | **`0.318 ms`** | `-26.7%` vs W3 |
| `world3d_tick` (500 bodies) | `2.220 ms` | `1.214 ms` | **`0.826 ms`** | `-32.0%` vs W3 |
| `world3d_tick` (1 000 bodies) | `5.895 ms` | `2.452 ms` | **`1.799 ms`** | `-26.6%` vs W3 |
| `world3d_tick` (2 000 bodies) | `25.269 ms` | `4.801 ms` | **`1.825 ms`** | `2.63×` vs W3 |
| `world3d_tick` (5 000 bodies) | `148.092 ms` | `12.086 ms` | **`4.297 ms`** | **`34.46×` vs W2** |
| `world3d_tick` (10 000 bodies) | — | — | **`6.641 ms`** | `query_aabb 0.003–0.005 ms` |
| `parallel_for_cull_64k` | — | `1.738 → 0.234 ms` | — | **`7.42× @ 12T`** (`61.9%` eff) |
| `parallel_map_arc_64k` | — | `0.672 → 0.172 ms` | — | **`3.92× @ 12T`** |
| `parallel_map_into_16k` | — | `0.427 ms (0.40×)` | `0.177–0.185 ms` | `0.96–1.11×` (grain-gated) |
| `parallel_map_into_64k` | — | — | `0.524 ms` | `1.36× @ 12T` |

### GPU Roofline & Stress Matrix (`stress_bench`, `1280×720` unless noted, `[IDLE]`)

| Vector | Scale | Vulkan (`total_frame_ms`) | DX12 (`total_frame_ms`) | Counters |
|---|---|---:|---:|---|
| `tier1_50` | 50 inst, 4 lights | `0.440 ms` (`cpu 0.551`) | `0.480 ms` (`cpu 0.839`) | `d=8 ind=5 p=7 bg=15` |
| `tier2_1k` | 1 000 inst, 128 lights | `1.157 ms` (`cpu 0.749`) | `1.644 ms` (`cpu 1.506`) | `d=24 ind=5 p=7 bg=19` |
| `tier3_5k_720p` | 5 000 inst, 512 lights, ultra | `1.603 ms` (`cpu 1.504`) | `1.900 ms` (`cpu 2.593`) | `d=24 ind=5 p=7 bg=19` |
| `tier3_5k_1080p` | 1920×1080, 5 000 inst, 512 lights | `2.316 ms` (`cpu 1.515`) | `3.130 ms` (`cpu 3.387`) | `d=24 ind=5 p=7 bg=19` |
| `tier4_10k_720p` | 10 000 inst, 1 024 lights, ultra | `2.164 ms` (`cpu 1.778`) | `2.933 ms` (`cpu 2.999`) | `d=24 ind=5 p=7 bg=19` |
| `mat_64` | 5 000 inst, 64 PBR mats | `1.984 ms` (`cpu 1.571`) | `2.456 ms` (`cpu 1.654`) | `d=4 ind=4 p=5 bg=7` |
| `mat_256` | 5 000 inst, 256 PBR mats | `1.964 ms` (`cpu 1.404`) | `2.767 ms` (`cpu 2.674`) | `d=4 ind=4 p=5 bg=7` |
| `mat_1024` | 5 000 inst, 1 024 PBR mats | `1.932 ms` (`cpu 1.606`) | `2.697 ms` (`cpu 1.694`) | `d=4 ind=4 p=5 bg=7` |
| `skin_100` | 100×64 bones, 51.2k tris | `0.721 ms` (`cpu 0.766`) | `0.853 ms` (`cpu 0.717`) | `d=8 bg=10` |
| `skin_500` | 500×64 bones, 256k tris | `1.866 ms` (`cpu 1.302`) | `2.256 ms` (`cpu 1.021`) | `d=8 bg=10` |
| `skin_1000` | 1 000×64 bones, 512k tris | `2.738 ms` (`cpu 1.970`) | `2.957 ms` (`cpu 1.723`) | `d=8 bg=10` |
| `dyn_storm_10k` | 10 000 moving objects | `2.137 ms` (`cpu 1.673`) | `3.953 ms` (`cpu 1.924`) | `d=4 ind=5 p=5 bg=7` |
| `dyn_storm_16k` | 16 384 moving objects | `2.173 ms` (`cpu 2.321`) | `2.734 ms` (`cpu 2.799`) | `d=4 ind=5 p=5 bg=7` |
| `highpoly_1m` | 0.97M tris, 4-CSM + Hi-Z | `1.459 ms` (`cpu 0.691`) | `1.476 ms` (`cpu 1.046`) | `d=4 ind=5 p=5 bg=7` |
| `highpoly_5m` | 4.97M tris, 4-CSM + Hi-Z | `4.765 ms` (`cpu 0.808`) | `6.540 ms` (`cpu 1.070`) | `d=4 ind=5 p=5 bg=7` |
| `highpoly_10m` | 9.97M tris, 4-CSM + Hi-Z | `9.589 ms` (`104.3 FPS`) | `12.018 ms` (`cpu 1.270`) | `d=4 ind=5 p=5 bg=7` |
| `res_4k_4x` | 3840×2160, 4× MSAA | `6.632 ms` (`150.8 FPS`, `Group 1: 6.509`) | `8.688 ms` (`115.1 FPS`, `Group 1: 8.438`) | `SSAO 1.210 / 1.005` |
| `res_4k_4x_half_ssao` | 3840×2160, opt-in bilateral | `6.355 ms` (`157.4 FPS`) | `8.408 ms` (`118.9 FPS`) | `SSAO+Up 0.761 / 0.503` |
| `overdraw_1024` | 1 024 lights + 4 096 particles | `3.615 ms` (`276.6 FPS`) | `4.668 ms` (`cpu 1.255`) | `d=4 ind=4 p=5 bg=7` |
| `overload_cliffs` | 8 overload + recovery checks | **`8/8 PASS`** | **`8/8 PASS`** | — |

Full raw measurements and methodology: [docs/project/STATUS.md](docs/project/STATUS.md) and [docs/project/RELEASE_NOTES_0.1.0.md](docs/project/RELEASE_NOTES_0.1.0.md).

---

## Quick Start

**Requirements:** Windows x64, Rust `1.99.0` (`rustfmt`, `clippy`), MSVC build tools, PowerShell 5.1+ (or `pwsh` 7+).

```powershell
# Full offline workspace verification (fmt, check, clippy -D warnings, tests, headless smoke)
./tools/build.ps1 -Action verify

# Minimal headless timing smoke (no GPU/window)
./tools/build.ps1 -Action run

# Measure local target/ cache size (8 GiB warn / 12 GiB stop)
./tools/build.ps1 -Action report

# Validate docs and JSON blocks
./tools/check-docs.ps1
```

**Player, editor, and read-only MCP:**

```powershell
./tools/build.ps1 -Action build -Package luxury-player
./target/debug/luxury-player.exe --validate-project ./samples/gltf-walk-project
./target/debug/luxury-player.exe --query-project ./samples/gltf-walk-project --offset 0 --limit 50
./target/debug/luxury-player.exe --migrate-project --project <temp-copy-of-project>
./target/debug/luxury-player.exe --mcp-stdio --project ./samples/gltf-walk-project

./tools/build.ps1 -Action build -Package luxury-editor
./target/debug/luxury-editor.exe --project ./samples/gltf-walk-project
```

**Hardware GPU suites and release benchmarks:**

```powershell
./tools/run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites
cargo test --offline --locked -p luxury-render --lib -- --ignored --test-threads=1
cargo test --offline --locked -p luxury-render --test ssao_diff_gpu -- --ignored --test-threads=1
cargo test --offline --locked -p luxury-player --test openworld_gpu -- --ignored --test-threads=1

cargo run --release --offline --locked -p luxury-render --example stress_bench -- --backend vulkan --tier all
cargo run --release --offline --locked -p luxury-runtime --example cpu_scaling
```

**Release candidate bundle (stored in `dist/`, not committed to Git):**

```powershell
./tools/release-rc.ps1 -Label 0.1.0
$lockSha = (Get-FileHash -LiteralPath 'Cargo.lock' -Algorithm SHA256).Hash.ToLowerInvariant()
./tools/test-archive.ps1 -ArchivePath ./dist/LuxuryEngine-0.1.0-windows-x64/LuxuryEngine-0.1.0-windows-x64.zip -ExpectedLockSha256 $lockSha -RequireCollect -NativeCollect -RequireWalk3D -NativeWalk3D -Backend vulkan
./tools/test-package.ps1 -PackageDirectory <extracted-dir> -Backend vulkan -RequireCollect -NativeCollect -RequireWalk3D -NativeWalk3D -NoAudio
```

---

## Workspace Structure (12 Members)

| Path | Role |
|---|---|
| [crates/luxury-core](crates/luxury-core/src/lib.rs) | `std`-only fixed timestep, `SlotArena`/`ByteArena`/`ScratchPool`, `JobPool`, `TaskGraph`, `ProfilerTimeline`, `crash` |
| [crates/luxury-assets](crates/luxury-assets/src/lib.rs) | Bounded glTF 2.0, PNG, PCM `.wav`, `mesh_opt`, `LUXPAK01`, URI traversal hardening |
| [crates/luxury-scene](crates/luxury-scene/src/lib.rs) | `Schema 1..=11`, validation, `migrate.rs`, `CommandGateway`, `ProjectOwner`, `cap-std` I/O, `LUXCOOK1` v3 |
| [crates/luxury-render](crates/luxury-render/src/lib.rs) | `wgpu 29.0.4` (Vulkan > DX12), `cache/{bindless,encode,prepass_encode,post_encode,targets,resources,init,pipelines,warmup,mipmaps}.rs`, CSM, Hi-Z, Clustered+, Terrain, Foliage, Water, Fog, TAA/RCAS, SSAO |
| [crates/luxury-runtime](crates/luxury-runtime/src/lib.rs) | `hecs 0.11.2`, `World3D` (`BodyTable`, cached `DynamicBvh`, `solver`, `solver_pgs`, `solver_broadphase`), `AnimGraph`/IK, Nav/ORCA, `SpatialAudioEngine2`, `PlaySession3D`, 2D foundation |
| [crates/luxury-mcp](crates/luxury-mcp/src/host/mod.rs) | Read-only MCP `2025-11-25` stdio server (`rmcp 3.11.0`, **11** tools) |
| [crates/luxury-net](crates/luxury-net/src/lib.rs) | UDP transport, delta AOI replication, client prediction, lag-comp, anti-cheat |
| [apps/player](apps/player/src/main.rs) | Standalone 3D/2D runtime player, CLI, `--mcp-stdio`, `--migrate-project`, `BenchRecorder` |
| [apps/editor](apps/editor/src/main.rs) | Desktop 3D/2D editor (`egui 0.35.0`), world tools, physics inspector, export |
| [apps/server](apps/server/src/main.rs) | Headless authoritative UDP server |
| [examples/headless](examples/headless/src/main.rs) | Minimal 11-tick headless bootstrap |
| [examples/game_sdk_template](examples/game_sdk_template/src/main.rs) | External 3D game template over `GameHooks3D` |

---

## Status, Known Limits & Roadmap

**Verified on `0.1.0`:**
- `./tools/build.ps1 -Action verify` (12 crates, `fmt`, `clippy -D warnings`, tests, `luxury-headless`): **PASS**.
- `run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites`, `luxury-render` (`12/12`), `ssao_diff_gpu`, `openworld_gpu`: **PASS** on Vulkan and DX12.
- `cargo-audit` Security CI: `serde_json` CVEs (`RUSTSEC-2026-0650/0659/0649`) patched (`=1.0.157`), yanked `serde`/`pin-project-lite` bumped; narrow exception for unfixable transitive `chrono 0.4.45` (`RUSTSEC-2026-0543`).

**Known limits:**
- `half_res_ssao` remains opt-in (`false` by default): after fixing integer texel-center alignment in `ssao.wgsl` and tightening `sigma_z` in `ssao_upsample.wgsl`, `ssao_diff_gpu` reports `mae=0.19`, `psnr_db=44.3 dB`, `non_edge_mae=0.08`, `edge_mae=5.08` (`96.6%` exact-zero pixels, `-46%` SSAO time at 4K), still above the `<= 3.0` auto-enable threshold.
- Windowed `p95`/`p99` frame times on Windows in `Immediate`/`Mailbox` modes are dominated by DWM `acquire_ms`.
- `world3d_tick` at `1 000` bodies (`1.799 ms`) pays small `std::thread::scope` overhead for parallel BVH broadphase; `2k–10k` bodies scale cleanly (`1.825 / 4.297 / 6.641 ms`).

**Open external gates before 1.0:**
- Code signing certificate and publisher license approval.
- Manual 15/30-minute interactive session (keyboard/mouse, live audio, Windows screen reader).
- Clean external Windows x64 machine validation.

Documentation: [ROADMAP](docs/project/ROADMAP.md) · [STATUS](docs/project/STATUS.md) · [QUALITY](docs/project/QUALITY.md) · [ARCHITECTURE](docs/architecture/ARCHITECTURE.md) · [ADR](docs/architecture/ADR.md) · [QUICKSTART](docs/dev/QUICKSTART.md) · [BUILD](docs/dev/BUILD.md) · [MCP SPEC](docs/mcp/SPEC.md) · [CHANGELOG](CHANGELOG.md) · [CONTRIBUTING](CONTRIBUTING.md) · [SECURITY](SECURITY.md) · [THIRD_PARTY_NOTICES](docs/architecture/THIRD_PARTY_NOTICES.md).

---

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option. Copyright (c) 2026 GofMan5.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

See [docs/architecture/THIRD_PARTY_NOTICES.md](docs/architecture/THIRD_PARTY_NOTICES.md) for the verified offline inventory of all **20** direct external crates (**205** Windows closure packages). Release archives (`0.1.0-rc*`) are unsigned; `SHA256SUMS.txt` verifies integrity only.
