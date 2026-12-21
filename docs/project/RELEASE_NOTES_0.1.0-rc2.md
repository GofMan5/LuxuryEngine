# LuxuryEngine 0.1.0-rc2 — Release Notes (Windows x64)

Дата выпуска кандидата: `2026-12-21`
Платформа: **`x86_64-pc-windows-msvc`** (`Vulkan` приоритетен, `DX12` fallback per [ADR-022](../architecture/ADR.md))
Источник сборки: **`source_vcs: NO_GIT`** (версия из [Cargo.toml](../../Cargo.toml): `0.1.0`, Rust `1.99.0`, `edition = 2024`, `unsafe_code = "forbid"`).
Подпись издателя: **отсутствует (`unsigned release candidate`)** — хэши в `SHA256SUMS.txt` и `build-manifest.json` проверяют целостность, но не криптографическую подлинность.

## Что нового относительно `0.1.0-rc1` (Волны 3 и 4)

- **Bindless Material Table (capability-gated, авто-fallback на `Group 1`):** `binding_array<texture_2d<f32>, 2048>` + Material SSBO (`#[repr(C)] GpuBindlessMaterial`, `64 B`, `offset_of!` asserts), `gpu_cull.wgsl` пробрасывает `material_idx` через `draw_meta.w` → `out_mat_indices`, `mesh_bindless.wgsl` с явным `textureSampleGrad` и разделением `fs_main` / `fs_shadowed` (без `@group(2)` в unshadowed pipeline). `mat_64 / mat_256 / mat_1024` свернуты до **`draws=4, indirect=4, pipes=5, bgs=7`**!
- **SSBO `BoneMat3x4` Instanced Skinning (`skin_100/500/1000`):** компактные `48 B` матрицы (`-25%` upload/VRAM), единый SSBO-атлас и батчинг (`draws=8, bgs=10` вместо `500×6`).
- **Оптимизация `World3D` до `10 000` динамических тел:** расщепление `solver.rs` → `solver.rs` (`569` prod) + `solver_pgs.rs` (`397` prod) + `solver_broadphase.rs` (`215` prod), плотный `BodyTable` (`83` prod, без `BTreeMap` на горячем тике), кэшированный `DynamicBvh` с O(N) early-abort перед rebuild, exact `global_min_he` early-out в CCD, параллельный BVH broadphase (`>= 1 024` тел), gating `parallel_map_into` на Windows (`0.40× → ~1.00–1.11× @ 16k`).
- **Исправление `half_res_ssao` и cross-bilateral upsample:** найден и исправлен баг в `mesh.wgsl:342` (при `half_res_ssao=true` `screen_uv` делился на half-res `textureDimensions`, оставляя 75% экрана без AO). Добавлен `ssao_upsample.wgsl` с быстрой проективной линеаризацией глубины (`-42%` SSAO на 4K Vulkan, `edge_mae`: `11.25 → 8.63`, `max_diff`: `79 → 68`).
- **Декомпозиция модулей и 1.0 sync:** `mesh.rs` → `mesh/{mod,material,lighting,frustum}.rs`, `cache/encode.rs` → `cache/{encode,prepass_encode}.rs`, актуализирован [README.md](../../README.md) (`12` members, `Schema 1..=11`, `11` read-only MCP tools, чеклист bug report).

## Состав поставки

- **`LuxuryEngine-0.1.0-rc2-windows-x64.zip`** — пользовательский архив (без `.pdb`, исходников и секретов): `luxury-player.exe`, `luxury-editor.exe`, `luxury-server.exe`, `assets/clear-color.txt`, `README.txt`, `THIRD_PARTY_NOTICES.md`, `manifest.json`, `samples/collect-project`, `samples/gltf-walk-project`.
- **`LuxuryEngine-0.1.0-rc2-windows-x64-symbols.zip`** — отдельные отладочные символы (`.pdb`).
- **`build-manifest.json`**, **`RELEASE_NOTES.md`**, **`SHA256SUMS.txt`**.

## Измеренные показатели Волны 4 (`RTX 3060`, driver `621.47`, `12`T, `--release`, `[BUSY GPU]` `78–83% / 131–143 W`)

> [!NOTE]
> Во время финального прогона GPU-матрицы Волны 4 на хосте присутствовала сторонняя нагрузка (`nvidia-smi: 78–83%, 131–143 W, 75–79 °C`). Значения отмечены как `[BUSY GPU]` и не являются чистым idle apples-to-apples сравнением с простоем `rc1`.

