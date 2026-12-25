# LuxuryEngine 0.2.0-rc1 — Release Notes (Windows x64)

Дата выпуска: `2026-12-25`
Тип: **unsigned prerelease** (кандидат обновления `1.1` / `0.2.0`). Стабильным релизом **`Latest`** остаётся **`v0.1.0`**.

- **Платформа:** **`x86_64-pc-windows-msvc`** (`Vulkan` приоритетен, автоматический fallback на `DX12` по [ADR-022](../architecture/ADR.md); 2D-фундамент сохранён за рамками 1.0 по [ADR-023](../architecture/ADR.md)).
- **Версия workspace:** `0.2.0` ([Cargo.toml](../../Cargo.toml)), Rust `1.99.0`, `edition = "2024"`, `[workspace.lints.rust] unsafe_code = "forbid"`.
- **Лицензия:** `MIT OR Apache-2.0` ([LICENSE-MIT](../../LICENSE-MIT), [LICENSE-APACHE](../../LICENSE-APACHE)).
- **Подпись издателя:** **отсутствует (`unsigned prerelease`)** — хэши в `SHA256SUMS.txt` и `build-manifest.json` проверяют целостность архивов, но не криптографическую подлинность.
- **Сборка:** воспроизводимый прогон [`.github/workflows/release.yml`](../../.github/workflows/release.yml) (`build-manifest.json` записывает точный `git rev-parse HEAD`).
- **Ручная приёмка:** перед продвижением в финальный `0.2.0` выполняется [PLAYTEST_CHECKLIST_1.0.md](PLAYTEST_CHECKLIST_1.0.md).

## 1. Ключевые изменения относительно `v0.1.0`

- **Обновление графического, UI- и шрифтового стека ([ADR-026](../architecture/ADR.md), `674572d`, `6145134`):**
  - `wgpu 29.0.4 → 30.0.2` (`naga 30.0.2`, `enable wgpu_binding_array;` в `mesh_bindless.wgsl`, fallible `BufferSlice::get_mapped_range()`, `Queue::present(frame)`, `VertexState::buffers: &[Option<VertexBufferLayout>]`).
  - `egui`, `egui-wgpu`, `egui-winit`, `epaint_default_fonts` `0.35.0 → 0.38.1` (обязательный `TexturesDelta::clear()`, замена tofu-глифов `↺`/`→` на ASCII `Reset`/`->`, `Visuals::code.bg_color`, `Id::unique`).
  - `skrifa 0.42.1 → 0.49.0` (выровнен под `epaint 0.38.1`).
  - **`0` дубликатов** `wgpu`, `naga`, `egui`, `epaint`, `winit`, `font-types`, `read-fonts`, `skrifa` в `Cargo.lock`.
  - [THIRD_PARTY_NOTICES.md](../architecture/THIRD_PARTY_NOTICES.md): `20` прямых / **`219`** внешних крейтов для `x86_64-pc-windows-msvc` (`0` без лицензии, `0` non-`crates.io`, `0` GPL-only/AGPL-only).
  - VRAM (`rt_mib`) на всех 6 тирах `stress_bench --release` полностью идентичен `wgpu 29.0.4`; `overload_cliffs 8/8` на Vulkan и DX12; `100%` GPU-сьютов (**Vulkan & DX12**) зелёные, включая `polygon3d` (`10/10`), `suite3d_gpu` (`12/12`), `scene3d_mesh_playable_gpu` (`10/10`), `luxury-render --lib` (`12/12`), `openworld_gpu`, `quiet_bay_gpu`, `character_gym_gpu`.

