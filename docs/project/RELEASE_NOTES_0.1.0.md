# LuxuryEngine 0.1.0 — Release Notes (Windows x64)

> [!IMPORTANT]
> **Черновик финального релиза (`pre-GA`, готов к публикации после прохождения [PLAYTEST_CHECKLIST_1.0.md](PLAYTEST_CHECKLIST_1.0.md)).**
> Дата публикации будет зафиксирована при снятии флагов `--draft --prerelease` на теге `v0.1.0`.

- **Платформа:** **`x86_64-pc-windows-msvc`** (`Vulkan` приоритетен, автоматический fallback на `DX12` по [ADR-022](../architecture/ADR.md); 2D-фундамент сохранён за рамками 1.0 по [ADR-023](../architecture/ADR.md)).
- **Версия workspace:** `0.1.0` ([Cargo.toml](../../Cargo.toml)), Rust `1.99.0`, `edition = "2024"`, `[workspace.lints.rust] unsafe_code = "forbid"`.
- **Лицензия:** `MIT OR Apache-2.0` ([LICENSE-MIT](../../LICENSE-MIT), [LICENSE-APACHE](../../LICENSE-APACHE)).
- **Подпись издателя:** **отсутствует (`unsigned release`)** — если подпись OV/EV не добавлена перед публикацией, хэши в `SHA256SUMS.txt` и `build-manifest.json` проверяют целостность архивов, но не криптографическую подлинность.
- **Сборка:** воспроизводимый прогон [`.github/workflows/release.yml`](../../.github/workflows/release.yml) (`build-manifest.json` записывает точный `git rev-parse HEAD`).

## 1. Ключевые возможности `v0.1.0`

- **12 workspace-крейтов и приложений (`0` `unsafe` во всём дереве):**
  - `luxury-core` (`std`-only: `FixedClock`, `SlotArena`/`ByteArena`/`ScratchPool`, `JobPool`, `TaskGraph`, `ProfilerTimeline`, `crash`).
  - `luxury-assets` (ограниченный glTF 2.0 со скинами и анимациями, PNG, PCM `.wav`, `mesh_opt`, `LUXPAK01`, защита URI от traversal).
  - `luxury-scene` (`Schema 1..=11`, миграции `migrate.rs` с атомарным `.bak`, `CommandGateway`, `ProjectOwner`, `cap-std` I/O, `LUXCOOK1` v3).
  - `luxury-render` (`wgpu 29.0.4`, `RenderGraph`, 4-cascade CSM, Clustered Forward+ `16×9×24` / `1 024` света, GPU frustum + Hi-Z `draw_indexed_indirect`, capability-gated Bindless Material Table, SSBO `BoneMat3x4` skinning, CDLOD Terrain + MSAA depth-only prepass, GPU Foliage, Gerstner Water, Volumetric Fog, TAA/RCAS, SSAO).
  - `luxury-runtime` (`hecs 0.11.4`, `World3D`, `BodyTable`, кэшированный `DynamicBvh`, PGS-солвер, Nav/ORCA, `SpatialAudioEngine2`, `PlaySession3D`, 3D Game SDK & Game Feel, `HudOverlay3D`, rigged character stack: `root_motion`, `locomotion`, `foot_ik`, `ragdoll`).
  - `luxury-mcp` (MCP `2025-11-25`, `rmcp 3.16.0`, `tokio 1.54.2`, **11** read-only stdio-инструментов + 3 grant-gated write-инструмента внутри редактора).
  - `luxury-net` и `luxury-server` (UDP-транспорт, delta AOI репликация, client prediction, lag-comp, anti-cheat, headless authoritative server).
  - `luxury-player` (standalone 3D/2D плеер, CLI, `--validate-project`, `--migrate-project`, `--cook-cache`, `--simulate-story`, `--mcp-stdio`).
  - `luxury-editor` (`egui 0.35.0`, **14** доменных подмодулей `ui/*`, 4-уровневая графитовая тема, RGB-оси, `Q/W/E/R`, `World`/`Local`, `Snap`, `DragUndoCoalescer`, `Content Browser`/`Console`/`Stats`, `Ctrl+K`, user-settings JSON-раскладка).
  - `examples/headless` и `examples/game_sdk_template`.
