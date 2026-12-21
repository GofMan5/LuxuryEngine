# LuxuryEngine 0.1.0-rc1 — Release Notes (Windows x64)

Дата выпуска кандидата: `2026-12-20`
Платформа: **`x86_64-pc-windows-msvc`** (`Vulkan` приоритетен, `DX12` fallback per [ADR-022](../architecture/ADR.md))
Источник сборки: **`source_vcs: NO_GIT`** (версия из [Cargo.toml](../../Cargo.toml): `0.1.0`, Rust `1.99.0`, `edition = 2024`, `unsafe_code = "forbid"`).
Подпись издателя: **отсутствует (`unsigned release candidate`)** — хэши в `SHA256SUMS.txt` и `manifest.json` проверяют целостность, но не криптографическую подлинность.

## Состав поставки

- **`LuxuryEngine-0.1.0-rc1-windows-x64.zip`** — пользовательский архив (без `.pdb`, без исходников и секретов):
  - `luxury-player.exe` — standalone 3D/2D runtime player;
  - `luxury-editor.exe` — настольный 3D/2D редактор (`egui`);
  - `luxury-server.exe` — headless authoritative UDP сервер;
  - `assets/clear-color.txt`, `README.txt`, `THIRD_PARTY_NOTICES.md`, `manifest.json`;
  - `samples/collect-project` (2D foundation sample) и `samples/gltf-walk-project` (3D glTF/PBR/skin/shadow sample).
- **`LuxuryEngine-0.1.0-rc1-windows-x64-symbols.zip`** — отдельные отладочные символы (`symbols/luxury_player.pdb`, `symbols/luxury_editor.pdb`, `symbols/luxury_server.pdb`).
- **`build-manifest.json`** — воспроизводимый манифест сборки (`version`, `x86_64-pc-windows-msvc`, `rustc`, `cargo`, `NO_GIT`, `build_utc`, `cargo_lock_sha256`, SHA-256 бинарников и архивов).
- **`SHA256SUMS.txt`** — контрольные суммы SHA-256 для архивов, манифеста сборки и release notes.

## Ключевые возможности (проверено локально)

- **3D-ядро и рендер (`Vulkan > DX12`):** 4-cascade CSM, Clustered Forward+ (`16×9×24`, до `1 024` светов + детерминированный `prioritize_local_lights`), GPU Frustum + Hi-Z `draw_indexed_indirect`, CDLOD GPU Terrain, GPU Foliage, Gerstner Water, Day/Night атмосфера + 2.5D облака, Froxel Volumetric Fog (`80×45×32`), Halton `(2,3)` TAA + RCAS, `Rgba16Float` HDR/ACES/Bloom, SSAO + contact shadows (`half_res_ssao` opt-in).
- **Сцены и миграция:** `Schema 1..=11`, безопасная миграция `1..=10 → 11` с атомарным `.bak` (`luxury-player --migrate-project`, кнопка `Upgrade → v11` в `luxury-editor`, `UndoOp::RestoreScene3D` сохраняет `before_schema_version`), строгий отказ на будущих версиях (`manifest > 1` / `scene > 11`) без перезаписи диска.
- **Безопасность и MCP:** read-only stdio MCP (`--mcp-stdio`, **11** инструментов: `host.info`, `scene.list`, `scene3d.list`, `entity.get`, `assets.list`, `diagnostics.start`, `jobs.get`, `jobs.cancel`, `scene.audit`, `terrain.sample_height`, `playtest.audit`), capability-scoped I/O (`cap-std`, защита от Windows/ADS/reparse/symlink-эскейпов, без raw `std::fs` fallback), атомарные batch/undo/revision/idempotency в `CommandGateway`.
- **Лицензии:** [THIRD_PARTY_NOTICES.md](../architecture/THIRD_PARTY_NOTICES.md) — поимённая таблица всех **20** прямых внешних крейтов и сводка по **205** внешним зависимостям Windows-замыкания (`0` без лицензии, `0` GPL-only/AGPL-only).

## Измеренные показатели (`RTX 3060`, driver `621.47`, `12` логических CPU-потоков, `--release`, без DWM `acquire_ms`)

| Вектор | Масштаб | Vulkan | DX12 |
|---|---|---:|---:|
| `dyn_storm_16k` | `16 384` движ. объектов + orbit камеры | `2.483 ms` (`403 FPS`, `cpu 1.983 ms`) | `2.569 ms` (`389 FPS`, `cpu 2.489 ms`) |
| `highpoly_10m` | `9.97M` треугольников (4-CSM + Hi-Z + SSAO) | `12.488 ms` (`80 FPS`) | `12.915 ms` (`77 FPS`) |
| `res_4k_4x` | `3840×2160`, `4× MSAA`, `5k` `ultra` (`853.82 MiB` RT) | `6.541 ms` (`153 FPS`) | `8.462 ms` (`118 FPS`) |
| `res_4k_4x_half_ssao` | `3840×2160`, opt-in `half_res_ssao` (`830.09 MiB` RT) | `5.944 ms` (`168 FPS`, SSAO `-70.0%`) | `7.488 ms` (`134 FPS`, SSAO `-72.8%`) |
| `overdraw_1024` | `1 024` света в фрустуме + `4 096` particles | `3.511 ms` (`285 FPS`) | `4.257 ms` (`235 FPS`) |
| `overload_cliffs` | `16 385` draws, `2 048` lights, `4097²`, `NaN/Inf`, prioritize | **`8/8 PASS`** | **`8/8 PASS`** |
| `cpu_scaling` (`12T`) | `parallel_for_cull_16k` (`JobPool`) | `1T 0.429 → 12T 0.086 ms` (`5.00×`, до `5.99× @ 8T`) | — |

## Известные ограничения и открытые внешние гейты (Known Issues)

- **Толпа skinned-мешей (`skin_500`, `500×64` кости):** `7.384 ms` GPU / `3.570 ms` CPU (Vulkan) и `8.157 ms` GPU / `2.691 ms` CPU (DX12) — отсутствует instanced/SSBO skinning (после `M8.6` запланирована отдельная волна оптимизации).
- **Масштабирование физики (`world3d_tick`):** `200 / 500 / 1 000` динамических тел — `0.787 / 2.220 / 5.895 ms` за тик (`query_aabb` `0.007–0.014 ms`).
- **Микро-ядро `parallel_map_alloc_16k`:** `0.066 ms` (`1T`) → `0.165 ms` (`12T`, `0.40×`) из-за per-chunk `Vec` + `Mutex` + `Condvar` оверхеда на малых задачах (используйте `parallel_for` для лёгких циклов).
- **Разнообразие материалов (`mat_256`):** `256` PBR-бакетов дают `2.041 ms` CPU (Vulkan) / `3.057 ms` CPU (DX12).
- **`half_res_ssao`:** opt-in (`false` по умолчанию); отдельный image-diff ещё не выполнялся.
- **Оконный `p95/p99`:** на Windows пики `p95/p99` в `Immediate`/`Mailbox` определяются ожиданием `acquire_ms` в DWM, а не блокировками движка.
- **Документация:** верхняя часть [README.md](../../README.md) требует финальной синхронизации (запланировано в **M9.2**).
- **Внешние гейты (не выполнены в офлайн-среде):**
  - `cargo-audit` / онлайн CVE-сканирование;
  - подпись кода и утверждение лицензии издателя;
  - ручная 15/30-минутная интерактивная сессия (клавиатура/мышь, реальное аудио, Windows screen reader);
  - проверка на чистой внешней Windows-машине вне среды разработчика.