| Вектор | Масштаб | Vulkan (`[BUSY GPU]`) | DX12 (`[BUSY GPU]`) | Счётчики |
|---|---|---:|---:|---|
| `mat_64` | `5 000` inst, `64` PBR mats | `2.054 ms` (`486.7 FPS`, `cpu 1.545`) | `3.203 ms` (`312.2 FPS`, `cpu 2.384`) | `draws=4 ind=4 bgs=7` |
| `mat_256` | `5 000` inst, `256` PBR mats | `2.027 ms` (`493.3 FPS`, `cpu 1.533`) | `2.886 ms` (`346.6 FPS`, `cpu 2.520`) | `draws=4 ind=4 bgs=7` |
| `mat_1024` | `5 000` inst, `1 024` PBR mats | `2.025 ms` (`493.7 FPS`, `cpu 1.699`) | `3.005 ms` (`332.8 FPS`, `cpu 2.404`) | `draws=4 ind=4 bgs=7` |
| `skin_500` | `500×64` кости, `256k` tris | `2.022 ms` (`494.6 FPS`, `cpu 1.640`) | `2.623 ms` (`381.2 FPS`, `cpu 2.456`) | `draws=8 bgs=10` |
| `skin_1000` | `1 000×64` кости, `512k` tris | `3.009 ms` (`332.3 FPS`, `cpu 3.478`) | `3.834 ms` (`260.8 FPS`, `cpu 3.319`) | `draws=8 bgs=10` |
| `dyn_storm_16k` | `16 384` движ. объектов | `3.657 ms` (`273.5 FPS`) | `5.520 ms` (`181.2 FPS`) | `draws=4 ind=5 bgs=7` |
| `highpoly_10m` | `9.97M` tris, 4-CSM + Hi-Z | `11.777 ms` (`84.9 FPS`) | `15.359 ms` (`65.1 FPS`) | `draws=4 ind=5 bgs=7` |
| `res_4k_4x` | `3840×2160`, `4× MSAA` | `13.930 ms` (`71.8 FPS`) | `21.698 ms` (`46.1 FPS`) | `SSAO 0.914 / 0.917 ms` |
| `res_4k_4x_half_ssao` | `3840×2160`, opt-in bilateral | `13.214 ms` (`75.7 FPS`) | `21.395 ms` (`46.7 FPS`) | `SSAO+Up 0.530 / 0.561 ms` |
| `overdraw_1024` | `1 024` светов + `4 096` particles | `3.718 ms` (`269.0 FPS`) | `4.809 ms` (`208.0 FPS`) | `draws=4 ind=4 bgs=7` |
| `overload_cliffs` | `8` сценариев перегрузки + recovery | **`8/8 PASS`** | **`8/8 PASS`** | — |

### CPU-масштабирование (`cpu_scaling`, `--release`, `12`T)

- **`world3d_tick` (Волна 2 → Волна 3 → Волна 4):**
  - `200`: `0.787 → 0.434 →` **`0.318 ms`**
  - `500`: `2.220 → 1.214 →` **`0.826 ms`**
  - `1 000`: `5.895 → 2.452 →` **`1.799 ms`**
  - `2 000`: `25.269 → 4.801 →` **`1.825 ms`**
  - `5 000`: `148.092 → 12.086 →` **`4.297 ms`** (**`34.46×`** vs W2)
  - `10 000`: **`6.641 ms`** (`query_aabb` **`0.004 ms`**)
- **`parallel_map_into_16k`:** `0.40×` (`0.427 ms`) → **`0.96–1.11×` (`0.178–0.185 ms`)**; `parallel_map_into_64k`: **`1.36× @ 12T`** (`0.524 ms`).
- **`ssao_diff_gpu` (`1280×720`, исправленный UV):** Vulkan `mae=3.6743, psnr_db=31.88, max_diff=68, edge_mae=8.6266`; DX12 `mae=3.6743, psnr_db=31.88, max_diff=68, edge_mae=8.6501` (**PASS**).

## Known Issues & Open External Gates

- **`half_res_ssao` остаётся opt-in (`false` по умолчанию):** `edge_mae=8.63` (порог авто-включения `<= 3.0` не пройден из-за квантизации 8-tap jittered contact shadow на 2×2 блоках).
- **`world3d_tick` `1k` (`1.799 ms`):** параллельный BVH broadphase имеет небольшой spawn overhead `std::thread::scope` на `1 024` телах; на `2k–10k` линейно выигрывает (`1.825 / 4.297 / 6.641 ms`).
- **Оконный `p95/p99`:** на Windows пики `p95/p99` в `Immediate`/`Mailbox` определяются ожиданием `acquire_ms` в DWM.
- **База `0.1.0-rc1` сохранена нетронутой** в `dist/LuxuryEngine-0.1.0-rc1-windows-x64/`.
- **Внешние гейты 1.0 (`EXTERNAL / NOT RUN`):**
  - `cargo-audit` / онлайн CVE-сканирование;
  - подпись кода и утверждение лицензии издателя;
  - ручная 15/30-мин интерактивная сессия (клавиатура/мышь, реальное аудио, Windows screen reader);
  - проверка на чистой внешней Windows-машине вне среды разработчика.
