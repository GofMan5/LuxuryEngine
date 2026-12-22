# LuxuryEngine 0.1.0-rc4 — Release Notes (Windows x64)

Дата выпуска кандидата: `2026-12-22`
Платформа: **`x86_64-pc-windows-msvc`** (`Vulkan` приоритетен, `DX12` fallback по [ADR-022](../architecture/ADR.md))
Источник сборки: реальный коммит тега `v0.1.0-rc4` на `main` (автоматически собирается через [`.github/workflows/release.yml`](../../.github/workflows/release.yml); версия в [Cargo.toml](../../Cargo.toml): `0.1.0`, Rust `1.99.0`, `edition = "2024"`, `unsafe_code = "forbid"`).
Подпись издателя: **отсутствует (`unsigned release candidate`)** — хэши в `SHA256SUMS.txt` и `build-manifest.json` проверяют целостность, но не криптографическую подлинность.

> [!IMPORTANT]
> **`v0.1.0-rc4` заменяет `v0.1.0-rc3` (`85d2bc7 → a95f2d2`).** Включает обновлённый UI/UX 3D-редактора, фасады игрового SDK для первой 3D-игры, стека персонажа (`locomotion`, `root_motion`, `foot_ik`, `ragdoll`), MSAA depth-only проход для `Terrain`/`Water`/`SSAO`, модульный `story/*` sidecar и 3 живых демо-проекта (включая играбельный `first_fps_slice`). `Cargo.toml` и `Cargo.lock` не менялись со времени зелёного `audit.yml` (`85d2bc7`).

## 1. Что нового со времени `v0.1.0-rc3` (`85d2bc7 → a95f2d2`)

### 3D-редактор (`167b8cd`)
- Монолит `apps/editor/src/ui.rs` (`975` строк) расщеплён на **`14` доменных подмодулей** под `apps/editor/src/ui/` (`mod`, `apply`, `theme`, `layout`, `drag_undo`, `shortcuts`, `toolbar`, `outliner`, `inspector`, `browser`, `console`, `command_palette`, `viewport_hud`, `tests` — все `<= 594` total / `<= 566` prod строк).
- 4-уровневая графитовая тема с едиными RGB-цветами осей (`X=#E05252`, `Y=#5CC25A`, `Z=#4C8DFF`), верхний тулбар (`Q/W/E/R`, `World`/`Local`, `Snap`, `Play`/`Pause`/`Step`/`Stop`, `Ctrl+K`), Outliner с поиском/фильтрами/`F2`, Inspector с `DragUndoCoalescer` (1 Undo-шаг на drag), нижняя панель (`Content Browser` / `Console` / `Stats`), `MMB` orbit / `Shift+MMB` pan / `RMB`+wheel speed, сохранение раскладки в `%APPDATA%\LuxuryEngine\editor-layout.json`.
- Исправлен Windows-флейк `crates/luxury-scene/tests/owner_lock.rs` (`AtomicUsize` в `fixture()`, **`50/50` PASS**).

### Игровой SDK для первой 3D-игры (`2e77e5a`, `b0a1f0f`, `42df16b`, `d6ba528`)
- `crates/luxury-runtime/src/game_sdk.rs`: `Prefab3D` + `spawn_prefab` / `despawn_entity`, `raycast_masked` / `sphere_cast_masked` (0 self-hit), double-buffered `ContactEdgeTracker` (`Enter`/`Stay`/`Exit`, `TriggerEnter`/`Exit`), `InputActionMap`, `FirstPersonCamera3D` (`±89°` clamp + eye smoothing), pure-data `CursorGrabRequest::{Free, Confined, Locked}`.
- `crates/luxury-runtime/src/game_feel.rs` + `particles3d.rs` + `anim/graph.rs`: `ParticleBurstConfig` + `ParticleSystem3D::spawn_burst`, bounded `SoundEventQueue3D` (`MAX_SOUND_EVENTS = 64`), `AnimBridge` с проверкой по `AnimGraph::states()`.
- `crates/luxury-runtime/src/hud_overlay.rs`: независимый от `egui` `HudOverlay3D` (`crosshair`, `hitmarker`, `meter_bar`, `ammo_counter`, `world_prompt`, баннеры `Paused`/`GameOver`/`Victory`).
- `crates/luxury-runtime/tests/play_restart_soak.rs`: **`20×` подряд** `start → play → restart` soak (**`1/1` PASS**, `5.40s`).
- `apps/player/src/audio.rs`: `drain_session_sound_events` подключает `SoundEventQueue3D` к `AudioEngine::play_at_3d_scaled` через переиспользуемый `scratch`-буфер (безопасный no-op при `--no-audio`).
- `apps/player/examples/first_fps_slice/{arena,main}.rs`: играбельный вертикальный срез FPS-арены (CPU loop тест + GPU offscreen **Vulkan & DX12 `MAD = 0.0000/255`** + native `--smoke`).