- **Играбельные 3D-демо в репозитории** (см. `Playable Demos` в [README.md](../../README.md)):
  - `games/quiet-bay-beacon/` (остров `Schema 11`, CDLOD-террейн, вода Gerstner, модульный `story/*` sidecar);
  - `games/character-gym/` (Blender 5.3.1 гуманоид `20` костей, 2-bone Foot IK, ragdoll `I/T/G/R`);
  - `apps/player/examples/first_fps_slice/` (FPS-арена поверх 3D Game SDK).

## 2. Безопасность и зависимости (`Security Audit`)

- **Закрыты 3 CVE в `serde_json` (`=1.0.154 → =1.0.157`):** `RUSTSEC-2026-0649`, `RUSTSEC-2026-0650`, `RUSTSEC-2026-0659` (`serde` `=1.0.230`, `pin-project-lite 0.2.19`).
- **Смерджен Dependabot PR #6 (`5beed7a`):** `hecs 0.11.2→0.11.4`, `rmcp 3.11.0→3.16.0` (удалил транзитивный `chrono 0.4.45` / `RUSTSEC-2026-0543` и `iana-time-zone`, заменён на `jiff 1.1.1`), `sha2 0.11.1→0.11.3`, `tokio 1.54.1→1.54.2`, `uuid 1.23.1→1.29.3`.
- **Строгий [audit.yml](../../.github/workflows/audit.yml):** `cargo audit --deny warnings` **без единого `--ignore`** — `0` известных уязвимостей, `0` yanked, `0` unmaintained предупреждений.
- **[THIRD_PARTY_NOTICES.md](../architecture/THIRD_PARTY_NOTICES.md):** `206` внешних крейтов для `x86_64-pc-windows-msvc` (`0` без лицензии, `0` non-`crates.io`, `0` GPL-only/AGPL-only).

## 3. Состав поставки

- **`LuxuryEngine-0.1.0-windows-x64.zip`** — пользовательский архив (без `.pdb`, исходников, секретов и `.luxury/`): `luxury-player.exe`, `luxury-editor.exe`, `luxury-server.exe`, `assets/clear-color.txt`, `README.txt`, `THIRD_PARTY_NOTICES.md`, `manifest.json`, `samples/collect-project`, `samples/gltf-walk-project`.
- **`LuxuryEngine-0.1.0-windows-x64-symbols.zip`** — отдельные отладочные символы (`.pdb`).
- **`build-manifest.json`**, **`RELEASE_NOTES.md`**, **`SHA256SUMS.txt`**.

## 4. Known Limits & Очередь `1.1`

- **`half_res_ssao` остаётся opt-in (`false` по умолчанию):** `edge_mae ≈ 5.08` (порог авто-включения `<= 3.0`), `mae ≈ 0.19`, `psnr_db ≈ 44.3 dB`.
- **Оконные `p95/p99` на Windows (`Immediate`/`Mailbox`):** определяются ожиданием `acquire_ms` в DWM, а не временем кадра GPU/CPU движка.
- **Отложенные обновления зависимостей (`1.1`):**
  - семейство `egui 0.35 → 0.38.1` (Dependabot PR `#2`, `#4`, `#5`) — обновлять атомарно единым пакетом;
  - `skrifa 0.42.1 → 0.50.0` (Dependabot PR `#3`) — крупный `0.x` переход шрифтового движка.
- **Платформы:** Linux/macOS/mobile/web отложены за пределы `1.0` ([ADR-022](../architecture/ADR.md)); 2D-игра отложена после `1.0` ([ADR-023](../architecture/ADR.md)).
- **Обязательная ручная проверка перед снятием `--draft`:** [PLAYTEST_CHECKLIST_1.0.md](PLAYTEST_CHECKLIST_1.0.md) (15–30 мин интерактивная сессия, аудио, Windows Narrator, чистая внешняя Windows x64 машина).
