# LuxuryEngine 0.1.0-rc3 — Release Notes (Windows x64)

Дата выпуска кандидата: `2026-12-22`
Платформа: **`x86_64-pc-windows-msvc`** (`Vulkan` приоритетен, `DX12` fallback по [ADR-022](../architecture/ADR.md))
Источник сборки: реальный коммит `main` (`build-manifest.json` теперь фиксирует `git rev-parse HEAD` при наличии `.git`; версия в [Cargo.toml](../../Cargo.toml): `0.1.0`, Rust `1.99.0`, `edition = 2024`, `unsafe_code = "forbid"`).
Подпись издателя: **отсутствует (`unsigned release candidate`)** — хэши в `SHA256SUMS.txt` и `build-manifest.json` проверяют целостность, но не криптографическую подлинность.

> [!IMPORTANT]
> **`v0.1.0-rc3` заменяет `v0.1.0-rc2`.** Пользователям и тестерам рекомендуется перейти на `v0.1.0-rc3`, так как он закрывает 3 уязвимости RustSec в `serde_json`, снимает yanked-зависимости `serde`/`pin-project-lite` и устраняет `1.5×–2.4×` регрессию early-Z в `SceneMain`.

## 1. Закрытые CVE и обновления зависимостей

| Крейт | Было | Стало | Advisory / Причина |
|---|---|---|---|
| `serde_json` | `=1.0.154` | **`=1.0.157`** | `RUSTSEC-2026-0650` (stack overflow при парсинге `Value`), `RUSTSEC-2026-0659` (`bool` map key non-UTF-8 error), `RUSTSEC-2026-0649` (`RawValue` из `Map` без валидации JSON) |
| `serde` / `serde_core` / `serde_derive` | `=1.0.229` | **`=1.0.230`** | Снят статус `yanked` |
| `pin-project-lite` | `0.2.18` | **`0.2.19`** | Снят статус `yanked` |

- Обновление `Cargo.lock` выполнено точечно (`5` пакетов, `10 insertions / 10 deletions`, `sha256: d5b1b77ff30ab6d56aa5ccf3bb1bbb18f18b5d105025ed8362ac526eabc03150`).
- [THIRD_PARTY_NOTICES.md](../architecture/THIRD_PARTY_NOTICES.md) актуализирован по `cargo metadata --offline --locked --filter-platform x86_64-pc-windows-msvc` (`20` прямых / `205` внешних крейтов).
- **Узкое исключение в [audit.yml](../../.github/workflows/audit.yml):** `cargo audit --deny warnings --ignore RUSTSEC-2026-0543` — только для транзитивного `chrono 0.4.45` (`unmaintained`, исправленного релиза нет; тянется через `rmcp 3.11.0` / `schemars 1.2.3`). Все прочие уязвимости и предупреждения остаются блокирующими.

## 2. Устранена `1.5×–2.4×` регрессия early-Z в `SceneMain`

- **Причина:** булев ключ `is_occluder = ex * ey * ez >= 2.0 || max_dim >= 3.0` в `cache/resources.rs` и `cache/bindless.rs` помечал все `4 964` малых кубика (`local_bounds [-0.9,-1.1,-0.9]..[0.9,1.1,0.9]`, объём `7.13 m³`) как окклюдеры наравне со стенами (`9×5×0.8`, `36 m³`, `max_face = 45 m²`). Из-за `geometry_id 10..13 < 900` кубики рисовались **раньше** стен-окклюдеров, ломая аппаратный early-Z.
- **Фикс:** вынесен общий хелпер `passes::occluder_sort_rank` в `crates/luxury-render/src/cache/passes.rs` (ранг `0`: `max_face >= 16 || vol >= 20`, ранг `1`: `>= 4 || >= 10`, ранг `2`: остальное), убрано дублирование между `resources.rs` и `bindless.rs`, добавлен регрессионный тест `occluder_sort_rank_orders_walls_before_small_boxes`.
- **Инструментация:** добавлен флаг `--no-bindless` в `crates/luxury-render/examples/stress_bench/main.rs` для воспроизводимого A/B сравнения `bindless` vs классического `Group 1`.

### A/B замер `RTX 3060` (`driver 621.47`, `--release`, `lto = "thin"`, без DWM `acquire_ms`)

> [!NOTE]
> Фон рабочего стола до прогона: `nvidia-smi 34–56% / 21–30 W`, во время бенчмарка `99% P0 1980 MHz / 98.5–99.9 W`.