### Character Stack и 3D-демо (`f0fcc57`, `b18b2d7`, `a95f2d2`)
- **AAA Character Stack (`f0fcc57`):** `crates/luxury-runtime/src/anim/{root_motion,locomotion,foot_ik,character_rig}.rs`, zero-error мировые якоря `BallSocket` в `world3d/ragdoll.rs`, `apps/player/src/gym.rs`, `character_stack.rs` (`4/4` PASS), `character_gym_gpu.rs` (**Vulkan `5.03s` & DX12 `4.28s` PASS**), Blender 5.3.1 `humanoid.gltf` (`20` костей, `4` клипа) и полигон `games/character-gym/` (`56` файлов, `1.10 MiB`).
- **MSAA Terrain Depth Pass, модульный `story/*` и Quiet Bay Beacon (`b18b2d7`):** `TerrainGpuState::draw_depth_only` в `ssao.camera_depth_view` под `4× MSAA` (исправляет чтение глубины острова для `water.wgsl` и `SSAO`), расщепление `apps/player/src/story.rs` (`959` строк) на `story/{mod,schema,hud,runtime,tests}.rs`, тест `apps/player/tests/quiet_bay_gpu.rs` (**Vulkan `2.59s` & DX12 `5.47s` PASS**), `**/.luxury/` в `.gitignore`, `games/quiet-bay-beacon/` (`--simulate-story`: `cells=3/3 locked_refused=1 dup_guarded=1 won_meshes=246 terrain=true water=true restart_clean=true`, native `--smoke` **Vulkan & DX12 PASS**).
- **Документация и релизная автоматизация (`3a59dc9`, `d649f97`, `a95f2d2`):** `release-rc.ps1` фиксирует точный `git rev-parse HEAD`, добавлены `.github/workflows/release.yml`, [PLAYTEST_CHECKLIST_1.0.md](PLAYTEST_CHECKLIST_1.0.md), сжатые 3D-скриншоты в `docs/media/` и секция **Playable Demos** в `README.md` / `README.ru.md`.

## 2. Проверенные метрики (перед тегом `v0.1.0-rc4`)

- `./tools/build.ps1 -Action verify` (все `12` крейтов, `fmt --check`, `clippy --all-targets -- -D warnings`, тесты, `luxury-headless`) — **PASS**.
- `luxury-render --lib -- --ignored --test-threads=1` — **Vulkan `12/12` (`12.89s`) & DX12 `12/12` (`14.36s`) PASS**.
- `openworld_gpu -- --ignored --test-threads=1` — **Vulkan `0.60s` & DX12 `1.38s` PASS**.
- `character_gym_gpu` — **Vulkan `5.03s` & DX12 `4.28s` PASS**; `quiet_bay_gpu` — **Vulkan `2.59s` & DX12 `5.47s` PASS**.
- `./tools/check-docs.ps1` — **PASS** (`24` Markdown, `953` локальные ссылки, `7` JSON).
- GitHub Actions CI (`51122442264`, `a95f2d2`) — **PASS (`1m58s`)**.

## 3. Состав поставки

Пользовательский архив собирается без `.pdb`, исходников, секретов и cooked-кэша `.luxury/`:
- **`LuxuryEngine-0.1.0-rc4-windows-x64.zip`**: `luxury-player.exe`, `luxury-editor.exe`, `luxury-server.exe`, `assets/clear-color.txt`, `README.txt`, `THIRD_PARTY_NOTICES.md`, `manifest.json`, `samples/collect-project`, `samples/gltf-walk-project`.
- **`LuxuryEngine-0.1.0-rc4-windows-x64-symbols.zip`**: отдельные отладочные символы (`.pdb`).
- **`build-manifest.json`**, **`RELEASE_NOTES.md`**, **`SHA256SUMS.txt`**.

> [!NOTE]
> Демо-проекты `games/quiet-bay-beacon`, `games/character-gym` и `apps/player/examples/first_fps_slice` хранятся и запускаются из репозитория (см. `Playable Demos` в `README.md`), а не входят в компактный пользовательский zip.

## 4. Известные ограничения и открытые внешние гейты 1.0

- **`RUSTSEC-2026-0543` (`chrono 0.4.45`):** транзитивная зависимость `rmcp 3.11.0` / `schemars 1.2.3`, исправленного релиза нет; остаётся узким исключением в [audit.yml](../../.github/workflows/audit.yml).
- **`half_res_ssao` остаётся opt-in (`false` по умолчанию):** `edge_mae=5.08` (порог авто-включения `<= 3.0`).
- **Оконный `p95/p99`:** на Windows в `Immediate`/`Mailbox` определяется ожиданием `acquire_ms` в DWM.
- **`world3d_tick` `1k` (`1.799 ms`):** небольшой overhead `std::thread::scope` на `1 024` телах; порог broadphase `1 024` сохранён (`2k–10k` масштабируются ровно).
- **Открытые внешние гейты 1.0 (`EXTERNAL / NOT RUN`):**
  - подпись кода и утверждение лицензии издателя;
  - ручная 15/30-мин интерактивная сессия (клавиатура/мышь, живое аудио, Windows screen reader) по [PLAYTEST_CHECKLIST_1.0.md](PLAYTEST_CHECKLIST_1.0.md);
  - проверка на чистой внешней Windows x64-машине вне среды разработчика.