- **Сквозной Live Hot-Reload с откатом Last-Known-Good (`b81e529`, `55d71aa`, `500e85c`, ноль новых зависимостей):**
  - `crates/luxury-scene/src/hot_reload.rs`: `AssetWatchSet` / `ProjectHotReloader` поверх `cap_std` (`250 ms` debounce, игнор `.bak`/`.tmp`/`.luxury/`, защита от `..`/symlink/reparse, тихий retry на Windows `os error 32/33` и пустых частичных записях, сохранение Last-Known-Good при битых `.gltf`/`.png`/`main.scene.json`/`NaN`).
  - `crates/luxury-scene/src/gateway/mod.rs`: `replace_model_asset`, `check_external_scene_conflict` (`NoChange`/`ApplySafe`/`ConflictDirty`/`ConflictPlayActive`), `reload_scene_from_disk` (отказ при `play_active`).
  - `crates/luxury-render/src/cache/hot_reload.rs`: безопасная перезагрузка `mesh.wgsl`, `mesh_bindless.wgsl` и `post.wgsl` внутри `device.push_error_scope(ErrorFilter::Validation)` через `std::task::Waker::noop()` + `invalidate_cached_assets`. Проверено GPU-тестом `shader_hot_reload_gpu` (**Vulkan & DX12** — попиксельно идентичный кадр при сломанном WGSL).
  - `apps/editor/src/hot_reload.rs`: авто-опрос `250 ms`, Console `Info`/`Error`, кнопка `Reload` в тулбаре и non-destructive баннер `Reload / Keep` при `dirty` или `play_active`.
  - `apps/player/src/hot_reload.rs`: opt-in флаг `--hot-reload` (выключен по умолчанию, ноль влияния на бенчмарки и релизные пакеты; безопасный swap моделей через `Arc::get_mut` + `pending_models`).

- **Официальное 3D-демо `first_fps_slice` (`5151bf0`, `1c33683`):**
  - Модульное расщепление на `7` файлов (`main`, `arena`, `enemies`, `waves`, `sfx`, `props`, `tests`).
  - Враги с риггингом `humanoid.gltf` (instanced `BoneMat3x4` SSBO) + 4-тайловый `ChunkedNavMesh` + `find_path` + `step_crowd_orca` + FSM (`Chase`/`Attack`/`HitReact`/`Dead`) + body/headshot hitboxes.
  - 3 волны (`3 → 4 → 5` врагов), `6` процедурных mono 16-bit PCM `.wav` через `kira` (`--no-audio` fallback), водонепроницаемые Sculta-укрытия (`barricade.gltf`, `pillar.gltf`, `WT=ok NM=0 B=0 g=0`), 4-каскадные CSM-тени, правый muzzle flash, 100% ASCII HUD и скриншот `docs/media/first-fps-slice-960x540.png` в `README.md` / `README.ru.md`.

- **Доводка `half_res_ssao` (`acec71d`):**
  - Точное переиспользование `(2p+1, 2p+1)` + fallback на `eval_full_res_ssao` при `rel_lap > 0.015` или `ao_spread > 0.14`: `edge_mae` снижен `5.08 → 0.83` (Vk) и `5.13 → 0.82` (DX12), `psnr_db` `44.3 → 52.8 dB` / `52.7 dB`.
  - Остаётся **opt-in (`false` по умолчанию)** из-за warp divergence на 5 000-боксовой `4K`-сцене `res_4k_4x`.

- **Гигиена релизов и безопасности (`a7f3038`):**
  - [release-rc.ps1](../../tools/release-rc.ps1) вычисляет `direct_external_crates` (`20`) и `total_external_crates_win` (`219`) динамически через `cargo metadata --offline --locked --filter-platform x86_64-pc-windows-msvc --format-version 1`.
  - Строгий [audit.yml](../../.github/workflows/audit.yml): `cargo audit --deny warnings` **без единого `--ignore`**.

## 2. Состав поставки

- **`LuxuryEngine-0.2.0-rc1-windows-x64.zip`** — пользовательский архив (без `.pdb`, исходников, секретов и `.luxury/`): `luxury-player.exe`, `luxury-editor.exe`, `luxury-server.exe`, `assets/clear-color.txt`, `README.txt`, `THIRD_PARTY_NOTICES.md`, `manifest.json`, `samples/collect-project`, `samples/gltf-walk-project`.
- **`LuxuryEngine-0.2.0-rc1-windows-x64-symbols.zip`** — отдельные отладочные символы (`.pdb`).
- **`build-manifest.json`**, **`RELEASE_NOTES.md`**, **`SHA256SUMS.txt`**.

## 3. Known Limits

- Архив не подписан сертификатом подписи кода (`signed: false`).
- `half_res_ssao` остаётся opt-in (`false` по умолчанию).
- `luxury-player --hot-reload` является opt-in флагом разработки и выключен по умолчанию.