| Вектор | Vulkan До (`bindless`) | Vulkan После (`bindless`) | Vulkan После (`Group 1`) | DX12 До (`bindless`) | DX12 После (`bindless`) | DX12 После (`Group 1`) |
|---|---:|---:|---:|---:|---:|---:|
| `tier3_5k_720p` | `2.394 ms` | **`1.603 ms` (`-33%`)** | `1.557 ms` | `3.748 ms` | **`1.900 ms` (`-49%`)** | `1.851 ms` |
| `tier3_5k_1080p` | `4.450 ms` | **`2.316 ms` (`-48%`)** | `2.298 ms` | `6.427 ms` | **`3.130 ms` (`-51%`)** | `3.030 ms` |
| `tier4_10k_720p` | `3.373 ms` | **`2.164 ms` (`-36%`)** | `2.136 ms` | `5.683 ms` | **`2.933 ms` (`-48%`)** | `2.764 ms` |
| `dyn_storm_16k` | `3.205 ms` | **`2.173 ms` (`-32%`)** | — | `4.970 ms` | **`2.734 ms` (`-45%`)** | — |
| `res_4k_4x` | `13.271 ms` | **`6.632 ms` (`-50%`)** | **`6.509 ms` (`153.6 FPS`)** | `21.005 ms` | **`8.688 ms` (`-59%`)** | **`8.438 ms` (`118.5 FPS`)** |
| `res_4k_4x_half_ssao` | `11.295 ms` | **`6.355 ms` (`157.4 FPS`)** | — | `17.542 ms` | **`8.408 ms` (`118.9 FPS`)** | — |
| `mat_64 / 256 / 1024` | `1.876 / 1.913 / —` | `1.984 / 1.964 / 1.932 ms` | `— / 1.966 / —` | `2.711 / 2.536 / —` | `— / 2.767 / — ms` | `— / 2.701 / —` |
| `highpoly_10m` | `10.344 ms` | **`9.589 ms` (`104.3 FPS`)** | — | `12.018 ms` | — | — |
| `overdraw_1024` | `3.463 ms` | `3.615 ms` (`276.6 FPS`) | — | `4.668 ms` | — | — |

После фикса `bindless` и `Group 1` отличаются по GPU-времени на `0.1–3%` (`res_4k_4x` Vk `SceneMain`: `4.206 vs 4.208 ms`), при этом `bindless` сворачивает `mat_256`/`mat_1024` до `draws=4, indirect=4, bgs=7`.

## 3. Прочие изменения относительно `v0.1.0-rc2`

- `ssao.wgsl` + `ssao_upsample.wgsl`: исправлено IEEE-754 усечение half-res центров пикселей и ужесточён `sigma_z` (`mae 3.6743 → 0.1873`, `psnr_db 31.88 → 44.32 dB`, `edge_mae 8.6266 → 5.0811`, `96.6%` exact-zero pixels; `half_res_ssao` остаётся opt-in `false`).
- `task_graph::dag_runs_concurrent_readers_in_parallel_and_serializes_writer`: детерминированный `Condvar` rendezvous (`100/100` PASS).
- `tools/check-docs.ps1`: локальный гард против gitignored-ссылок (`git check-ignore --stdin`).
- `tools/release-rc.ps1`: фиксирует реальный SHA коммита из `git rev-parse HEAD` при наличии `.git`.
- `.github/workflows/ci.yml` и `.github/workflows/audit.yml`: актуальные Node 24 actions + автоматическое CVE-сканирование `cargo-audit`; добавлен `.github/dependabot.yml`.
- Удалены `8` пустых legacy-каталогов в `crates/`.

## 4. Состав поставки

- **`LuxuryEngine-0.1.0-rc3-windows-x64.zip`** — пользовательский архив (без `.pdb`, исходников и секретов): `luxury-player.exe`, `luxury-editor.exe`, `luxury-server.exe`, `assets/clear-color.txt`, `README.txt`, `THIRD_PARTY_NOTICES.md`, `manifest.json`, `samples/collect-project`, `samples/gltf-walk-project`.
- **`LuxuryEngine-0.1.0-rc3-windows-x64-symbols.zip`** — отдельные отладочные символы (`.pdb`).
- **`build-manifest.json`**, **`RELEASE_NOTES.md`**, **`SHA256SUMS.txt`**.

## 5. Известные ограничения и внешние гейты 1.0

- **`RUSTSEC-2026-0543` (`chrono 0.4.45`):** транзитивная зависимость `rmcp 3.11.0` / `schemars 1.2.3`, исправленного релиза нет; отслеживается при обновлении upstream.
- **`half_res_ssao` остаётся opt-in (`false` по умолчанию):** `edge_mae=5.08` (порог авто-включения `<= 3.0`).
- **Оконный `p95/p99`:** на Windows пики `p95/p99` в `Immediate`/`Mailbox` определяются ожиданием `acquire_ms` в DWM.
- **`world3d_tick` `1k` (`1.799 ms`):** небольшой overhead `std::thread::scope` на `1 024` телах; `2k–10k` масштабируются ровно (`1.825 / 4.297 / 6.641 ms`).
- **Базы `0.1.0-rc1` и `0.1.0-rc2` оставлены нетронутыми** в локальном `dist/`.
- **Открытые внешние гейты 1.0 (`EXTERNAL / NOT RUN`):**
  - подпись кода и утверждение лицензии издателя;
  - ручная 15/30-мин интерактивная сессия (клавиатура/мышь, живое аудио, Windows screen reader);
  - проверка на чистой внешней Windows x64-машине вне среды разработчика.
