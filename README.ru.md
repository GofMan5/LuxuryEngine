<div align="center">

# LuxuryEngine

**Фокусный memory-safe 3D desktop-движок на чистом Rust.**

![Rust 1.99](https://img.shields.io/badge/Rust-1.99.0-dea584?logo=rust&logoColor=white)
![Edition 2024](https://img.shields.io/badge/edition-2024-3178c6)
![Unsafe forbid](https://img.shields.io/badge/unsafe-forbid-2ea44f)
![Platform Windows x64](https://img.shields.io/badge/platform-Windows%20x64-0078d4)
![Backends Vulkan | DX12](https://img.shields.io/badge/backends-Vulkan%20%7C%20DX12-6e40c9)
[![CI](https://github.com/GofMan5/LuxuryEngine/actions/workflows/ci.yml/badge.svg)](https://github.com/GofMan5/LuxuryEngine/actions/workflows/ci.yml)
[![Security Audit](https://github.com/GofMan5/LuxuryEngine/actions/workflows/audit.yml/badge.svg)](https://github.com/GofMan5/LuxuryEngine/actions/workflows/audit.yml)
![License MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)
![Release 0.1.0](https://img.shields.io/badge/release-0.1.0-2ea44f)

[English](README.md) | **Русский**

</div>

Цель LuxuryEngine 1.0: **внешняя команда может собрать, отредактировать, упаковать и выпустить небольшую 3D-игру на Windows x64** (`Vulkan` приоритетен, `DX12` — автоматический fallback по [ADR-022](docs/architecture/ADR.md)). В поставку входят standalone-плеер, 3D-редактор на `egui`, headless authoritative UDP-сервер и read-only MCP `2025-11-25` сервер для AI-инструментов.

**Осознанные non-goals для 1.0:** не клон Unreal Engine, без C++-ядра, без собственного RHI/аллокатора/async executor, без plugin ABI, без релизных гейтов Linux/mobile/web/consoles. Существующий 2D-фундамент сохранён за рамками 1.0 ([ADR-023](docs/architecture/ADR.md)).

> **Статус:** Стабильный `Latest`: `0.1.0` ([RELEASE_NOTES_0.1.0.md](docs/project/RELEASE_NOTES_0.1.0.md)) · Превью prerelease: `0.2.0-rc1` ([RELEASE_NOTES_0.2.0-rc1.md](docs/project/RELEASE_NOTES_0.2.0-rc1.md)). Неподписанные сборки Windows x64 (`publish = false`). Двойная лицензия: [MIT](LICENSE-MIT) или [Apache-2.0](LICENSE-APACHE). Строгий `cargo audit --deny warnings` без единого исключения.

<p align="center">
  <img src="docs/media/editor-1280x720.png" alt="3D-редактор LuxuryEngine (1280x720, Vulkan)" width="960" />
</p>

<p align="center">
  <img src="docs/media/quiet-bay-beacon-960x540.png" alt="Quiet Bay Beacon — остров Schema 11, вода и сюжет (Vulkan)" width="32%" />
  &nbsp;
  <img src="docs/media/character-gym-960x540.png" alt="Character Test Gym — Foot IK и риггинг персонажа (Vulkan)" width="32%" />
  &nbsp;
  <img src="docs/media/first-fps-slice-960x540.png" alt="First FPS Vertical Slice — враги на NavMesh, волны и укрытия Sculta (Vulkan)" width="32%" />
</p>

## Играбельные демо

```powershell
# 1. Quiet Bay Beacon (остров Schema 11, CDLOD-террейн, вода Gerstner, квесты story.json)
cargo run --release --offline --locked -p luxury-player -- --project games\quiet-bay-beacon --backend vulkan --quality cinematic

# 2. Character Test Gym (гуманоид Blender 5.3.1, локомоция, Foot IK, ragdoll: I / T / G / R)
cargo run --release --offline --locked -p luxury-player -- --project games\character-gym --backend vulkan

# 3. First FPS Vertical Slice (враги с риггингом на NavMesh, 3 волны, Sculta-укрытия, .wav 3D-звук)
cargo run --release --offline --locked -p luxury-player --example first_fps_slice -- --backend vulkan
```

---

## Архитектура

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

**Ключевые инварианты:**
- `[workspace.lints.rust] unsafe_code = "forbid"` для всех 12 крейтов workspace; запрещены `unwrap()` / `expect()` / `todo!()` / `unimplemented!()` / `panic!()` в production-путях `runtime`/`render`.
- `luxury-core` зависит только от `std` (без GPU, окон, ECS, editor, MCP и ОС API).
- `luxury-runtime` не зависит от редактора и MCP; `luxury-render` не зависит от `luxury-scene`, `luxury-runtime`, `egui` и файлового I/O.
- Authoring-состояние (`CommandGateway`, эксклюзивный `ProjectOwner` lock, ревизии, идемпотентность, атомарный `.bak` save) строго изолировано от play-снимков.
- Анти-монолит: ориентир ~600 prod-строк на файл, жёсткий потолок 1000 prod-строк; без `include!` и `pub use module::*;`.

---

## Возможности

- **Рендер (`luxury-render`, `wgpu 29.0.4`):**
  - `RenderGraph` с dead-pass culling, алиасингом временных RT и неблокирующим 3-слотовым `GpuTimestampProfiler`.
  - 4-cascade CSM тени (амортизированные дальние каскады `C2`/`C3`), Clustered Forward+ (`16×9×24`, до `1 024` светов с `prioritize_local_lights`).
  - GPU 6-plane frustum + Hi-Z occlusion culling с `draw_indexed_indirect`.
  - **Capability-gated Bindless Material Table** (`binding_array<texture_2d<f32>, 2048>` + `64 B` `#[repr(C)]` Material SSBO, явный `textureSampleGrad`, авто-fallback на классический `Group 1`).
  - **SSBO `BoneMat3x4` instanced skinning** (`48 B` матрицы, `-25%` upload/VRAM, единый SSBO-атлас).
  - CDLOD GPU terrain, GPU foliage scatter, baker октаэдрических импосторов, 4-октавная вода Gerstner, атмосфера день/ночь + 2.5D FBM облака, Froxel `80×45×32` volumetric fog.
  - Halton `(2,3)` TAA с репроекцией движения, HDR/ACES/Bloom, RCAS sharpening, SSAO + contact shadows (opt-in `half_res_ssao` с cross-bilateral depth-aware upsample).
- **Физика и CPU (`luxury-runtime`, `luxury-core`):**
  - Плотный `BodyTable` (без `BTreeMap` на горячем тике), кэшированный `DynamicBvh` с O(N) early-abort перед rebuild, параллельный BVH broadphase (`>= 1 024` тел), `global_min_he` early-out в CCD, 6-DOF PGS-солвер с island sleep/wake.
  - `JobPool` (`parallel_for`, `parallel_map`, `parallel_map_arc`, `parallel_map_into`), DAG `TaskGraph`, `SlotArena` / `ByteArena` / `ScratchPool`, `ProfilerTimeline` (экспорт Perfetto JSON по `F9`), crash ring с редактированием PII.
  - SI-баллистика, raycast-транспорт, ragdoll, 6-DOF шарниры, чанкованный NavMesh + A* + ORCA, `SpatialAudioEngine2`, `FloatingOrigin` + стриминг `64×64 м`, `AnimGraph` + IK.
- **Сцены, ассеты и миграция (`luxury-scene`, `luxury-assets`):**
  - Версионированная `Schema 1..=11` с атомарной миграцией `1..=10 → 11` и `.bak` (`--migrate-project` и кнопка `Upgrade → v11`). Будущие версии отклоняются без записи на диск.
  - Ограниченный glTF 2.0 (статика + скины + `LINEAR`/`STEP`/`CUBICSPLINE` клипы + smallest-3 `i16` сжатие), pure-Rust `.wav`, `mesh_opt`, стриминг-архив `LUXPAK01`, кэш `LUXCOOK1` v3.
- **Безопасность MCP (`luxury-mcp`):**
  - `luxury-player --mcp-stdio --project <root>` открывает **11** read-only инструментов MCP `2025-11-25` (`host.info`, `scene.list`, `scene3d.list`, `entity.get`, `assets.list`, `diagnostics.start`, `jobs.get`, `jobs.cancel`, `scene.audit`, `terrain.sample_height`, `playtest.audit`).
  - Нет shell/eval/install/network инструментов. Capability-scoped I/O (`cap-std` / `cap-fs-ext`) блокирует `../`, `..\`, абсолютные/UNC/device пути, NTFS ADS, зарезервированные имена, trailing `.`/` ` и symlink/reparse эскейпы. Prompt-injection строки остаются инертными данными. См. [SECURITY.md](SECURITY.md) и [docs/mcp/SECURITY.md](docs/mcp/SECURITY.md).
- **Редактор и сеть:**
  - `apps/editor`: редактор `egui 0.35.0` (free-fly/orbit камера, гизмо, инспектор SI-физики, live terrain/foliage/water viewport, транзакционный `SetTerrain3D` скульпт, браузер ассетов, экспорт standalone ZIP, `PlaySession3D`).
  - `luxury-net` и `apps/server`: pure-Rust authoritative UDP-сервер (`30/60 Hz`), spatial AOI дельта-снимки, предсказание/реконсиляция клиента, lag-comp история хитбоксов, anti-cheat.

---

## Бенчмарки (`RTX 3060`, driver `621.47`, `12` потоков, `--release`)

Все цифры сняты локально на **NVIDIA GeForce RTX 3060** (12 аппаратных потоков, `lto = "thin"`, без шума DWM `acquire_ms` в `stress_bench`). GPU-матрица Волны 4 (после `rc2`) снята в чистом **`[IDLE]`** (`nvidia-smi: 0%` до и после, `38.5–111.1 W`, `48–65 °C`).

### Масштабирование CPU (`cpu_scaling`, `--release`, `12T`)

| Бенчмарк | Волна 2 | Волна 3 | Волна 4 | Примечание |
|---|---:|---:|---:|---|
| `world3d_tick` (200 тел) | `0.787 ms` | `0.434 ms` | **`0.318 ms`** | `-26.7%` vs W3 |
| `world3d_tick` (500 тел) | `2.220 ms` | `1.214 ms` | **`0.826 ms`** | `-32.0%` vs W3 |
| `world3d_tick` (1 000 тел) | `5.895 ms` | `2.452 ms` | **`1.799 ms`** | `-26.6%` vs W3 |
| `world3d_tick` (2 000 тел) | `25.269 ms` | `4.801 ms` | **`1.825 ms`** | `2.63×` vs W3 |
| `world3d_tick` (5 000 тел) | `148.092 ms` | `12.086 ms` | **`4.297 ms`** | **`34.46×` vs W2** |
| `world3d_tick` (10 000 тел) | — | — | **`6.641 ms`** | `query_aabb 0.003–0.005 ms` |
| `parallel_for_cull_64k` | — | `1.738 → 0.234 ms` | — | **`7.42× @ 12T`** (`61.9%` eff) |
| `parallel_map_arc_64k` | — | `0.672 → 0.172 ms` | — | **`3.92× @ 12T`** |
| `parallel_map_into_16k` | — | `0.427 ms (0.40×)` | `0.177–0.185 ms` | `0.96–1.11×` (grain-gated) |
| `parallel_map_into_64k` | — | — | `0.524 ms` | `1.36× @ 12T` |

### GPU-матрица (`stress_bench`, `1280×720`, если не указано иное, `[IDLE]`)

| Вектор | Масштаб | Vulkan (`total_frame_ms`) | DX12 (`total_frame_ms`) | Счётчики |
|---|---|---:|---:|---|
| `tier1_50` | 50 inst, 4 света | `0.440 ms` (`cpu 0.551`) | `0.480 ms` (`cpu 0.839`) | `d=8 ind=5 p=7 bg=15` |
| `tier2_1k` | 1 000 inst, 128 светов | `1.157 ms` (`cpu 0.749`) | `1.644 ms` (`cpu 1.506`) | `d=24 ind=5 p=7 bg=19` |
| `tier3_5k_720p` | 5 000 inst, 512 светов, ultra | `1.603 ms` (`cpu 1.504`) | `1.900 ms` (`cpu 2.593`) | `d=24 ind=5 p=7 bg=19` |
| `tier3_5k_1080p` | 1920×1080, 5 000 inst, 512 светов | `2.316 ms` (`cpu 1.515`) | `3.130 ms` (`cpu 3.387`) | `d=24 ind=5 p=7 bg=19` |
| `tier4_10k_720p` | 10 000 inst, 1 024 света, ultra | `2.164 ms` (`cpu 1.778`) | `2.933 ms` (`cpu 2.999`) | `d=24 ind=5 p=7 bg=19` |
| `mat_64` | 5 000 inst, 64 PBR mats | `1.984 ms` (`cpu 1.571`) | `2.456 ms` (`cpu 1.654`) | `d=4 ind=4 p=5 bg=7` |
| `mat_256` | 5 000 inst, 256 PBR mats | `1.964 ms` (`cpu 1.404`) | `2.767 ms` (`cpu 2.674`) | `d=4 ind=4 p=5 bg=7` |
| `mat_1024` | 5 000 inst, 1 024 PBR mats | `1.932 ms` (`cpu 1.606`) | `2.697 ms` (`cpu 1.694`) | `d=4 ind=4 p=5 bg=7` |
| `skin_100` | 100×64 кости, 51.2k tris | `0.721 ms` (`cpu 0.766`) | `0.853 ms` (`cpu 0.717`) | `d=8 bg=10` |
| `skin_500` | 500×64 кости, 256k tris | `1.866 ms` (`cpu 1.302`) | `2.256 ms` (`cpu 1.021`) | `d=8 bg=10` |
| `skin_1000` | 1 000×64 кости, 512k tris | `2.738 ms` (`cpu 1.970`) | `2.957 ms` (`cpu 1.723`) | `d=8 bg=10` |
| `dyn_storm_10k` | 10 000 движущихся объектов | `2.137 ms` (`cpu 1.673`) | `3.953 ms` (`cpu 1.924`) | `d=4 ind=5 p=5 bg=7` |
| `dyn_storm_16k` | 16 384 движущихся объекта | `2.173 ms` (`cpu 2.321`) | `2.734 ms` (`cpu 2.799`) | `d=4 ind=5 p=5 bg=7` |
| `highpoly_1m` | 0.97M tris, 4-CSM + Hi-Z | `1.459 ms` (`cpu 0.691`) | `1.476 ms` (`cpu 1.046`) | `d=4 ind=5 p=5 bg=7` |
| `highpoly_5m` | 4.97M tris, 4-CSM + Hi-Z | `4.765 ms` (`cpu 0.808`) | `6.540 ms` (`cpu 1.070`) | `d=4 ind=5 p=5 bg=7` |
| `highpoly_10m` | 9.97M tris, 4-CSM + Hi-Z | `9.589 ms` (`104.3 FPS`) | `12.018 ms` (`cpu 1.270`) | `d=4 ind=5 p=5 bg=7` |
| `res_4k_4x` | 3840×2160, 4× MSAA | `6.632 ms` (`150.8 FPS`, `Group 1: 6.509`) | `8.688 ms` (`115.1 FPS`, `Group 1: 8.438`) | `SSAO 1.210 / 1.005` |
| `res_4k_4x_half_ssao` | 3840×2160, opt-in bilateral | `6.355 ms` (`157.4 FPS`) | `8.408 ms` (`118.9 FPS`) | `SSAO+Up 0.761 / 0.503` |
| `overdraw_1024` | 1 024 света + 4 096 частиц | `3.615 ms` (`276.6 FPS`) | `4.668 ms` (`cpu 1.255`) | `d=4 ind=4 p=5 bg=7` |
| `overload_cliffs` | 8 сценариев перегрузки + recovery | **`8/8 PASS`** | **`8/8 PASS`** | — |

Подробности и история замеров: [docs/project/STATUS.md](docs/project/STATUS.md) и [docs/project/RELEASE_NOTES_0.1.0.md](docs/project/RELEASE_NOTES_0.1.0.md).

---

## Быстрый старт

**Требования:** Windows x64, Rust `1.99.0` (`rustfmt`, `clippy`), MSVC linker, PowerShell 5.1+ (или `pwsh` 7+).

```powershell
# Полная офлайн-проверка workspace (fmt, check, clippy -D warnings, tests, headless smoke)
./tools/build.ps1 -Action verify

# Минимальный headless timing smoke (без GPU/окна)
./tools/build.ps1 -Action run

# Размер локального кэша target/ (8 GiB warn / 12 GiB stop)
./tools/build.ps1 -Action report

# Проверка относительных ссылок и JSON-блоков в документации
./tools/check-docs.ps1
```

**Плеер, редактор и read-only MCP:**

```powershell
./tools/build.ps1 -Action build -Package luxury-player
./target/debug/luxury-player.exe --validate-project ./samples/gltf-walk-project
./target/debug/luxury-player.exe --query-project ./samples/gltf-walk-project --offset 0 --limit 50
./target/debug/luxury-player.exe --migrate-project --project <temp-copy-of-project>
./target/debug/luxury-player.exe --mcp-stdio --project ./samples/gltf-walk-project

./tools/build.ps1 -Action build -Package luxury-editor
./target/debug/luxury-editor.exe --project ./samples/gltf-walk-project
```

**GPU-сьюты и релизные бенчмарки:**

```powershell
./tools/run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites
cargo test --offline --locked -p luxury-render --lib -- --ignored --test-threads=1
cargo test --offline --locked -p luxury-render --test ssao_diff_gpu -- --ignored --test-threads=1
cargo test --offline --locked -p luxury-player --test openworld_gpu -- --ignored --test-threads=1

cargo run --release --offline --locked -p luxury-render --example stress_bench -- --backend vulkan --tier all
cargo run --release --offline --locked -p luxury-runtime --example cpu_scaling
```

**Релизный кандидат (пишется в `dist/`, не коммитится в Git):**

```powershell
./tools/release-rc.ps1 -Label 0.1.0
$lockSha = (Get-FileHash -LiteralPath 'Cargo.lock' -Algorithm SHA256).Hash.ToLowerInvariant()
./tools/test-archive.ps1 -ArchivePath ./dist/LuxuryEngine-0.1.0-windows-x64/LuxuryEngine-0.1.0-windows-x64.zip -ExpectedLockSha256 $lockSha -RequireCollect -NativeCollect -RequireWalk3D -NativeWalk3D -Backend vulkan
./tools/test-package.ps1 -PackageDirectory <extracted-dir> -Backend vulkan -RequireCollect -NativeCollect -RequireWalk3D -NativeWalk3D -NoAudio
```

---

## Состав workspace (12 крейтов/приложений)

| Каталог | Назначение |
|---|---|
| [crates/luxury-core](crates/luxury-core/src/lib.rs) | `std`-only fixed timestep, `SlotArena`/`ByteArena`/`ScratchPool`, `JobPool`, `TaskGraph`, `ProfilerTimeline`, `crash` |
| [crates/luxury-assets](crates/luxury-assets/src/lib.rs) | Ограниченный glTF 2.0, PNG, PCM `.wav`, `mesh_opt`, `LUXPAK01`, защита URI от traversal |
| [crates/luxury-scene](crates/luxury-scene/src/lib.rs) | `Schema 1..=11`, валидация, `migrate.rs`, `CommandGateway`, `ProjectOwner`, `cap-std`, `LUXCOOK1` v3 |
| [crates/luxury-render](crates/luxury-render/src/lib.rs) | `wgpu 29.0.4` (Vulkan > DX12), `cache/{bindless,encode,prepass_encode,post_encode,targets,resources,init,pipelines,warmup,mipmaps}.rs`, CSM, Hi-Z, Clustered+, Terrain, Foliage, Water, Fog, TAA/RCAS, SSAO |
| [crates/luxury-runtime](crates/luxury-runtime/src/lib.rs) | `hecs 0.11.2`, `World3D` (`BodyTable`, кэшированный `DynamicBvh`, `solver`, `solver_pgs`, `solver_broadphase`), `AnimGraph`/IK, Nav/ORCA, `SpatialAudioEngine2`, `PlaySession3D`, 2D-фундамент |
| [crates/luxury-mcp](crates/luxury-mcp/src/host/mod.rs) | Read-only MCP `2025-11-25` stdio-сервер (`rmcp 3.11.0`, **11** инструментов) |
| [crates/luxury-net](crates/luxury-net/src/lib.rs) | UDP-транспорт, delta AOI репликация, client prediction, lag-comp, anti-cheat |
| [apps/player](apps/player/src/main.rs) | Standalone 3D/2D плеер, CLI, `--mcp-stdio`, `--migrate-project`, `BenchRecorder` |
| [apps/editor](apps/editor/src/main.rs) | Настольный 3D/2D редактор (`egui 0.35.0`), world tools, инспектор физики, экспорт |
| [apps/server](apps/server/src/main.rs) | Headless authoritative UDP-сервер |
| [examples/headless](examples/headless/src/main.rs) | Минимальный 11-тиковый headless bootstrap |
| [examples/game_sdk_template](examples/game_sdk_template/src/main.rs) | Шаблон 3D-игры на `GameHooks3D` |

---

## Статус, известные ограничения и план до 1.0

**Подтверждено на `0.1.0`:**
- `./tools/build.ps1 -Action verify` (12 крейтов, `fmt`, `clippy -D warnings`, тесты, `luxury-headless`): **PASS**.
- `run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites`, `luxury-render` (`12/12`), `ssao_diff_gpu`, `openworld_gpu`: **PASS** на Vulkan и DX12.
- `cargo-audit` Security CI: закрыты 3 CVE `serde_json` (`RUSTSEC-2026-0650/0659/0649`, `=1.0.157`), обновлены yanked `serde`/`pin-project-lite`; узкое исключение для транзитивного `chrono 0.4.45` (`RUSTSEC-2026-0543`).

**Известные ограничения:**
- `half_res_ssao` остаётся opt-in (`false` по умолчанию): после фикса целочисленного выравнивания центров пикселей в `ssao.wgsl` и ужесточения `sigma_z` в `ssao_upsample.wgsl` `ssao_diff_gpu` показывает `mae=0.19`, `psnr_db=44.3 dB`, `non_edge_mae=0.08`, `edge_mae=5.08` (`96.6%` пикселей с точным `0` diff, `-46%` времени SSAO на 4K), всё ещё выше порога авто-включения `<= 3.0`.
- Оконные `p95`/`p99` на Windows в режимах `Immediate`/`Mailbox` определяются ожиданием `acquire_ms` в DWM.
- `world3d_tick` на `1 000` тел (`1.799 ms`) имеет небольшой overhead `std::thread::scope` для параллельного BVH broadphase; `2k–10k` масштабируются ровно (`1.825 / 4.297 / 6.641 ms`).

**Открытые внешние гейты до 1.0:**
- Подпись кода и утверждение лицензии издателя.
- Ручная 15/30-мин интерактивная сессия (клавиатура/мышь, живое аудио, Windows screen reader).
- Проверка на чистой внешней Windows x64-машине.

Документация: [ROADMAP](docs/project/ROADMAP.md) · [STATUS](docs/project/STATUS.md) · [QUALITY](docs/project/QUALITY.md) · [ARCHITECTURE](docs/architecture/ARCHITECTURE.md) · [ADR](docs/architecture/ADR.md) · [QUICKSTART](docs/dev/QUICKSTART.md) · [BUILD](docs/dev/BUILD.md) · [MCP SPEC](docs/mcp/SPEC.md) · [CHANGELOG](CHANGELOG.md) · [CONTRIBUTING](CONTRIBUTING.md) · [SECURITY](SECURITY.md) · [THIRD_PARTY_NOTICES](docs/architecture/THIRD_PARTY_NOTICES.md).

---

## Лицензия

Проект распространяется под одной из двух лицензий на ваш выбор:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

Copyright (c) 2026 GofMan5.

Если явно не указано иное, любой вклад, намеренно отправленный вами для включения в проект (в смысле лицензии Apache-2.0), распространяется на тех же двойных условиях без дополнительных ограничений.

Офлайн-инвентаризация всех **20** прямых внешних крейтов (**205** пакетов в Windows-замыкании) находится в [docs/architecture/THIRD_PARTY_NOTICES.md](docs/architecture/THIRD_PARTY_NOTICES.md). Релиз-архивы `0.1.0-rc*` не подписаны; `SHA256SUMS.txt` проверяет только целостность.
